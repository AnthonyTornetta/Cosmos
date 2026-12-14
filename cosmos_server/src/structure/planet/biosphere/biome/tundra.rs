//! Tundra biome: cold lowlands of snow over frozen dirt, with few, stunted trees.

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
            "cosmos:tundra",
            BlockLayers::default()
                .add_fixed_layer("cosmos:snow", &block_registry, 0)
                .expect("cosmos:snow missing")
                .add_fixed_layer("cosmos:dirt", &block_registry, 1)
                .expect("cosmos:dirt missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Conifer, block("cosmos:spruce_log"), block("cosmos:spruce_leaf"), 1.0)
        .with_tree(TreeSpecies::Dead, block("cosmos:dead_log"), block("cosmos:dead_log"), 1.0)
        .with_tree_density(0.06)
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
