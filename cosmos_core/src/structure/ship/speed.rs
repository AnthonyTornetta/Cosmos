//! Shared ship speed information

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netty::sync::{IdentifiableComponent, SyncableComponent, sync_component};

#[derive(Component, Debug, Reflect, Serialize, Deserialize, PartialEq, Clone, Copy)]
/// The fastest this ship can currently go, in m/s.
///
/// This is calculated by the server (it changes based on things like how close the ship is to a
/// planet), and is synced to the clients.
pub struct ShipSpeedLimit(pub f32);

impl IdentifiableComponent for ShipSpeedLimit {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:ship_speed_limit"
    }
}

impl SyncableComponent for ShipSpeedLimit {
    fn get_sync_type() -> crate::netty::sync::SyncType {
        crate::netty::sync::SyncType::ServerAuthoritative
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<ShipSpeedLimit>(app);

    app.register_type::<ShipSpeedLimit>();
}
