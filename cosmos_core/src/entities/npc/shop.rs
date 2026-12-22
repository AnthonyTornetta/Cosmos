//! A humanoid NPC

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    entities::npc::person::PersonNPC,
    netty::sync::{IdentifiableComponent, SyncableComponent, sync_component},
};

#[derive(Component, Debug, Reflect, Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[require(PersonNPC)]
/// A person-shaped NPC.
///
/// Adding this to an entity with a [`crate::physics::location::Location`] will automatically give
/// it a person's physics body (and model on the client).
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

pub(super) fn register(app: &mut App) {
    sync_component::<ShopNPC>(app);
}
