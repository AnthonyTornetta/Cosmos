//! Snowy peaks biome: snow over stone on cold mountain tops.

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{biome::Biome, block_layers::BlockLayers},
};

use super::RegisterBiomesSet;

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    // No trees: this is above the treeline.
    registry.register(Biome::new(
        "cosmos:snowy_peaks",
        BlockLayers::default()
            .add_fixed_layer("cosmos:snow", &block_registry, 0)
            .expect("Snow missing")
            .add_fixed_layer("cosmos:stone", &block_registry, 2)
            .expect("Stone missing"),
    ));
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        OnExit(GameState::Loading),
        register_biome
            .in_set(RegisterBiomesSet::RegisterBiomes)
            .ambiguous_with(RegisterBiomesSet::RegisterBiomes),
    );
}
