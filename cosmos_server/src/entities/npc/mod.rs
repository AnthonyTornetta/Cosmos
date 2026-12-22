use bevy::prelude::*;

mod person;

use cosmos_core::entities::npc::NPC;

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

impl DefaultPersistentComponent for NPC {}

pub(super) fn register(app: &mut App) {
    make_persistent::<NPC>(app);
    person::register(app);
}
