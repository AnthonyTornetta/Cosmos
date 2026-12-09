//! Draws planets as heightfields: a quadtree of terrain patches on each cube face, refined near the
//! camera.
//!
//! Patch heights come from the same biosphere surface function that generates voxel chunks
//! (`surface_patches.wesl`), so the heightfield matches the real terrain. Close to the camera,
//! where the voxel LOD draws terrain (see [`super::lods::MAX_VOXEL_LOD_SCALE`]), patches leave
//! holes for the voxels.

use std::{collections::VecDeque, sync::Arc};

use bevy::{
    asset::RenderAssetUsages,
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{Indices, PrimitiveTopology},
    platform::collections::{HashMap, HashSet},
    prelude::*,
};
use bevy_app_compute::prelude::{AppComputeWorker, AppComputeWorkerPlugin, BevyEasyComputeSet};
use cosmos_core::{
    block::Block,
    ecs::NeedsDespawned,
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::{
        Structure,
        lod::LodComponent,
        planet::{
            Planet,
            biosphere::{Biosphere, BiosphereMarker},
            generation::{
                biome::{Biome, BiomeParameters, BiosphereBiomesRegistry},
                terrain_generation::{GenerationParams, PlanetTerrainSeed, U32Vec4},
            },
        },
        shared::DespawnWithStructure,
    },
};
use rayon::prelude::*;

use crate::rendering::MainCamera;

use super::lods::voxel_lod_coverage;

mod mesh;
mod quadtree;
mod worker;

use mesh::{PatchContext, PatchMesh, build_patch_mesh};
use quadtree::{NodeKey, max_level, select};
use worker::{MAX_PATCHES, NODES_PER_PATCH, PatchParams, SurfaceNode, SurfacePatchWorker};

/// Patches that haven't been drawn for this long are deleted (except each face's root).
const UNUSED_PATCH_LIFETIME_SECS: f32 = 10.0;

struct PatchState {
    /// GPU samples, kept so the mesh can be rebuilt when the voxel LOD's area changes.
    samples: Option<Arc<Vec<SurfaceNode>>>,
    /// The mesh entity. `Some` once the patch can be drawn.
    entity: Option<Entity>,
    /// Waiting for (or being evaluated by) the GPU.
    requested: bool,
    /// The mesh must be rebuilt from `samples`.
    needs_mesh: bool,
    /// Elapsed seconds when this patch was last visible or needed.
    last_used: f32,
}

#[derive(Component, Default)]
/// A planet's heightfield patches.
struct PlanetSurface {
    patches: HashMap<NodeKey, PatchState>,
    /// Planet-local boxes drawn by the voxel LOD.
    voxel_coverage: Vec<(Vec3, Vec3)>,
}

#[derive(Resource, Default)]
/// Patches queued for the GPU, and the batch it is working on.
struct PatchQueue {
    queued: VecDeque<(Entity, NodeKey)>,
    in_flight: Vec<(Entity, NodeKey)>,
}

#[derive(Resource)]
struct SurfaceMaterial(Handle<StandardMaterial>);

fn create_material(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.95,
        reflectance: 0.05,
        ..Default::default()
    });
    commands.insert_resource(SurfaceMaterial(material));
}

fn add_planet_surface(mut commands: Commands, q_planets: Query<Entity, (With<Planet>, With<BiosphereMarker>, Without<PlanetSurface>)>) {
    for entity in &q_planets {
        commands.entity(entity).insert(PlanetSurface::default());
    }
}

/// Sea level as the server's chunk generation uses it.
fn sea_level(structure: &Structure, biosphere: &Biosphere) -> f32 {
    biosphere.sea_level(structure.block_dimensions().x) as f32
}

/// How often each planet's voxel LOD area is checked. The LOD renderer marks nodes as meshed
/// without triggering change detection, so this polls.
const COVERAGE_CHECK_INTERVAL_SECS: f32 = 0.25;

