//! Biome-specific generation

use bevy::prelude::App;

pub mod biome;
pub mod biome_rules;
pub mod block_layers;
pub mod planet_map;
pub mod terrain_generation;

pub(super) fn register(app: &mut App) {
    biome::register(app);
    planet_map::register(app);
}
