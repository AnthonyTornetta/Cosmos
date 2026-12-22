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
};

#[derive(Component, Debug, Reflect, Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[require(PersonNPC)]
/// A person NPC that runs a shop.
///
/// Players can talk to this NPC to trade with its shop or view open bounties.
pub struct ShopNPC {}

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
/// Instructs the client to open the dialogue menu for this NPC. The NPC's shop is its
/// [`crate::shop::Shop`] component.
pub struct OpenShopNpcMenuMessage {
    /// The shop NPC being talked to
    pub npc: Entity,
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
        })
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<ShopNPC>(app);

    app.add_netty_message::<OpenShopNpcMenuMessage>();
}