fn update_voxel_coverage(
    time: Res<Time>,
    mut last_check: Local<f32>,
    mut q_planets: Query<(&LodComponent, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
) {
    let now = time.elapsed_secs();
    if now - *last_check < COVERAGE_CHECK_INTERVAL_SECS {
        return;
    }
    *last_check = now;

    for (lod, structure, biosphere_marker, mut surface) in &mut q_planets {
        let Ok(lod) = lod.0.try_lock() else {
            // Being meshed; check again next time.
            continue;
        };
        let coverage = voxel_lod_coverage(&lod, structure.chunk_dimensions().x, structure.block_dimensions().x);
        drop(lod);

        if coverage == surface.voxel_coverage {
            continue;
        }
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let sea = sea_level(structure, biosphere);

        // Rebuild every patch that overlaps the old or the new coverage.
        let changed: Vec<(Vec3, Vec3)> = surface.voxel_coverage.iter().chain(coverage.iter()).copied().collect();
        for (key, patch) in surface.patches.iter_mut() {
            if patch.samples.is_none() {
                continue;
            }
            let (center, radius) = key.bounds(sea);
            if changed.iter().any(|(min, max)| center.clamp(*min, *max).distance(center) <= radius) {
                patch.needs_mesh = true;
            }
        }
        surface.voxel_coverage = coverage;
    }
}

fn select_patches(
    time: Res<Time>,
    q_camera: Query<&GlobalTransform, With<MainCamera>>,
    mut q_planets: Query<(Entity, &GlobalTransform, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    mut q_visibility: Query<&mut Visibility>,
    biospheres: Res<Registry<Biosphere>>,
    mut queue: ResMut<PatchQueue>,
    mut commands: Commands,
) {
    let Ok(camera) = q_camera.single() else {
        return;
    };
    let now = time.elapsed_secs();

    for (planet_entity, planet_transform, structure, biosphere_marker, mut surface) in &mut q_planets {
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let sea = sea_level(structure, biosphere);
        let camera_local = planet_transform.affine().inverse().transform_point3(camera.translation());

        let selection = select(camera_local, sea, max_level(sea), |key| {
            surface.patches.get(&key).is_some_and(|p| p.entity.is_some())
        });

        let visible: HashSet<NodeKey> = selection.visible.iter().copied().collect();
        for (key, patch) in surface.patches.iter_mut() {
            let Some(entity) = patch.entity else {
                continue;
            };
            let is_visible = visible.contains(key);
            if is_visible {
                patch.last_used = now;
            }
            if let Ok(mut visibility) = q_visibility.get_mut(entity) {
                visibility.set_if_neq(if is_visible { Visibility::Inherited } else { Visibility::Hidden });
            }
        }

        for key in selection.wanted {
            let patch = surface.patches.entry(key).or_insert(PatchState {
                samples: None,
                entity: None,
                requested: false,
                needs_mesh: false,
                last_used: now,
            });
            patch.last_used = now;
            if !patch.requested && patch.samples.is_none() {
                patch.requested = true;
                queue.queued.push_back((planet_entity, key));
            }
        }

        // Ancestors of visible patches stay alive: they're what gets drawn when the camera leaves.
        let mut keep: HashSet<NodeKey> = HashSet::new();
        for key in &selection.visible {
            let mut k = *key;
            while k.level > 0 {
                k = NodeKey {
                    face: k.face,
                    level: k.level - 1,
                    x: k.x / 2,
                    y: k.y / 2,
                };
                if !keep.insert(k) {
                    break;
                }
            }
        }
        surface.patches.retain(|key, patch| {
            let expired = key.level > 0 && !patch.requested && !keep.contains(key) && now - patch.last_used > UNUSED_PATCH_LIFETIME_SECS;
            if expired && let Some(entity) = patch.entity {
                commands.entity(entity).insert(NeedsDespawned);
            }
            !expired
        });
    }
}

fn send_patches_to_gpu(
    mut queue: ResMut<PatchQueue>,
    mut worker: ResMut<AppComputeWorker<SurfacePatchWorker>>,
    q_planets: Query<(&Structure, &BiosphereMarker, &PlanetTerrainSeed, &PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
) {
    if !queue.in_flight.is_empty() || queue.queued.is_empty() {
        return;
    }

    let mut params = [PatchParams::default(); MAX_PATCHES];
    let mut batch = Vec::with_capacity(MAX_PATCHES);
    while batch.len() < MAX_PATCHES {
        let Some((planet, key)) = queue.queued.pop_front() else {
            break;
        };
        let Ok((structure, biosphere_marker, seed, _)) = q_planets.get(planet) else {
            continue;
        };
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };

        let spacing = key.span() / worker::PATCH_QUADS as f32;
        let [u, v] = key.corner();
        params[batch.len()] = PatchParams {
            generation: GenerationParams {
                chunk_coords: Vec4::ZERO,
                terrain_seed: seed.as_gpu_value(),
                sea_level: Vec4::splat(sea_level(structure, biosphere)),
                scale: Vec4::ONE,
                biosphere_id: U32Vec4::splat(biosphere.id() as u32),
            },
            // Node (0, 0) is the border node one step outside the patch's corner.
            region: Vec4::new(u - spacing, v - spacing, spacing, 0.0),
            face: U32Vec4::splat(key.face as u32),
        };
        batch.push((planet, key));
    }

    if batch.is_empty() {
        return;
    }

    worker.write("patches", &params);
    worker.write("patch_count", &(batch.len() as u32));
    worker.execute();
    queue.in_flight = batch;
}

fn read_patches_from_gpu(
    mut queue: ResMut<PatchQueue>,
    worker: Res<AppComputeWorker<SurfacePatchWorker>>,
    mut q_planets: Query<&mut PlanetSurface>,
) {
    if queue.in_flight.is_empty() || !worker.ready() {
        return;
    }

    let nodes: Vec<SurfaceNode> = worker.try_read_vec("patch_nodes").expect("Failed to read surface patches!");
    for (i, (planet, key)) in std::mem::take(&mut queue.in_flight).into_iter().enumerate() {
        let Ok(mut surface) = q_planets.get_mut(planet) else {
            continue;
        };
        let Some(patch) = surface.patches.get_mut(&key) else {
            continue;
        };
        patch.requested = false;
        patch.samples = Some(Arc::new(nodes[i * NODES_PER_PATCH..(i + 1) * NODES_PER_PATCH].to_vec()));
        patch.needs_mesh = true;
    }
}

/// sRGB color for terrain of a biome, before slope shading.
fn biome_color(unlocalized_name: &str) -> Color {
    match unlocalized_name {
        "cosmos:plains" => Color::srgb(0.33, 0.52, 0.22),
        "cosmos:desert" => Color::srgb(0.84, 0.76, 0.52),
        // Beaches and the sea floor next to the coast.
        "cosmos:ocean" => Color::srgb(0.78, 0.72, 0.52),
        "cosmos:ice" => Color::srgb(0.86, 0.91, 0.96),
        "cosmos:molten" => Color::srgb(0.24, 0.12, 0.09),
        _ => Color::srgb(0.5, 0.5, 0.5),
    }
}

/// Color of a biosphere's sea, from the block that fills it.
fn sea_color(sea_block: &str) -> Color {
    match sea_block {
        "cosmos:lava" => Color::srgb(0.95, 0.35, 0.05),
        _ => Color::srgb(0.12, 0.28, 0.55),
    }
}

fn to_vertex_color(color: Color) -> [f32; 4] {
    color.to_linear().to_f32_array()
}

fn build_patch_meshes(
    mut commands: Commands,
    mut q_planets: Query<(Entity, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
    biosphere_biomes: Res<Registry<BiosphereBiomesRegistry>>,
    biomes: Res<Registry<Biome>>,
    blocks: Res<Registry<Block>>,
    material: Res<SurfaceMaterial>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let rock = Color::srgb(0.42, 0.40, 0.38);

    for (planet_entity, structure, biosphere_marker, mut surface) in &mut q_planets {
        let todo: Vec<(NodeKey, Arc<Vec<SurfaceNode>>)> = surface
            .patches
            .iter()
            .filter(|(_, p)| p.needs_mesh)
            .filter_map(|(k, p)| Some((*k, p.samples.clone()?)))
            .collect();
        if todo.is_empty() {
            continue;
        }

        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let Some(this_biomes) = biosphere_biomes.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let sea_block = biosphere.sea_level_block().and_then(|b| blocks.from_id(b));

        let color = |s: &SurfaceNode, steepness: f32| {
            let biome = this_biomes.ideal_biome_for(
                BiomeParameters {
                    ideal_temperature: s.temperature.clamp(0.0, 99.9),
                    ideal_humidity: s.humidity.clamp(0.0, 99.9),
                    ideal_elevation: s.elevation.clamp(0.0, 100.0),
                },
                &biomes,
            );
            let base = biome_color(biome.unlocalized_name());
            // Steep ground shows bare rock.
            let rockiness = ((steepness - 0.25) / 0.25).clamp(0.0, 1.0);
            to_vertex_color(base.mix(&rock, rockiness))
        };
        let context = PatchContext {
            sea_level: sea_level(structure, biosphere),
            has_sea: sea_block.is_some(),
            voxel_coverage: &surface.voxel_coverage,
            color: &color,
            sea_color: to_vertex_color(sea_color(sea_block.map(|b| b.unlocalized_name()).unwrap_or_default())),
        };

        let built: Vec<(NodeKey, PatchMesh)> = todo
            .par_iter()
            .map(|(key, samples)| (*key, build_patch_mesh(*key, samples, &context)))
            .collect();

        for (key, patch_mesh) in built {
            let Some(patch) = surface.patches.get_mut(&key) else {
                continue;
            };
            patch.needs_mesh = false;

            let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, patch_mesh.positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, patch_mesh.normals);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, patch_mesh.colors);
            mesh.insert_indices(Indices::U32(patch_mesh.indices));
            let mesh = meshes.add(mesh);

            // Replacing a mesh keeps the entity (and its visibility); new patches start hidden
            // until the next selection shows them.
            let entity = match patch.entity {
                Some(entity) => entity,
                None => {
                    let entity = commands
                        .spawn((
                            Name::new(format!("Surface patch {key:?}")),
                            Visibility::Hidden,
                            NotShadowCaster,
                            NotShadowReceiver,
                            DespawnWithStructure,
                            MeshMaterial3d(material.0.clone()),
                        ))
                        .id();
                    commands.entity(planet_entity).add_child(entity);
                    patch.entity = Some(entity);
                    entity
                }
            };
            commands
                .entity(entity)
                .insert((Mesh3d(mesh), Transform::from_translation(patch_mesh.origin)));
        }
    }
}

fn reset_patch_queue(mut commands: Commands) {
    commands.insert_resource(PatchQueue::default());
}

pub(super) fn register(app: &mut App) {
    app.add_plugins(AppComputeWorkerPlugin::<SurfacePatchWorker>::default())
        .init_resource::<PatchQueue>()
        .add_systems(Startup, create_material)
        .add_systems(OnExit(GameState::LoadingWorld), worker::add_surface_patch_worker)
        .add_systems(
            OnEnter(GameState::Playing),
            worker::send_permutation_table.run_if(resource_exists::<AppComputeWorker<SurfacePatchWorker>>),
        )
        .add_systems(
            Update,
            (
                add_planet_surface,
                update_voxel_coverage,
                select_patches,
                send_patches_to_gpu,
                read_patches_from_gpu,
                build_patch_meshes,
            )
                .chain()
                .before(BevyEasyComputeSet::ExtractPipelines)
                .run_if(resource_exists::<AppComputeWorker<SurfacePatchWorker>>)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(OnExit(GameState::Playing), reset_patch_queue);
}
