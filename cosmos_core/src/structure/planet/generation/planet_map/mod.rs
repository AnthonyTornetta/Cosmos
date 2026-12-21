//! Each planet's map: a coarse cube map of its whole surface (plates, erosion, lakes, rivers and
//! climate) that terrain generation reads from.
//!
//! The server and every client generate the map themselves from the planet's seed (see
//! [`generator`] for why that gives identical maps). Generation runs on a background thread when
//! a planet appears; chunks and distant terrain of that planet wait for it.

pub mod gpu;

pub use cosmos_planet_map as generator;

use std::{sync::Arc, time::Instant};

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures_lite::future},
};

use crate::{
    registry::Registry,
    structure::{
        Structure,
        planet::biosphere::{Biosphere, BiosphereMarker},
    },
};

use super::terrain_generation::PlanetTerrainSeed;
pub use generator::{MapSettings, PlanetMapData};

#[derive(Component, Clone, Debug)]
/// A planet's finished map.
pub struct PlanetMap(pub Arc<PlanetMapData>);

#[derive(Component)]
struct GeneratingPlanetMap(Task<PlanetMapData>);

fn start_generating_maps(
    q_planets: Query<
        (Entity, &Structure, &PlanetTerrainSeed, &BiosphereMarker),
        (Without<PlanetMap>, Without<GeneratingPlanetMap>),
    >,
    biospheres: Res<Registry<Biosphere>>,
    mut commands: Commands,
) {
    for (entity, structure, seed, biosphere_marker) in q_planets.iter() {
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let sea_level = biosphere.sea_level(structure.block_dimensions().x) as f32;
        let settings = MapSettings {
            seed: seed.value(),
            sea_level,
            max_height: structure.block_dimensions().x as f32 / 2.0 - sea_level,
        };

        let task = AsyncComputeTaskPool::get().spawn(async move {
            let started = Instant::now();
            let map = generator::generate(&settings);
            info!(
                "Generated planet map ({0}x{0} per face, {1} river segments) in {2:.2}s",
                map.grid.n,
                map.rivers.len(),
                started.elapsed().as_secs_f32()
            );
            map
        });
        commands.entity(entity).insert(GeneratingPlanetMap(task));
    }
}

fn finish_generating_maps(mut q_tasks: Query<(Entity, &mut GeneratingPlanetMap)>, mut commands: Commands) {
    for (entity, mut task) in q_tasks.iter_mut() {
        let Some(map) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<GeneratingPlanetMap>()
            .insert(PlanetMap(Arc::new(map)));
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, (start_generating_maps, finish_generating_maps).chain());
}
