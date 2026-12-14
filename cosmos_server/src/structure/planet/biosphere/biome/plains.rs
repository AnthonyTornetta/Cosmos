//! Plains biome

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{
        biome::{Decoration, TreeSpecies},
        block_layers::BlockLayers,
    },
};

use super::{Biome, RegisterBiomesSet};

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    let block = |id: &str| block_registry.from_id(id).unwrap_or_else(|| panic!("{id} missing"));

    registry.register(
        Biome::new(
            "cosmos:plains",
            BlockLayers::default()
                .add_fixed_layer("cosmos:grass", &block_registry, 0)
                .expect("Grass missing")
                .add_fixed_layer("cosmos:dirt", &block_registry, 1)
                .expect("Dirt missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("Stone missing"),
        )
        .with_tree(TreeSpecies::Broadleaf, block("cosmos:oak_log"), block("cosmos:oak_leaf"), 1.0)
        .with_tree(TreeSpecies::Conifer, block("cosmos:spruce_log"), block("cosmos:spruce_leaf"), 0.3)
        .with_tree_density(0.12)
        .with_decoration(Decoration::Plant(block("cosmos:short_grass").clone()), 0.25)
        .with_decoration(Decoration::Plant(block("cosmos:flower_red").clone()), 0.015)
        .with_decoration(Decoration::Plant(block("cosmos:flower_yellow").clone()), 0.015),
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
