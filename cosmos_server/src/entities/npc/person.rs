//! Server-side logic for person NPCs

use bevy::prelude::*;
use cosmos_core::entities::npc::person::PersonNPC;

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

impl DefaultPersistentComponent for PersonNPC {}

pub(super) fn register(app: &mut App) {
    make_persistent::<PersonNPC>(app);
}
