//! Swamp biome: warm, wet lowlands of mud and mangroves.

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
            "cosmos:swamp",
            BlockLayers::default()
                .add_fixed_layer("cosmos:mud", &block_registry, 0)
                .expect("cosmos:mud missing")
                .add_fixed_layer("cosmos:dirt", &block_registry, 2)
                .expect("cosmos:dirt missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 6)
                .expect("cosmos:stone missing"),
        )
        .with_tree(
            TreeSpecies::Mangrove,
            block("cosmos:mangrove_log"),
            block("cosmos:mangrove_leaf"),
            1.0,
        )
        .with_tree_density(0.5)
        .with_decoration(Decoration::Plant(block("cosmos:small_mushroom").clone()), 0.04)
        .with_decoration(Decoration::Plant(block("cosmos:short_grass").clone()), 0.08),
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
