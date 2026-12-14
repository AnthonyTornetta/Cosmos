//! Savanna biome: hot, dry grassland with scattered acacias.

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
            "cosmos:savanna",
            BlockLayers::default()
                .add_fixed_layer("cosmos:dry_grass", &block_registry, 0)
                .expect("cosmos:dry_grass missing")
                .add_fixed_layer("cosmos:dirt", &block_registry, 1)
                .expect("cosmos:dirt missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Acacia, block("cosmos:acacia_log"), block("cosmos:acacia_leaf"), 1.0)
        .with_tree_density(0.1)
        .with_decoration(Decoration::Plant(block("cosmos:short_grass").clone()), 0.2)
        .with_decoration(Decoration::Plant(block("cosmos:dead_bush").clone()), 0.02),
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
