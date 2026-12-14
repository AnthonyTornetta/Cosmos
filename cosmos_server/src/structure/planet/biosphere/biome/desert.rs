//! Desert biome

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
    let cactus = block_registry.from_id("cosmos:cactus").expect("Cactus missing");

    registry.register(
        Biome::new(
            "cosmos:desert",
            BlockLayers::default()
                .add_fixed_layer("cosmos:sand", &block_registry, 0)
                .expect("Sand missing")
                .add_fixed_layer("cosmos:stone", &block_registry, 4)
                .expect("Stone missing"),
        )
        // Cacti have no leaves.
        .with_tree(TreeSpecies::Cactus, cactus, cactus, 1.0)
        .with_tree_density(0.1)
        .with_decoration(
            Decoration::Plant(block_registry.from_id("cosmos:dead_bush").expect("Dead bush missing").clone()),
            0.02,
        ),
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
