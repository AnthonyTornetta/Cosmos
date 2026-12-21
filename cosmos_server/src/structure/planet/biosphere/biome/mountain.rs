//! Mountain biome: bare stone above the treeline.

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
        "cosmos:mountain",
        BlockLayers::default()
            .add_fixed_layer("cosmos:stone", &block_registry, 0)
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
