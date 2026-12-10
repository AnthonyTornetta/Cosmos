//! Draws distant planet terrain as block columns: a quadtree of patches on each cube face, refined
//! near the camera.
//!
//! This continues the voxel LOD past its largest scale (see [`super::lods::MAX_VOXEL_LOD_SCALE`]):
//! each patch is a grid of columns of cubes 16, 32, 64, ... blocks wide, aligned with the voxel
//! grid and drawn with the same block textures and LOD material. Column heights come from the same
//! biosphere surface function that generates voxel chunks (`surface_patches.wesl`), quantized the
//! way the voxel LOD quantizes blocks. Where the voxel LOD already draws terrain, patches leave the
//! columns out.

use std::{collections::VecDeque, sync::Arc};

use bevy::{
    light::NotShadowCaster,
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::renderer::RenderQueue,
};
use bevy_app_compute::prelude::{AppComputeWorker, AppComputeWorkerPlugin, BevyEasyComputeSet};
use cosmos_core::{
    block::{Block, block_direction::BlockDirection, block_face::BlockFace, block_rotation::BlockRotation},
    ecs::NeedsDespawned,
    registry::{ReadOnlyRegistry, Registry, identifiable::Identifiable},
    state::GameState,
    structure::{
        Structure,
        chunk::BlockInfo,
        lod::LodComponent,
        planet::{
            Planet,
            biosphere::{Biosphere, BiosphereMarker},
            generation::{
                biome::{Biome, BiomeParameters, BiosphereBiomesRegistry, TreePart, TreeSpecies},
                planet_map::{self, PlanetMap, gpu::PlanetMapSlots},
                terrain_generation::{GenerationParams, PlanetTerrainSeed, U32Vec4},
            },
        },
        shared::DespawnWithStructure,
    },
};
use rayon::prelude::*;

use crate::{
    asset::{
        asset_loading::{BlockNeighbors, BlockTextureIndex},
        materials::{AddMaterialMessage, MaterialDefinition, MaterialType},
    },
    rendering::{BlockMeshRegistry, LodMeshBuilder, MainCamera, MeshBuilder, ReadOnlyBlockMeshRegistry},
};

use super::lods::voxel_lod_coverage;

mod mesh;
mod quadtree;
mod worker;

use mesh::{FaceBlock, PatchContext, PatchFaces, build_patch_faces};
use quadtree::{NodeKey, max_level, select};
use worker::{MAX_PATCHES, NODES_PER_PATCH, PatchParams, SurfaceNode, SurfacePatchWorker};

/// Patches that haven't been drawn for this long are deleted (except each face's root).
const UNUSED_PATCH_LIFETIME_SECS: f32 = 10.0;

