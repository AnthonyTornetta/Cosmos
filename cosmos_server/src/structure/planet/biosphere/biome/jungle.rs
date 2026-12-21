//! Jungle biome: hot, wet, and thick with tall trees.

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{
        biome::{Biome, Decoration, TreeSpecies},
        block_layers::BlockLayers,
    },
};

use super::RegisterBiomesSet;

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    let block = |id: &str| block_registry.from_id(id).unwrap_or_else(|| panic!("{id} missing"));

    registry.register(
        Biome::new(
            "cosmos:jungle",
            BlockLayers::default()
                .add_fixed_layer("cosmos:grass", &block_registry, 0)
                .expect("cosmos:grass missing")
                .add_fixed_layer("cosmos:dirt", &block_registry, 1)
                .expect("cosmos:dirt missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Jungle, block("cosmos:jungle_log"), block("cosmos:jungle_leaf"), 1.0)
        .with_tree(TreeSpecies::Broadleaf, block("cosmos:jungle_log"), block("cosmos:jungle_leaf"), 0.4)
        .with_tree_density(0.9)
        .with_decoration(Decoration::Plant(block("cosmos:fern").clone()), 0.15)
        .with_decoration(Decoration::Plant(block("cosmos:short_grass").clone()), 0.1),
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
