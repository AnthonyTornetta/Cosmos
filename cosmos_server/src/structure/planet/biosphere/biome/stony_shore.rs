//! Stony shore biome: gravel along cold coasts.

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{
        biome::{Biome, Decoration},
        block_layers::BlockLayers,
    },
};

use super::RegisterBiomesSet;

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    let block = |id: &str| block_registry.from_id(id).unwrap_or_else(|| panic!("{id} missing"));

    registry.register(
        Biome::new(
            "cosmos:stony_shore",
            BlockLayers::default()
                .add_fixed_layer("cosmos:gravel", &block_registry, 0)
                .expect("cosmos:gravel missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 3)
                .expect("cosmos:stone missing"),
        )
        .with_decoration(Decoration::Boulder(block("cosmos:stone").clone()), 0.02),
    );
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        OnExit(GameState::Loading),
        register_biome
            .in_set(RegisterBiomesSet::RegisterBiomes)
            .ambiguous_with(RegisterBiomesSet::RegisterBiomes),
    );
}
