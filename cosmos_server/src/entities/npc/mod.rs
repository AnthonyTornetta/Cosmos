use bevy::prelude::*;

pub mod person;
pub mod shop;

use cosmos_core::entities::npc::NPC;

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

impl DefaultPersistentComponent for NPC {}

pub(super) fn register(app: &mut App) {
    make_persistent::<NPC>(app);
    person::register(app);
    shop::register(app);
}
