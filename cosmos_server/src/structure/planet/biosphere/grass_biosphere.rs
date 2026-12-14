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

/// Biomes are only checked against each other where their ranges overlap; there the one with the
/// nearest ideal (height, humidity, temperature) wins, unless one has priority.
fn register_biosphere_biomes(
    biome_registry: Res<Registry<Biome>>,
    mut biosphere_biomes_registry: ResMut<Registry<BiosphereBiomesRegistry>>,
) {
    let biosphere_registry = biosphere_biomes_registry
        .from_id_mut(GrassBiosphereMarker::unlocalized_name())
        .expect("Missing grass biosphere registry!");

    let any = BiomeRange::ANY;
    // Above the beaches and below the treeline. Above it, only the mountain biomes generate,
    // whatever the climate.
    let lowlands = any.clone().height(BEACH_TOP..TREELINE);
    let shore = any.clone().height(SHORE_DEPTH..BEACH_TOP);
    let up_high = |from: f32| any.clone().height(from..f32::INFINITY);

    // (biome, ideal (height in blocks, humidity, temperature), where it generates)
    let biomes = [
        (
            "cosmos:ocean",
            (-50.0, 55.0, 55.0),
            any.clone().height(f32::NEG_INFINITY..SHORE_DEPTH),
        ),
        // Shores: gravel where it's cold, palms where it's hot.
        ("cosmos:stony_shore", (0.0, 50.0, 15.0), shore.clone().temperature(0.0..25.0)),
        ("cosmos:beach", (0.0, 50.0, 45.0), shore.clone().temperature(25.0..62.0)),
        ("cosmos:tropical_beach", (0.0, 50.0, 80.0), shore.clone().temperature(62.0..101.0)),
        // Cold.
        ("cosmos:glacier", (20.0, 50.0, 5.0), lowlands.clone().temperature(0.0..12.0)),
        ("cosmos:tundra", (20.0, 50.0, 18.0), lowlands.clone().temperature(12.0..25.0)),
        (
            "cosmos:taiga",
            (20.0, 65.0, 33.0),
            lowlands.clone().temperature(25.0..42.0).humidity(50.0..101.0),
        ),
        // Temperate.
        (
            "cosmos:plains",
            (20.0, 45.0, 48.0),
            lowlands.clone().temperature(25.0..62.0).humidity(0.0..60.0),
        ),
        (
            "cosmos:temperate_forest",
            (20.0, 70.0, 52.0),
            lowlands.clone().temperature(42.0..62.0).humidity(60.0..101.0),
        ),
        // Hot: humidity on land rarely drops much below 30, so deserts start at 45.
        (
            "cosmos:jungle",
            (20.0, 75.0, 85.0),
            lowlands.clone().temperature(62.0..101.0).humidity(62.0..101.0),
        ),
        (
            "cosmos:savanna",
            (20.0, 50.0, 75.0),
            lowlands.clone().temperature(62.0..101.0).humidity(45.0..62.0),
        ),
        (
            "cosmos:desert",
            (20.0, 30.0, 80.0),
            lowlands.clone().temperature(62.0..101.0).humidity(0.0..45.0),
        ),
        // These are mostly about where they are, so they win over the biomes above in their ranges.
        (
            "cosmos:swamp",
            (6.0, 80.0, 65.0),
            any.clone()
                .height(BEACH_TOP..14.0)
                .temperature(45.0..85.0)
                .humidity(65.0..101.0)
                .with_priority(),
        ),
        (
            "cosmos:badlands",
            (150.0, 35.0, 75.0),
            any.clone()
                .height(40.0..TREELINE)
                .temperature(62.0..101.0)
                .humidity(0.0..50.0)
                .with_priority(),
        ),
        // Above the treeline.
        ("cosmos:mountain", (TREELINE, 50.0, 60.0), up_high(TREELINE)),
        (
            "cosmos:snowy_peaks",
            // Splits from mountains halfway to theirs (60), at the top of this range.
            (SNOWLINE, 50.0, 0.0),
            up_high(SNOWLINE).temperature(0.0..SNOW_MAX_TEMPERATURE),
        ),
        // Rare patches (see `BiomeRange::rare_patch`), only where their climate suits them.
        (
            "cosmos:cherry_grove",
            (20.0, 60.0, 52.0),
            lowlands.clone().temperature(40.0..65.0).humidity(40.0..101.0).rare_patch(1),
        ),
        (
            "cosmos:fungal_forest",
            (20.0, 70.0, 50.0),
            lowlands.clone().temperature(30.0..75.0).humidity(50.0..101.0).rare_patch(2),
        ),
        ("cosmos:crystal_fields", (100.0, 50.0, 50.0), up_high(20.0).rare_patch(3)),
        ("cosmos:volcanic_ashlands", (100.0, 30.0, 70.0), up_high(BEACH_TOP).rare_patch(4)),
    ];

    for (id, (height, humidity, temperature), range) in biomes {
        let Some(biome) = biome_registry.from_id(id) else {
            warn!("Missing biome {id}!");
            continue;
        };
        biosphere_registry.register(
            biome,
            BiomeParameters {
                ideal_elevation: elevation_for_height(height),
                ideal_humidity: humidity,
                ideal_temperature: temperature,
            },
            range,
        );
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
