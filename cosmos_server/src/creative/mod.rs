//! Server creative logic

use bevy::prelude::*;
use cosmos_core::{
    creative::{CreativeItemDestination, CreativeTrashHeldItem, GrabCreativeItemMessage},
    ecs::sets::FixedUpdateSet,
    entities::player::creative::Creative,
    inventory::{HeldItemStack, Inventory, itemstack::ItemShouldHaveData},
    item::Item,
    netty::{server::ServerLobby, sync::events::server_event::NettyMessageReceived},
    registry::Registry,
};

fn on_trash_item_creative(
    q_creative: Query<(), With<Creative>>,
    lobby: Res<ServerLobby>,
    mut nevr_grab_item: MessageReader<NettyMessageReceived<CreativeTrashHeldItem>>,
    mut commands: Commands,
    q_children: Query<&Children>,
    mut q_held_item: Query<&mut Inventory, With<HeldItemStack>>,
) {
    for ev in nevr_grab_item.read() {
        let Some(player) = lobby.player_from_id(ev.client_id) else {
            continue;
        };

        if !q_creative.contains(player) {
            continue;
        };

        if let Some(mut inv) = HeldItemStack::get_held_is_inventory_mut(player, &q_children, &mut q_held_item)
            && let Some(mut is) = inv.remove_itemstack_at(0)
        {
            is.remove(&mut commands);
        }
    }
}

fn on_grab_creative_item(
    q_creative: Query<(), With<Creative>>,
    lobby: Res<ServerLobby>,
    mut nevr_grab_item: MessageReader<NettyMessageReceived<GrabCreativeItemMessage>>,
    items: Res<Registry<Item>>,
    needs_data: Res<ItemShouldHaveData>,
    mut commands: Commands,
    q_children: Query<&Children>,
    mut q_held_item: Query<&mut Inventory, With<HeldItemStack>>,
    mut q_player_inventory: Query<&mut Inventory, Without<HeldItemStack>>,
) {
    for ev in nevr_grab_item.read() {
        let Some(player) = lobby.player_from_id(ev.client_id) else {
            info!("Not player");
            continue;
        };

        if !q_creative.contains(player) {
            info!("Not creative");
            continue;
        };

        let Some(item) = items.try_from_numeric_id(ev.item_id) else {
            info!("Bad item");
            continue;
        };

        let quantity = ev.quantity.min(item.max_stack_size());

        match ev.destination {
            CreativeItemDestination::HeldItem => {
                if let Some(mut inv) = HeldItemStack::get_held_is_inventory_mut(player, &q_children, &mut q_held_item) {
                    inv.take_itemstack_at(0, &mut commands);

                    inv.insert_item_at(0, item, quantity, &mut commands, &needs_data);
                } else {
                    error!("Missing held item inventory!");
                }
            }
            CreativeItemDestination::InventorySlot(slot) => {
                let Ok(mut inv) = q_player_inventory.get_mut(player) else {
                    error!("Missing player inventory!");
                    continue;
                };

                let slot = slot as usize;
                if slot >= inv.len() {
                    info!("Bad inventory slot");
                    continue;
                }

                inv.take_itemstack_at(slot, &mut commands);

                inv.insert_item_at(slot, item, quantity, &mut commands, &needs_data);
            }
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (on_trash_item_creative, on_grab_creative_item).in_set(FixedUpdateSet::Main).chain(),
    );
}