struct PatchState {
    /// GPU samples, kept so the mesh can be rebuilt when the voxel LOD's area changes.
    samples: Option<Arc<Vec<SurfaceNode>>>,
    /// The patch's entity (its meshes are children). `Some` once the patch can be drawn.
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

fn add_planet_surface(mut commands: Commands, q_planets: Query<Entity, (With<Planet>, With<BiosphereMarker>, Without<PlanetSurface>)>) {
    for entity in &q_planets {
        commands.entity(entity).insert(PlanetSurface::default());
    }
}

/// Sea level as the server's chunk generation uses it.
fn sea_level(structure: &Structure, biosphere: &Biosphere) -> f32 {
    biosphere.sea_level(structure.block_dimensions().x) as f32
}

fn planet_blocks(structure: &Structure) -> f32 {
    structure.block_dimensions().x as f32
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
            let (center, radius) = key.bounds(planet_blocks(structure), sea);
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

        let blocks = planet_blocks(structure);
        let selection = select(camera_local, blocks, sea, max_level(blocks), |key| {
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
            while let Some(parent) = k.parent() {
                if !keep.insert(parent) {
                    break;
                }
                k = parent;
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

#[derive(Resource, Default)]
/// Which planets' maps are in the patch worker's map buffers.
struct PatchMapSlots(PlanetMapSlots);

fn send_patches_to_gpu(
    mut queue: ResMut<PatchQueue>,
    mut worker: ResMut<AppComputeWorker<SurfacePatchWorker>>,
    q_planets: Query<(&Structure, &BiosphereMarker, &PlanetTerrainSeed, &PlanetSurface, Option<&PlanetMap>)>,
    biospheres: Res<Registry<Biosphere>>,
    mut map_slots: ResMut<PatchMapSlots>,
    render_queue: Res<RenderQueue>,
) {
    if !queue.in_flight.is_empty() || queue.queued.is_empty() {
        return;
    }

    let (Some(texels), Some(rivers)) = (
        worker.get_buffer(planet_map::gpu::TEXELS_BUFFER).cloned(),
        worker.get_buffer(planet_map::gpu::RIVERS_BUFFER).cloned(),
    ) else {
        error!("Surface patch worker is missing its planet map buffers!");
        return;
    };

    map_slots.0.begin_batch();
    // Patches whose planet map isn't ready yet, or doesn't fit on the GPU this time.
    let mut waiting = Vec::new();

    let mut params = [PatchParams::default(); MAX_PATCHES];
    let mut batch = Vec::with_capacity(MAX_PATCHES);
    while batch.len() < MAX_PATCHES {
        let Some((planet, key)) = queue.queued.pop_front() else {
            break;
        };
        let Ok((structure, biosphere_marker, seed, _, map)) = q_planets.get(planet) else {
            continue;
        };
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let Some(map_reference) = map.and_then(|map| map_slots.0.reference(planet, map, &render_queue, &texels, &rivers)) else {
            waiting.push((planet, key));
            continue;
        };

        let spacing = key.cell_size(planet_blocks(structure));
        let [u, v] = key.corner(planet_blocks(structure));
        params[batch.len()] = PatchParams {
            generation: GenerationParams {
                chunk_coords: Vec4::ZERO,
                terrain_seed: seed.as_gpu_value(),
                sea_level: Vec4::splat(sea_level(structure, biosphere)),
                // The column spacing: the shaders draw rivers at least this wide (see `calculate_surface`).
                scale: Vec4::splat(spacing),
                biosphere_id: U32Vec4::splat(biosphere.id() as u32),
                map: map_reference,
            },
            // Column (0, 0) is the border column one step outside the patch's corner.
            region: Vec4::new(u - spacing, v - spacing, spacing, 0.0),
            face: U32Vec4::splat(key.face as u32),
        };
        batch.push((planet, key));
    }

    for item in waiting.into_iter().rev() {
        queue.queued.push_front(item);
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

/// The block rotation of terrain on planet face `face` (+X, -X, +Y, -Y, +Z, -Z): blocks' tops
/// point away from the planet, like `Planet::planet_face_relative` orients generated blocks.
fn face_rotation(face: u8) -> BlockRotation {
    let block_face = match face {
        0 => BlockFace::Right,
        1 => BlockFace::Left,
        2 => BlockFace::Top,
        3 => BlockFace::Bottom,
        4 => BlockFace::Back,
        _ => BlockFace::Front,
    };
    block_face.into()
}

/// The block registries needed to turn faces into meshes.
struct BlockMeshing<'a> {
    meshes: &'a BlockMeshRegistry,
    textures: &'a Registry<BlockTextureIndex>,
    lod_material: &'a MaterialDefinition,
}

/// Builds `patch`'s faces into one mesh per texture-array dimension, relative to `origin`.
///
/// Each face is drawn like a voxel LOD block face of the same size: the block's face model,
/// rotated so the block's top points away from the planet, scaled to the cube, using the block's
/// LOD texture.
fn build_patch_meshes<'a>(
    face: u8,
    patch: &PatchFaces,
    origin: Vec3,
    block_for: impl Fn(FaceBlock) -> Option<&'a Block>,
    meshing: &BlockMeshing,
) -> Vec<(u32, Mesh)> {
    let rotation = face_rotation(face);
    let quat = rotation.as_quat();
    let mut block_info = BlockInfo::default();
    block_info.set_rotation(rotation);

    let mut builders: HashMap<u32, LodMeshBuilder> = HashMap::default();
    for column_face in &patch.faces {
        let Some(block) = block_for(column_face.block) else {
            continue;
        };
        let block_face = rotation.block_face_pointing(BlockDirection::from_vec3(column_face.direction));
        // Only blocks modeled face by face can be drawn one face at a time.
        let Some(mesh_info) = meshing.meshes.get_value(block).and_then(|m| m.info_for_face(block_face, false)) else {
            continue;
        };
        let mut mesh_info = mesh_info.clone();
        for position in mesh_info.positions.iter_mut() {
            *position = (quat * (Vec3::from(*position) * patch.cell)).into();
        }
        for normal in mesh_info.normals.iter_mut() {
            *normal = (quat * Vec3::from(*normal)).into();
        }

        let Some(texture) = meshing
            .textures
            .from_id(block.unlocalized_name())
            .or_else(|| meshing.textures.from_id("missing"))
        else {
            continue;
        };
        let image = texture
            .atlas_index_for_lod(BlockNeighbors::empty())
            .unwrap_or_else(|| texture.atlas_index_from_face(block_face, BlockNeighbors::empty(), block_info));
        let additional_info = meshing.lod_material.add_material_data(block.id(), &mesh_info);

        builders.entry(image.dimension_index).or_default().add_mesh_information(
            &mesh_info,
            column_face.center - origin,
            Rect::new(0.0, 0.0, 1.0, 1.0),
            image.texture_index,
            additional_info,
        );
    }

    builders
        .into_iter()
        .map(|(dimension, builder)| (dimension, builder.build_mesh()))
        .collect()
}

fn update_patch_meshes(
    mut commands: Commands,
    mut q_planets: Query<(Entity, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
    biosphere_biomes: Res<Registry<BiosphereBiomesRegistry>>,
    biomes: Res<Registry<Biome>>,
    blocks: Res<Registry<Block>>,
    block_meshes: Res<ReadOnlyBlockMeshRegistry>,
    block_textures: Res<ReadOnlyRegistry<BlockTextureIndex>>,
    materials: Res<ReadOnlyRegistry<MaterialDefinition>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut add_material: MessageWriter<AddMaterialMessage>,
) {
    let block_meshes = block_meshes.registry();
    let block_textures = block_textures.registry();
    let materials = materials.registry();
    let Some(lod_material) = materials.from_id("cosmos:lod") else {
        return;
    };
    let meshing = BlockMeshing {
        meshes: &block_meshes,
        textures: &block_textures,
        lod_material,
    };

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
        let sea = sea_level(structure, biosphere);
        let planet_blocks = planet_blocks(structure);

        let context = PatchContext {
            planet_blocks,
            has_sea: sea_block.is_some(),
            voxel_coverage: &surface.voxel_coverage,
        };

        let built: Vec<(NodeKey, Vec3, Vec<(u32, Mesh)>)> = todo
            .par_iter()
            .map(|(key, samples)| {
                let faces = build_patch_faces(*key, samples, &context);
                let biome_at = |sample: usize| {
                    let s = &samples[sample];
                    this_biomes.ideal_biome_for(
                        BiomeParameters {
                            ideal_temperature: s.temperature.clamp(0.0, 99.9),
                            ideal_humidity: s.humidity.clamp(0.0, 99.9),
                            ideal_elevation: s.elevation.clamp(0.0, 100.0),
                        },
                        &biomes,
                    )
                };
                let block_for = |block: FaceBlock| match block {
                    FaceBlock::Water => sea_block,
                    FaceBlock::Land { sample, depth } => Some(biome_at(sample).block_layers().block_for_depth(depth as u64)),
                    FaceBlock::Canopy { sample, species } => {
                        let biome = biome_at(sample);
                        // Biomes without this species show their ground instead.
                        TreeSpecies::from_gpu(species)
                            .and_then(|species| biome.tree_block(species, TreePart::Leaves))
                            .or_else(|| Some(biome.block_layers().block_for_depth(0)))
                    }
                };
                let origin = key.bounds(planet_blocks, sea).0;
                (*key, origin, build_patch_meshes(key.face, &faces, origin, block_for, &meshing))
            })
            .collect();

        for (key, origin, patch_meshes) in built {
            let Some(patch) = surface.patches.get_mut(&key) else {
                continue;
            };
            patch.needs_mesh = false;

            // The patch entity holds the position and visibility; its children are the meshes.
            // New patches start hidden until the next selection shows them.
            let entity = match patch.entity {
                Some(entity) => {
                    commands.entity(entity).despawn_related::<Children>();
                    entity
                }
                None => {
                    let entity = commands
                        .spawn((
                            Name::new(format!("Surface patch {key:?}")),
                            Transform::from_translation(origin),
                            Visibility::Hidden,
                            DespawnWithStructure,
                        ))
                        .id();
                    commands.entity(planet_entity).add_child(entity);
                    patch.entity = Some(entity);
                    entity
                }
            };

            for (dimension, mesh) in patch_meshes {
                let child = commands
                    .spawn((
                        Mesh3d(meshes.add(mesh)),
                        Transform::default(),
                        Visibility::Inherited,
                        NotShadowCaster,
                        DespawnWithStructure,
                    ))
                    .id();
                commands.entity(entity).add_child(child);
                add_material.write(AddMaterialMessage {
                    entity: child,
                    add_material_id: lod_material.id(),
                    texture_dimensions_index: dimension,
                    material_type: MaterialType::FarAway,
                });
            }
        }
    }
}

fn reset_patch_queue(mut commands: Commands) {
    commands.insert_resource(PatchQueue::default());
}

pub(super) fn register(app: &mut App) {
    app.add_plugins(AppComputeWorkerPlugin::<SurfacePatchWorker>::default())
        .init_resource::<PatchQueue>()
        .init_resource::<PatchMapSlots>()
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
                update_patch_meshes,
            )
                .chain()
                .before(BevyEasyComputeSet::ExtractPipelines)
                .run_if(resource_exists::<AppComputeWorker<SurfacePatchWorker>>)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(OnExit(GameState::Playing), reset_patch_queue);
}
