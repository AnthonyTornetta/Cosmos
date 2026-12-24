//! An NPC that runs a shop

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    entities::npc::person::PersonNPC,
    netty::sync::{
        IdentifiableComponent, SyncableComponent,
        events::netty_event::{IdentifiableMessage, MessageReceiver, NettyMessage, SyncedMessageImpl},
        sync_component,
    },
    structure::{Structure, coordinates::BlockCoordinate},
};

#[derive(Component, Debug, Reflect, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[require(PersonNPC)]
/// A person NPC that runs a shop.
///
/// Players can talk to this NPC to trade with its shop or view open bounties.
///
/// This NPC must be a child of a structure. It sells from the [`crate::shop::Shop`] stored on
/// that structure's [`Self::shop_block`].
pub struct ShopNPC {
    /// The shop block (on the structure this NPC is a child of) that this NPC sells from.
    pub shop_block: BlockCoordinate,
}

impl ShopNPC {
    /// Creates a shop NPC that sells from the shop at this block of its parent structure
    pub fn new(shop_block: BlockCoordinate) -> Self {
        Self { shop_block }
    }

    /// Finds the entity that stores the data of the shop block this NPC sells from.
    ///
    /// `parent` is this NPC's [`ChildOf`]. Make sure the returned entity has a
    /// [`crate::shop::Shop`] before treating it as a shop - this returns any data for that block.
    pub fn shop_block_data(&self, parent: &ChildOf, q_structure: &Query<&Structure>) -> Option<Entity> {
        q_structure.get(parent.parent()).ok()?.block_data(self.shop_block)
    }
}

impl IdentifiableComponent for ShopNPC {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:shop_npc"
    }
}

impl SyncableComponent for ShopNPC {
    fn get_sync_type() -> crate::netty::sync::SyncType {
        crate::netty::sync::SyncType::ServerAuthoritative
    }
}

#[derive(Message, Debug, Clone, Copy, Serialize, Deserialize)]
/// Sent by the server to a client when they talk to a [`ShopNPC`].
///
/// Instructs the client to open the dialogue menu for this NPC.
pub struct OpenShopNpcMenuMessage {
    /// The shop NPC being talked to
    pub npc: Entity,
    /// The entity with the [`crate::shop::Shop`] this NPC sells from, or `None` if the NPC
    /// currently has no shop (for example, if the shop block was destroyed).
    pub shop: Option<Entity>,
}

impl IdentifiableMessage for OpenShopNpcMenuMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:open_shop_npc_menu"
    }
}

impl NettyMessage for OpenShopNpcMenuMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Client
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_server_to_client(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        Some(Self {
            npc: mapping.client_from_server(&self.npc)?,
            // If the client doesn't know about the shop, they can still talk to the NPC - they
            // just can't trade.
            shop: self.shop.and_then(|shop| mapping.client_from_server(&shop)),
        })
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<ShopNPC>(app);

    app.add_netty_message::<OpenShopNpcMenuMessage>();
}
