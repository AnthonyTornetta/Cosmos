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
    tasks::{AsyncComputeTaskPool, Task, futures_lite::future},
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
    rendering::{BlockMeshRegistry, LodMeshBuilder, MainCamera, MeshBuilder, ReadOnlyBlockMeshRegistry, lod_renderer::LodRenderProgress},
};

use super::lods::{has_unmeshed_nodes, voxel_lod_coverage};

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
    /// The mesh must be rebuilt because the voxel LOD's area changed under it. These are rebuilt
    /// right away instead of in the background.
    coverage_changed: bool,
    /// Counts changes to the patch's samples or voxel LOD area, so a mesh started before the
    /// latest change is never shown.
    version: u32,
    /// Elapsed seconds when this patch was last visible or needed.
    last_used: f32,
}

#[derive(Component, Default)]
/// A planet's distant-terrain patches (block columns).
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

/// Keeps each planet's [`PlanetSurface::voxel_coverage`] matching where voxel LOD meshes are on
/// screen, and marks the patches it changes under.
///
/// The LOD renderer keeps old meshes on screen while new ones are meshed and uploaded, so the area
/// only changes once it's done: until then, patches keep leaving out what's still drawn. Checked
/// every frame (the LOD renderer marks nodes meshed without triggering change detection), so
/// patches change the frame the voxels finish changing.
fn update_voxel_coverage(
    mut q_planets: Query<(Entity, &LodComponent, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
    lod_progress: LodRenderProgress,
) {
    for (planet, lod, structure, biosphere_marker, mut surface) in &mut q_planets {
        if lod_progress.is_busy(planet) {
            continue;
        }
        let Ok(lod) = lod.0.try_lock() else {
            // Being meshed; check again next time.
            continue;
        };
        if has_unmeshed_nodes(&lod) {
            // Changed, but not handed to the renderer yet.
            continue;
        }
        let coverage = voxel_lod_coverage(&lod, structure.chunk_dimensions().x, structure.block_dimensions().x);
        drop(lod);

        if coverage == surface.voxel_coverage {
            continue;
        }
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let sea = sea_level(structure, biosphere);

        // Rebuild the patches under boxes that were added or removed. Boxes in both are drawn by
        // the voxel LOD before and after, so patches there don't change.
        let changed: Vec<(Vec3, Vec3)> = surface
            .voxel_coverage
            .iter()
            .filter(|b| !coverage.contains(b))
            .chain(coverage.iter().filter(|b| !surface.voxel_coverage.contains(b)))
            .copied()
            .collect();
        for (key, patch) in surface.patches.iter_mut() {
            if patch.samples.is_none() {
                continue;
            }
            let (center, radius) = key.bounds(planet_blocks(structure), sea);
            if changed.iter().any(|(min, max)| center.clamp(*min, *max).distance(center) <= radius) {
                patch.needs_mesh = true;
                patch.coverage_changed = true;
                patch.version = patch.version.wrapping_add(1);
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
                coverage_changed: false,
                version: 0,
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
        patch.version = patch.version.wrapping_add(1);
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

/// How far (in cells) patches of cube face `face` are nudged along (-1, -1, -1); see
/// [`face_nudge`].
fn face_nudge_cells(face: u8) -> f32 {
    // Distinct odd numbers: times power-of-two cell sizes, no two faces' nudges are ever equal.
    0.002 * (2 * face as u32 + 1) as f32
}

/// The tiny offset patches of cube face `face` with cells `cell` blocks wide are drawn at.
///
/// Near a cube edge, both faces draw columns, and where their cubes line up they draw the same
/// face twice: with different textures and orientations, they flicker. Nudging each face's patches
/// by a different amount keeps one of them in front. The offset has every axis, so faces pointing
/// any way are separated.
fn face_nudge(face: u8, cell: f32) -> Vec3 {
    Vec3::splat(-face_nudge_cells(face) * cell)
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

    let nudge = face_nudge(face, patch.cell);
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
            column_face.center - origin + nudge,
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

/// The most patches meshed in one background batch, so finished meshes show up steadily.
const MAX_PATCHES_PER_MESH_BATCH: usize = 64;

/// The most finished background patches put in the world per frame: each brings new meshes to
/// upload. Patches remeshed because the voxel LOD's area changed don't count (see
/// [`remesh_patches_for_coverage`]).
const MAX_PATCHES_SHOWN_PER_FRAME: usize = 12;

/// Patches of one planet to mesh, with what meshing them needs from the planet.
struct PlanetJob {
    planet: Entity,
    biosphere: String,
    planet_blocks: f32,
    sea: f32,
    voxel_coverage: Vec<(Vec3, Vec3)>,
    /// Each patch with its samples and [`PatchState::version`].
    patches: Vec<(NodeKey, Arc<Vec<SurfaceNode>>, u32)>,
}

/// A patch's finished meshes, one per texture-array dimension.
struct BuiltPatch {
    planet: Entity,
    key: NodeKey,
    /// The patch's [`PatchState::version`] when it was meshed.
    version: u32,
    origin: Vec3,
    meshes: Vec<(u32, Mesh)>,
}

/// The registries meshing patches reads.
#[derive(Clone)]
struct MeshingRegistries {
    biospheres: ReadOnlyRegistry<Biosphere>,
    biosphere_biomes: ReadOnlyRegistry<BiosphereBiomesRegistry>,
    biomes: ReadOnlyRegistry<Biome>,
    blocks: ReadOnlyRegistry<Block>,
    block_meshes: ReadOnlyBlockMeshRegistry,
    block_textures: ReadOnlyRegistry<BlockTextureIndex>,
    materials: ReadOnlyRegistry<MaterialDefinition>,
}

impl MeshingRegistries {
    fn from_world(
        biospheres: &ReadOnlyRegistry<Biosphere>,
        biosphere_biomes: &ReadOnlyRegistry<BiosphereBiomesRegistry>,
        biomes: &ReadOnlyRegistry<Biome>,
        blocks: &ReadOnlyRegistry<Block>,
        block_meshes: &ReadOnlyBlockMeshRegistry,
        block_textures: &ReadOnlyRegistry<BlockTextureIndex>,
        materials: &ReadOnlyRegistry<MaterialDefinition>,
    ) -> Self {
        Self {
            biospheres: biospheres.clone(),
            biosphere_biomes: biosphere_biomes.clone(),
            biomes: biomes.clone(),
            blocks: blocks.clone(),
            block_meshes: block_meshes.clone(),
            block_textures: block_textures.clone(),
            materials: materials.clone(),
        }
    }

    /// Meshes every patch of `jobs`, in parallel.
    fn mesh(&self, jobs: Vec<PlanetJob>) -> Vec<BuiltPatch> {
        let (biospheres, biosphere_biomes, biomes, blocks) = (
            self.biospheres.registry(),
            self.biosphere_biomes.registry(),
            self.biomes.registry(),
            self.blocks.registry(),
        );
        let (block_meshes, block_textures, materials) = (
            self.block_meshes.registry(),
            self.block_textures.registry(),
            self.materials.registry(),
        );
        let Some(lod_material) = materials.from_id("cosmos:lod") else {
            return vec![];
        };
        let meshing = BlockMeshing {
            meshes: &block_meshes,
            textures: &block_textures,
            lod_material,
        };

        let mut built = vec![];
        for job in jobs {
            let (Some(biosphere), Some(this_biomes)) = (biospheres.from_id(&job.biosphere), biosphere_biomes.from_id(&job.biosphere))
            else {
                continue;
            };
            let sea_block = biosphere.sea_level_block().and_then(|b| blocks.from_id(b));
            let context = PatchContext {
                planet_blocks: job.planet_blocks,
                has_sea: sea_block.is_some(),
                voxel_coverage: &job.voxel_coverage,
            };

            built.extend(
                job.patches
                    .par_iter()
                    .map(|(key, samples, version)| {
                        let faces = build_patch_faces(*key, samples, &context);
                        let biome_at = |sample: usize| {
                            let s = &samples[sample];
                            this_biomes.ideal_biome_for(
                                BiomeParameters {
                                    ideal_temperature: s.temperature.clamp(0.0, 99.9),
                                    ideal_humidity: s.humidity.clamp(0.0, 99.9),
                                    ideal_elevation: s.elevation.clamp(0.0, 100.0),
                                },
                                s.rare_patch as u8,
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
                        let origin = key.bounds(job.planet_blocks, job.sea).0;
                        BuiltPatch {
                            planet: job.planet,
                            key: *key,
                            version: *version,
                            origin,
                            meshes: build_patch_meshes(key.face, &faces, origin, block_for, &meshing),
                        }
                    })
                    .collect::<Vec<_>>(),
            );
        }
        built
    }
}

/// Takes the patches `wanted` picks out of each planet (up to `max` in all) to be meshed, and
/// clears their [`PatchState::needs_mesh`]: if one is needed again before its mesh is shown, the
/// changed [`PatchState::version`] throws that mesh away.
fn take_patch_jobs(
    q_planets: &mut Query<(Entity, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: &Registry<Biosphere>,
    wanted: impl Fn(&PatchState) -> bool,
    max: usize,
) -> Vec<PlanetJob> {
    let mut jobs = vec![];
    let mut room = max;
    for (planet, structure, biosphere_marker, mut surface) in q_planets.iter_mut() {
        if room == 0 {
            break;
        }
        let Some(biosphere) = biospheres.from_id(biosphere_marker.biosphere_name()) else {
            continue;
        };
        let mut patches = vec![];
        for (key, patch) in surface.patches.iter_mut() {
            if patches.len() == room {
                break;
            }
            if !patch.needs_mesh || !wanted(patch) {
                continue;
            }
            let Some(samples) = patch.samples.clone() else {
                continue;
            };
            patch.needs_mesh = false;
            patch.coverage_changed = false;
            patches.push((*key, samples, patch.version));
        }
        if patches.is_empty() {
            continue;
        }
        room -= patches.len();
        jobs.push(PlanetJob {
            planet,
            biosphere: biosphere_marker.biosphere_name().to_owned(),
            planet_blocks: planet_blocks(structure),
            sea: sea_level(structure, biosphere),
            voxel_coverage: surface.voxel_coverage.clone(),
            patches,
        });
    }
    jobs
}

/// Replaces a patch's meshes with `built`'s, unless the patch has changed (or gone) since.
///
/// `surface` is the surface of `built`'s planet.
fn show_patch(
    built: BuiltPatch,
    surface: &mut PlanetSurface,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    add_material: &mut MessageWriter<AddMaterialMessage>,
    lod_material: &MaterialDefinition,
) {
    let BuiltPatch {
        planet,
        key,
        version,
        origin,
        meshes: patch_meshes,
    } = built;
    let Some(patch) = surface.patches.get_mut(&key) else {
        return;
    };
    if patch.version != version {
        // Meshed from old samples or an old voxel LOD area; a newer mesh is coming.
        return;
    }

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
            commands.entity(planet).add_child(entity);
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

#[derive(Resource, Default)]
/// Patches being meshed off the main thread, one batch at a time, and finished ones waiting to be
/// put in the world.
struct PatchMeshing {
    task: Option<Task<Vec<BuiltPatch>>>,
    finished: VecDeque<BuiltPatch>,
}

/// Remeshes the patches the voxel LOD's area changed under, right away.
///
/// The voxel LOD starts or stops drawing that area this frame, so patches have to leave it out or
/// fill it in this frame too, or they'd be drawn over the voxels (or leave a hole) until then.
fn remesh_patches_for_coverage(
    mut commands: Commands,
    mut q_planets: Query<(Entity, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    biospheres: Res<Registry<Biosphere>>,
    registries: (
        Res<ReadOnlyRegistry<Biosphere>>,
        Res<ReadOnlyRegistry<BiosphereBiomesRegistry>>,
        Res<ReadOnlyRegistry<Biome>>,
        Res<ReadOnlyRegistry<Block>>,
        Res<ReadOnlyBlockMeshRegistry>,
        Res<ReadOnlyRegistry<BlockTextureIndex>>,
        Res<ReadOnlyRegistry<MaterialDefinition>>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut add_material: MessageWriter<AddMaterialMessage>,
) {
    let jobs = take_patch_jobs(&mut q_planets, &biospheres, |patch| patch.coverage_changed, usize::MAX);
    if jobs.is_empty() {
        return;
    }
    let (r0, r1, r2, r3, r4, r5, r6) = &registries;
    let registries = MeshingRegistries::from_world(r0, r1, r2, r3, r4, r5, r6);
    let built = registries.mesh(jobs);

    let materials = registries.materials.registry();
    let Some(lod_material) = materials.from_id("cosmos:lod") else {
        return;
    };
    for patch in built {
        let Ok((_, _, _, mut surface)) = q_planets.get_mut(patch.planet) else {
            continue;
        };
        show_patch(patch, &mut surface, &mut commands, &mut meshes, &mut add_material, lod_material);
    }
}

/// Starts meshing patches with new samples, in the background.
fn start_patch_meshing(
    mut q_planets: Query<(Entity, &Structure, &BiosphereMarker, &mut PlanetSurface)>,
    mut meshing: ResMut<PatchMeshing>,
    biospheres: Res<Registry<Biosphere>>,
    registries: (
        Res<ReadOnlyRegistry<Biosphere>>,
        Res<ReadOnlyRegistry<BiosphereBiomesRegistry>>,
        Res<ReadOnlyRegistry<Biome>>,
        Res<ReadOnlyRegistry<Block>>,
        Res<ReadOnlyBlockMeshRegistry>,
        Res<ReadOnlyRegistry<BlockTextureIndex>>,
        Res<ReadOnlyRegistry<MaterialDefinition>>,
    ),
) {
    if meshing.task.is_some() || !meshing.finished.is_empty() {
        return;
    }
    let jobs = take_patch_jobs(&mut q_planets, &biospheres, |_| true, MAX_PATCHES_PER_MESH_BATCH);
    if jobs.is_empty() {
        return;
    }
    let (r0, r1, r2, r3, r4, r5, r6) = &registries;
    let registries = MeshingRegistries::from_world(r0, r1, r2, r3, r4, r5, r6);
    meshing.task = Some(AsyncComputeTaskPool::get().spawn(async move { registries.mesh(jobs) }));
}

/// Puts finished background patch meshes in the world, a few each frame.
fn finish_patch_meshing(
    mut commands: Commands,
    mut meshing: ResMut<PatchMeshing>,
    mut q_planets: Query<&mut PlanetSurface>,
    materials: Res<ReadOnlyRegistry<MaterialDefinition>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut add_material: MessageWriter<AddMaterialMessage>,
) {
    if let Some(task) = meshing.task.as_mut()
        && let Some(built) = future::block_on(future::poll_once(task))
    {
        meshing.task = None;
        meshing.finished.extend(built);
    }
    if meshing.finished.is_empty() {
        return;
    }

    let materials = materials.registry();
    let Some(lod_material) = materials.from_id("cosmos:lod") else {
        return;
    };
    let shown = meshing.finished.len().min(MAX_PATCHES_SHOWN_PER_FRAME);
    for patch in meshing.finished.drain(..shown) {
        // The planet may have gone while the patch was being meshed.
        let Ok(mut surface) = q_planets.get_mut(patch.planet) else {
            continue;
        };
        show_patch(patch, &mut surface, &mut commands, &mut meshes, &mut add_material, lod_material);
    }
}

fn reset_patch_queue(mut commands: Commands) {
    commands.insert_resource(PatchQueue::default());
    commands.insert_resource(PatchMeshing::default());
}

pub(super) fn register(app: &mut App) {
    app.add_plugins(AppComputeWorkerPlugin::<SurfacePatchWorker>::default())
        .init_resource::<PatchQueue>()
        .init_resource::<PatchMapSlots>()
        .init_resource::<PatchMeshing>()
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
                remesh_patches_for_coverage,
                start_patch_meshing,
                finish_patch_meshing,
            )
                .chain()
                .before(BevyEasyComputeSet::ExtractPipelines)
                .run_if(resource_exists::<AppComputeWorker<SurfacePatchWorker>>)
                .run_if(in_state(GameState::Playing)),
        )
        .add_systems(OnExit(GameState::Playing), reset_patch_queue);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_are_never_nudged_the_same_amount() {
        // Neighboring patches can have different cell sizes (powers of two blocks).
        let cells = [16.0, 32.0, 64.0, 128.0, 256.0, 512.0, 1024.0];
        for a in 0..6 {
            for b in 0..6 {
                if a == b {
                    continue;
                }
                for &cell_a in &cells {
                    for &cell_b in &cells {
                        let gap = (face_nudge(a, cell_a) - face_nudge(b, cell_b)).abs();
                        // Every axis separates them, by at least a small part of the smaller cell.
                        assert!(
                            gap.min_element() >= 0.001 * cell_a.min(cell_b),
                            "faces {a} and {b} with cells {cell_a} and {cell_b}: {gap}"
                        );
                    }
                }
            }
        }
    }
}
