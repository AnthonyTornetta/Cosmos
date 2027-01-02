//! Server-side logic for non-player characters

use bevy::prelude::*;

pub mod interact;
pub mod pathing;
pub mod person;
pub mod shop;
pub mod social;
pub mod wander;

use cosmos_core::entities::npc::NPC;

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

impl DefaultPersistentComponent for NPC {}

pub(super) fn register(app: &mut App) {
    make_persistent::<NPC>(app);
    interact::register(app);
    pathing::register(app);
    person::register(app);
    shop::register(app);
    social::register(app);
    wander::register(app);
}
