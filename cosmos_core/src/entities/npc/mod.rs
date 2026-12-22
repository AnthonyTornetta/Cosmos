//! Non-player characters

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netty::sync::{IdentifiableComponent, SyncableComponent, sync_component};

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

pub(super) fn register(app: &mut App) {
    app.register_type::<NPC>();

    sync_component::<NPC>(app);
    person::register(app);
    shop::register(app);
}
