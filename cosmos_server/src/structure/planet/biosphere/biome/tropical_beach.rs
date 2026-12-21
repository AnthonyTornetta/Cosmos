//! Tropical beach biome: sand and palms along hot coasts.

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{
        biome::{Biome, TreeSpecies},
        block_layers::BlockLayers,
    },
};

use super::RegisterBiomesSet;

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    let block = |id: &str| block_registry.from_id(id).unwrap_or_else(|| panic!("{id} missing"));

    registry.register(
        Biome::new(
            "cosmos:tropical_beach",
            BlockLayers::default()
                .add_fixed_layer("cosmos:sand", &block_registry, 0)
                .expect("cosmos:sand missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Palm, block("cosmos:palm_log"), block("cosmos:palm_leaf"), 1.0)
        .with_tree_density(0.12),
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
