//! Random events that are neither for nor against the player.
//!
//! See [`super::RandomEventCategory::Neutral`].

use bevy::app::App;

pub mod quest_npc;

pub(super) fn register(app: &mut App) {
    quest_npc::register(app);
}
