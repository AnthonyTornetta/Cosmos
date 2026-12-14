//! Contains logic related to the localized formation of terrain

use bevy::{platform::collections::HashSet, prelude::*};
use cosmos_core::{
    registry::Registry,
    state::GameState,
    structure::{
        coordinates::ChunkCoordinate,
        planet::generation::biome::{Biome, BiosphereBiomesRegistry},
    },
};

use super::BiosphereMarkerComponent;

pub mod badlands;
pub mod beach;
pub mod cherry_grove;
pub mod crystal_fields;
pub mod desert;
pub mod fungal_forest;
pub mod glacier;
pub mod ice;
pub mod jungle;
pub mod molten;
pub mod mountain;
pub mod ocean;
pub mod plains;
pub mod savanna;
pub mod snowy_peaks;
pub mod stony_shore;
pub mod swamp;
pub mod taiga;
pub mod temperate_forest;
pub mod tropical_beach;
pub mod tundra;
pub mod volcanic_ashlands;

fn construct_lookup_tables(mut registry: ResMut<Registry<BiosphereBiomesRegistry>>) {
    for registry in registry.iter_mut() {
        registry.construct_lookup_table();
    }
}

#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
/// System set to avoid ambiguity issues
pub enum CreateBiosphereSet {
    /// Responsible for adding biospheres to the [`Registry<BiosphereBiomesRegistry>`].
    CreateBiospheres,
}

fn create_biosphere_registry<T: BiosphereMarkerComponent>(mut registry: ResMut<Registry<BiosphereBiomesRegistry>>) {
    registry.register(BiosphereBiomesRegistry::new(T::unlocalized_name()));
}

/// This will setup the biosphere registry and construct the lookup tables at the end of [`GameState::PostLoading`]
///
/// You don't normally have to call this manually, because is automatically called in `register_biosphere`
pub fn create_biosphere_biomes_registry<T: BiosphereMarkerComponent>(app: &mut App) {
    app.add_systems(
        OnEnter(GameState::PreLoading),
        create_biosphere_registry::<T>
            .in_set(CreateBiosphereSet::CreateBiospheres)
            .ambiguous_with(CreateBiosphereSet::CreateBiospheres),
    );
}

#[derive(Message)]
/// This event is sent whenever a chunk needs its features generated
pub struct GenerateChunkFeaturesMessage {
    /// The biomes that should generate features for this chunk
    pub included_biomes: HashSet<u16>,
    // pub biome_ids: Box<[u16; CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE]>,
    /// The chunk that needs its features generated
    pub chunk: ChunkCoordinate,
    /// The structure the chunk is on
    pub structure_entity: Entity,
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// When registering a new biome, put it here
pub enum RegisterBiomesSet {
    /// When registering a new biome, put it here. You should also make yourself ambiguous with this set.
    RegisterBiomes,
}

pub(super) fn register(app: &mut App) {
    app.add_message::<GenerateChunkFeaturesMessage>()
        .add_systems(OnExit(GameState::PostLoading), construct_lookup_tables);

    app.configure_sets(OnEnter(GameState::PreLoading), CreateBiosphereSet::CreateBiospheres);

    app.configure_sets(OnEnter(GameState::PostLoading), RegisterBiomesSet::RegisterBiomes);

    ice::register(app);
    molten::register(app);
    desert::register(app);
    plains::register(app);
    ocean::register(app);
    beach::register(app);
    mountain::register(app);
    snowy_peaks::register(app);
    stony_shore::register(app);
    tropical_beach::register(app);
    glacier::register(app);
    tundra::register(app);
    taiga::register(app);
    temperate_forest::register(app);
    savanna::register(app);
    badlands::register(app);
    jungle::register(app);
    swamp::register(app);
    cherry_grove::register(app);
    fungal_forest::register(app);
    crystal_fields::register(app);
    volcanic_ashlands::register(app);
}
