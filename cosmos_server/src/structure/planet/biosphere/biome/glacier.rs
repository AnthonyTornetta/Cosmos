//! Glacier biome: the coldest lowlands, packed ice over ice.

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    registry::Registry,
    state::GameState,
    structure::planet::generation::{biome::Biome, block_layers::BlockLayers},
};

use super::RegisterBiomesSet;

fn register_biome(mut registry: ResMut<Registry<Biome>>, block_registry: Res<Registry<Block>>) {
    registry.register(Biome::new(
        "cosmos:glacier",
        BlockLayers::default()
            .add_fixed_layer("cosmos:packed_ice", &block_registry, 0)
            .expect("cosmos:packed_ice missing")
            .add_fixed_layer("cosmos:ice", &block_registry, 3)
            .expect("cosmos:ice missing")
            .add_fixed_layer("cosmos:stone", &block_registry, 10)
            .expect("cosmos:stone missing"),
    ));
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        OnExit(GameState::Loading),
        register_biome
            .in_set(RegisterBiomesSet::RegisterBiomes)
            .ambiguous_with(RegisterBiomesSet::RegisterBiomes),
    );
}
