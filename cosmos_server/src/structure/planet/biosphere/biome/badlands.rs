//! Badlands biome: hot, dry highlands of banded terracotta.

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
            "cosmos:badlands",
            BlockLayers::default()
                .add_fixed_layer("cosmos:red_sand", &block_registry, 0)
                .expect("cosmos:red_sand missing")
                .add_fixed_layer("cosmos:terracotta_orange", &block_registry, 1)
                .expect("cosmos:terracotta_orange missing")
                .add_fixed_layer("cosmos:terracotta_red", &block_registry, 3)
                .expect("cosmos:terracotta_red missing")
                .add_fixed_layer("cosmos:terracotta_tan", &block_registry, 5)
                .expect("cosmos:terracotta_tan missing")
                .add_fixed_layer("cosmos:terracotta_orange", &block_registry, 7)
                .expect("cosmos:terracotta_orange missing")
                .add_fixed_layer("cosmos:terracotta_red", &block_registry, 9)
                .expect("cosmos:terracotta_red missing")
                .add_fixed_layer("cosmos:terracotta_tan", &block_registry, 11)
                .expect("cosmos:terracotta_tan missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 14)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Dead, block("cosmos:dead_log"), block("cosmos:dead_log"), 1.0)
        .with_tree_density(0.03)
        .with_decoration(Decoration::Plant(block("cosmos:dead_bush").clone()), 0.03),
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
