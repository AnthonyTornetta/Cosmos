//! Non-player characters

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netty::sync::{
    IdentifiableComponent, SyncableComponent,
    events::netty_event::{IdentifiableMessage, MessageReceiver, NettyMessage, SyncedMessageImpl},
    sync_component,
};

pub mod person;
pub mod shop;

#[derive(Component, Debug, Reflect, Default, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
/// Marks this entity as a non-player character
pub struct NPC;

impl IdentifiableComponent for NPC {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:npc"
    }
}

impl SyncableComponent for NPC {
    fn get_sync_type() -> crate::netty::sync::SyncType {
        crate::netty::sync::SyncType::ServerAuthoritative
    }
}

/// How far away (in blocks) a player can be from an NPC and still interact with it.
pub const NPC_INTERACTION_DISTANCE: f32 = 5.0;

#[derive(Message, Debug, Clone, Copy, Serialize, Deserialize)]
/// Sent by the client when the player tries to interact with (talk to) an NPC.
///
/// The server decides what (if anything) happens as a result.
pub struct InteractWithNpcMessage {
    /// The NPC being interacted with
    pub npc: Entity,
}

impl IdentifiableMessage for InteractWithNpcMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:interact_with_npc"
    }
}

impl NettyMessage for InteractWithNpcMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Server
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_client_to_server(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        mapping.server_from_client(&self.npc).map(|npc| Self { npc })
    }
}

#[derive(Message, Debug, Clone, Copy, Serialize, Deserialize)]
/// Sent by the client when the player is done interacting with (talking to) an NPC, such as when
/// they close its menus.
pub struct StopInteractingWithNpcMessage {
    /// The NPC that was being interacted with
    pub npc: Entity,
}

impl IdentifiableMessage for StopInteractingWithNpcMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:stop_interacting_with_npc"
    }
}

impl NettyMessage for StopInteractingWithNpcMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Server
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_client_to_server(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        mapping.server_from_client(&self.npc).map(|npc| Self { npc })
    }
}

pub(super) fn register(app: &mut App) {
    app.register_type::<NPC>()
        .add_netty_message::<InteractWithNpcMessage>()
        .add_netty_message::<StopInteractingWithNpcMessage>();

    sync_component::<NPC>(app);
    person::register(app);
    shop::register(app);
}
