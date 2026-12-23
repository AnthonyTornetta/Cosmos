//! Random events that help the player.
//!
//! See [`super::RandomEventCategory::Positive`]. Positive events are more common in peaceful
//! space (see [`super::storyteller::Storyteller::positive`]).

use bevy::app::App;

pub mod derelict_ship;

pub(super) fn register(app: &mut App) {
    derelict_ship::register(app);
}
