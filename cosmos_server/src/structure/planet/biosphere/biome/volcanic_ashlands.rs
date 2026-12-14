//! Volcanic ashlands biome: rare stretches of ash and basalt, with molten vents.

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
            "cosmos:volcanic_ashlands",
            BlockLayers::default()
                .add_fixed_layer("cosmos:ash", &block_registry, 0)
                .expect("cosmos:ash missing")
                .add_fixed_layer("cosmos:basalt", &block_registry, 2)
                .expect("cosmos:basalt missing"),
        )
        .with_tree(TreeSpecies::Dead, block("cosmos:dead_log"), block("cosmos:dead_log"), 1.0)
        .with_tree_density(0.02)
        .with_decoration(Decoration::Ground(block("cosmos:molten_stone").clone()), 0.01)
        .with_decoration(Decoration::Boulder(block("cosmos:basalt").clone()), 0.01),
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
