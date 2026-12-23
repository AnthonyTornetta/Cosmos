//! Random events that put players in danger.
//!
//! See [`super::RandomEventCategory::Hostile`].

use bevy::app::App;

pub mod pirate_ambush;

pub(super) fn register(app: &mut App) {
    pirate_ambush::register(app);
}
