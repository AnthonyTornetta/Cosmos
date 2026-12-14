//! Crystal fields biome: rare fields of crystal spires.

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
            "cosmos:crystal_fields",
            BlockLayers::default()
                .add_fixed_layer("cosmos:stone", &block_registry, 0)
                .expect("cosmos:stone missing"),
        )
        .with_tree(TreeSpecies::Crystal, block("cosmos:crystal"), block("cosmos:glowing_crystal"), 1.0)
        .with_tree_density(0.3)
        .with_decoration(Decoration::Plant(block("cosmos:crystal_shard").clone()), 0.06),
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
