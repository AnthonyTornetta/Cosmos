//! Handles players opening and trading with shops

use bevy::prelude::*;
use cosmos_core::{
    block::{block_events::BlockInteractMessage, data::BlockData},
    economy::Credits,
    entities::{
        npc::shop::{OpenShopNpcMenuMessage, ShopNPC},
        player::Player,
    },
    events::cancellable::Cancellable,
    inventory::{
        Inventory,
        itemstack::{ItemShouldHaveData, ItemStackSystemSet},
    },
    item::Item,
    netty::{
        server::ServerLobby,
        sync::events::server_event::{NettyMessageReceived, NettyMessageWriter},
        system_sets::NetworkingSystemsSet,
    },
    physics::location::Location,
    registry::Registry,
    shop::{
        Shop,
        netty::{OpenShopMessage, ShopTransactionError, ShopTransactionKind, ShopTransactionMessage, ShopTransactionResultMessage},
    },
    structure::Structure,
};

use crate::{
    GameState,
    entities::npc::interact::{NpcInteractMessage, NpcInteractionSet},
};

/// How far away (in blocks) a player can be from a shop and still trade with it.
const MAX_TRADING_DISTANCE: f32 = 16.0;

fn on_interact_with_shop_block(
    mut evr_interact: MessageReader<Cancellable<BlockInteractMessage>>,
    mut nevw_open_shop: NettyMessageWriter<OpenShopMessage>,
    q_structure: Query<&Structure>,
    q_player: Query<&Player>,
    q_shop: Query<(), With<Shop>>,
) {
    for ev in evr_interact.read().flatten() {
        let Some(s_block) = ev.block else {
            continue;
        };

        let Ok(player) = q_player.get(ev.interactor) else {
            continue;
        };

        let Ok(structure) = q_structure.get(s_block.structure()) else {
            continue;
        };

        // Only shop blocks have shop data
        let Some(shop) = structure.block_data(s_block.coords()).filter(|e| q_shop.contains(*e)) else {
            continue;
        };

        nevw_open_shop.write(OpenShopMessage { shop }, player.client_id());
    }
}

fn on_talk_to_shop_npc(
    mut evr_interact: MessageReader<NpcInteractMessage>,
    mut nevw_open_menu: NettyMessageWriter<OpenShopNpcMenuMessage>,
    q_shop_npc: Query<(&ShopNPC, &ChildOf)>,
    q_structure: Query<&Structure>,
    q_shop: Query<(), With<Shop>>,
    q_player: Query<&Player>,
) {
    for ev in evr_interact.read() {
        let Ok((shop_npc, parent)) = q_shop_npc.get(ev.npc) else {
            continue;
        };

        let Ok(player) = q_player.get(ev.player) else {
            continue;
        };

        // The station's shop block may have been destroyed, in which case they have nothing to sell.
        let shop = shop_npc.shop_block_data(parent, &q_structure).filter(|e| q_shop.contains(*e));

        nevw_open_menu.write(OpenShopNpcMenuMessage { npc: ev.npc, shop }, player.client_id());
    }
}

/// Computes where a shop is. Shops are either entities with a location (such as NPCs) or block
/// data.
fn shop_location(
    shop: Entity,
    q_location: &Query<&Location>,
    q_block_data: &Query<&BlockData>,
    q_structure: &Query<(&Structure, &GlobalTransform, &Location)>,
) -> Option<Location> {
    if let Ok(block_data) = q_block_data.get(shop) {
        let block = block_data.identifier.block;
        let (structure, g_trans, loc) = q_structure.get(block.structure()).ok()?;
        return Some(structure.block_world_location(block.coords(), g_trans, loc));
    }

    q_location.get(shop).ok().copied()
}

fn handle_transactions(
    mut nevr_transaction: MessageReader<NettyMessageReceived<ShopTransactionMessage>>,
    mut nevw_result: NettyMessageWriter<ShopTransactionResultMessage>,
    lobby: Res<ServerLobby>,
    mut q_shop: Query<&mut Shop>,
    mut q_player: Query<(&Location, &mut Inventory, &mut Credits), With<Player>>,
    q_location: Query<&Location>,
    q_block_data: Query<&BlockData>,
    q_structure: Query<(&Structure, &GlobalTransform, &Location)>,
    items: Res<Registry<Item>>,
    has_data: Res<ItemShouldHaveData>,
    mut commands: Commands,
) {
    for ev in nevr_transaction.read() {
        let msg = ev.event;

        if msg.quantity == 0 {
            continue;
        }

        let Some(player_ent) = lobby.player_from_id(ev.client_id) else {
            continue;
        };

        let Ok(mut shop) = q_shop.get_mut(msg.shop) else {
            // Not a shop (or it no longer exists)
            continue;
        };

        let Ok((player_loc, mut inventory, mut credits)) = q_player.get_mut(player_ent) else {
            continue;
        };

        let Some(item) = items.try_from_numeric_id(msg.item_id) else {
            warn!("Invalid item id in shop transaction: {}", msg.item_id);
            continue;
        };

        let result = 'result: {
            let in_range = shop_location(msg.shop, &q_location, &q_block_data, &q_structure)
                .is_some_and(|loc| loc.distance_sqrd(player_loc) <= MAX_TRADING_DISTANCE * MAX_TRADING_DISTANCE);

            if !in_range {
                break 'result Err(ShopTransactionError::TooFarAway);
            }

            // Work on a copy so the shop is only marked as changed (and re-synced) if this succeeds
            let mut new_shop = shop.clone();

            match msg.kind {
                ShopTransactionKind::Buy => {
                    let Ok(quantity) = u16::try_from(msg.quantity) else {
                        break 'result Err(ShopTransactionError::NotEnoughInventorySpace);
                    };

                    if !inventory.can_insert(item, quantity) {
                        break 'result Err(ShopTransactionError::NotEnoughInventorySpace);
                    }

                    let cost = match new_shop.buy(msg.item_id, msg.quantity, &mut credits) {
                        Ok(cost) => cost,
                        Err(e) => break 'result Err(e),
                    };

                    inventory.insert_item(item, quantity, &mut commands, &has_data);
                    shop.set_if_neq(new_shop);

                    Ok(cost)
                }
                ShopTransactionKind::Sell => {
                    if !inventory.can_take_item(item, msg.quantity as usize) {
                        break 'result Err(ShopTransactionError::NotEnoughItems);
                    }

                    let earned = match new_shop.sell(msg.item_id, msg.quantity, &mut credits) {
                        Ok(earned) => earned,
                        Err(e) => break 'result Err(e),
                    };

                    inventory.take_and_remove_item(item, msg.quantity as usize, &mut commands);
                    shop.set_if_neq(new_shop);

                    Ok(earned)
                }
            }
        };

        nevw_result.write(
            ShopTransactionResultMessage {
                shop: msg.shop,
                kind: msg.kind,
                item_id: msg.item_id,
                quantity: msg.quantity,
                result,
            },
            ev.client_id,
        );
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            on_interact_with_shop_block,
            on_talk_to_shop_npc.after(NpcInteractionSet::SendInteractions),
            handle_transactions,
        )
            .chain()
            .run_if(in_state(GameState::Playing))
            .after(NetworkingSystemsSet::ProcessReceivedMessages)
            .before(ItemStackSystemSet::CreateDataEntity),
    );
}
