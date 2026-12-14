//! Creates a grass planet

use bevy::prelude::*;
use cosmos_core::{
    registry::Registry,
    structure::{
        coordinates::ChunkCoordinate,
        planet::generation::{
            biome::{Biome, BiomeParameters, BiomeRange, BiosphereBiomesRegistry},
            biome_rules::elevation_for_height,
        },
    },
};

use crate::GameState;

use super::{BiosphereMarkerComponent, TGenerateChunkMessage, TemperatureRange, biome::RegisterBiomesSet, register_biosphere};

#[derive(Component, Debug, Default, Clone, Copy, TypePath)]
/// Marks that this is for a grass biosphere
pub struct GrassBiosphereMarker;

impl BiosphereMarkerComponent for GrassBiosphereMarker {
    fn unlocalized_name() -> &'static str {
        "cosmos:grass"
    }
}

/// Marks that a grass chunk needs generated
#[derive(Debug, Message)]
pub struct GrassChunkNeedsGeneratedMessage {
    coords: ChunkCoordinate,
    structure_entity: Entity,
}

impl TGenerateChunkMessage for GrassChunkNeedsGeneratedMessage {
    fn new(coords: ChunkCoordinate, structure_entity: Entity) -> Self {
        Self { coords, structure_entity }
    }

    fn get_structure_entity(&self) -> Entity {
        self.structure_entity
    }

    fn get_chunk_coordinates(&self) -> ChunkCoordinate {
        self.coords
    }
}

/// Height (blocks above sea level) above which trees stop and mountains are bare stone.
const TREELINE: f32 = 220.0;
/// Height above which cold mountain tops are covered in snow.
const SNOWLINE: f32 = 300.0;
/// Beaches reach this far above the sea...
const BEACH_TOP: f32 = 4.0;
/// ...and the sea floor is sand down to this depth (the ocean biome below it).
const SHORE_DEPTH: f32 = -10.0;
/// Mountain tops only get snow below this temperature.
const SNOW_MAX_TEMPERATURE: f32 = 30.0;

fn register_biosphere_biomes(
    biome_registry: Res<Registry<Biome>>,
    mut biosphere_biomes_registry: ResMut<Registry<BiosphereBiomesRegistry>>,
) {
    let biosphere_registry = biosphere_biomes_registry
        .from_id_mut(GrassBiosphereMarker::unlocalized_name())
        .expect("Missing grass biosphere registry!");

    // Above the beaches and below the treeline. Above it, only the mountain biomes generate,
    // whatever the climate.
    let lowlands = BiomeRange::ANY.height(BEACH_TOP..TREELINE);

    if let Some(ocean) = biome_registry.from_id("cosmos:ocean") {
        biosphere_registry.register(
            ocean,
            BiomeParameters {
                ideal_elevation: elevation_for_height(-50.0),
                ideal_humidity: 55.0,
                ideal_temperature: 55.0,
            },
            BiomeRange::ANY.height(f32::NEG_INFINITY..SHORE_DEPTH),
        );
    } else {
        warn!("Missing ocean biome!");
    }

    if let Some(beach) = biome_registry.from_id("cosmos:beach") {
        biosphere_registry.register(
            beach,
            BiomeParameters {
                ideal_elevation: elevation_for_height(0.0),
                ideal_humidity: 55.0,
                ideal_temperature: 55.0,
            },
            BiomeRange::ANY.height(SHORE_DEPTH..BEACH_TOP),
        );
    } else {
        warn!("Missing beach biome!");
    }

    if let Some(plains) = biome_registry.from_id("cosmos:plains") {
        biosphere_registry.register(
            plains,
            BiomeParameters {
                ideal_elevation: elevation_for_height(20.0),
                ideal_humidity: 55.0,
                ideal_temperature: 55.0,
            },
            lowlands.clone(),
        );
    } else {
        warn!("Missing plains biome!");
    }

    if let Some(desert) = biome_registry.from_id("cosmos:desert") {
        biosphere_registry.register(
            desert,
            BiomeParameters {
                // Hot and dry: the subtropics and the far side of mountains from the sea.
                ideal_elevation: elevation_for_height(20.0),
                ideal_humidity: 15.0,
                ideal_temperature: 85.0,
            },
            lowlands.clone(),
        );
    } else {
        warn!("Missing desert biome!");
    }

    if let Some(mountain) = biome_registry.from_id("cosmos:mountain") {
        biosphere_registry.register(
            mountain,
            BiomeParameters {
                ideal_elevation: elevation_for_height(TREELINE),
                ideal_humidity: 50.0,
                ideal_temperature: 60.0,
            },
            BiomeRange::ANY.height(TREELINE..f32::INFINITY),
        );
    } else {
        warn!("Missing mountain biome!");
    }

    if let Some(snowy_peaks) = biome_registry.from_id("cosmos:snowy_peaks") {
        biosphere_registry.register(
            snowy_peaks,
            BiomeParameters {
                ideal_elevation: elevation_for_height(SNOWLINE),
                ideal_humidity: 50.0,
                // Splits from mountains halfway to theirs (60), at the top of this range.
                ideal_temperature: 0.0,
            },
            BiomeRange::ANY
                .height(SNOWLINE..f32::INFINITY)
                .temperature(0.0..SNOW_MAX_TEMPERATURE),
        );
    } else {
        warn!("Missing snowy peaks biome!");
    }
}

pub(super) fn register(app: &mut App) {
    register_biosphere::<GrassBiosphereMarker, GrassChunkNeedsGeneratedMessage>(
        app,
        TemperatureRange::new(10.0, 500.0),
        0.75,
        Some("cosmos:water"),
    );

    app.add_systems(
        OnEnter(GameState::PostLoading),
        register_biosphere_biomes
            .in_set(RegisterBiomesSet::RegisterBiomes)
            .ambiguous_with(RegisterBiomesSet::RegisterBiomes),
    );
}
