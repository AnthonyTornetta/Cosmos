//! Responsible for rendering planet LODs.

use crate::{
    asset::{
        asset_loading::BlockTextureIndex,
        materials::{AddMaterialMessage, BlockMaterialMapping, MaterialDefinition, MaterialType, MaterialsSystemSet},
    },
    block::lighting::BlockLighting,
};
use bevy::{
    ecs::system::SystemParam,
    platform::collections::HashSet,
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use cosmos_core::{
    block::{
        Block,
        block_direction::{ALL_BLOCK_DIRECTIONS, BlockDirection},
    },
    ecs::{NeedsDespawned, add_statebound_resource},
    prelude::{BlockCoordinate, UnboundBlockCoordinate},
    registry::{
        ReadOnlyRegistry, Registry,
        many_to_one::{ManyToOneRegistry, ReadOnlyManyToOneRegistry},
    },
    state::GameState,
    structure::{
        ChunkState, Structure,
        chunk::{CHUNK_DIMENSIONS, CHUNK_DIMENSIONS_UB},
        coordinates::{ChunkCoordinate, CoordinateType, UnboundCoordinateType},
        lod::{Lod, LodComponent},
        shared::DespawnWithStructure,
    },
};
use futures_lite::future;
use rayon::prelude::{IndexedParallelIterator, IntoParallelRefIterator, ParallelIterator};
use std::{
    collections::VecDeque,
    mem::swap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use super::{
    BlockMeshRegistry, LodMeshBuilder, ReadOnlyBlockMeshRegistry,
    structure_renderer::{
        BlockRenderingModes,
        chunk_rendering::{ChunkMesh, chunk_renderer::ChunkRenderer, lod_rendering::LodChunkRenderingChecker},
    },
};

#[derive(Component, Debug, Reflect, Default, Deref, DerefMut)]
struct LodMeshes(Vec<Entity>);

fn recursively_process_lod(
    lod_root: &Lod,
    lod_root_scale: CoordinateType,
    scale: CoordinateType,
    current_lod: &Lod,
    negative_most_coord: BlockCoordinate,
    offset: UnboundBlockCoordinate,
    to_process: &Mutex<Option<Vec<(ChunkMesh, Vec3, CoordinateType, UnboundBlockCoordinate)>>>,
    blocks: &Registry<Block>,
    materials: &ManyToOneRegistry<Block, BlockMaterialMapping>,
    meshes_registry: &BlockMeshRegistry,
    block_textures: &Registry<BlockTextureIndex>,
    materials_registry: &Registry<MaterialDefinition>,
    lighting: &Registry<BlockLighting>,
    rendering_modes: &BlockRenderingModes,
) {
    match current_lod {
        Lod::None => {}
        Lod::Children(children) => {
            children.par_iter().enumerate().for_each(|(i, child_lod)| {
                // Keep offsets in blocks: dividing a scale of 2 first would collapse all eight
                // scale-1 children onto the same center and break unchanged-mesh reuse.
                let s4 = scale as UnboundCoordinateType * CHUNK_DIMENSIONS_UB / 4;
                let s2 = scale / 2;

                let nmc = negative_most_coord;

                let nmc_delta = s2 * CHUNK_DIMENSIONS;

                let (offset, negative_most_coord) = match i {
                    0 => (offset + UnboundBlockCoordinate::new(-s4, -s4, -s4), nmc),
                    1 => (
                        offset + UnboundBlockCoordinate::new(-s4, -s4, s4),
                        nmc + BlockCoordinate::new(0, 0, nmc_delta),
                    ),
                    2 => (
                        offset + UnboundBlockCoordinate::new(s4, -s4, s4),
                        nmc + BlockCoordinate::new(nmc_delta, 0, nmc_delta),
                    ),
                    3 => (
                        offset + UnboundBlockCoordinate::new(s4, -s4, -s4),
                        nmc + BlockCoordinate::new(nmc_delta, 0, 0),
                    ),
                    4 => (
                        offset + UnboundBlockCoordinate::new(-s4, s4, -s4),
                        nmc + BlockCoordinate::new(0, nmc_delta, 0),
                    ),
                    5 => (
                        offset + UnboundBlockCoordinate::new(-s4, s4, s4),
                        nmc + BlockCoordinate::new(0, nmc_delta, nmc_delta),
                    ),
                    6 => (
                        offset + UnboundBlockCoordinate::new(s4, s4, s4),
                        nmc + BlockCoordinate::new(nmc_delta, nmc_delta, nmc_delta),
                    ),
                    7 => (
                        offset + UnboundBlockCoordinate::new(s4, s4, -s4),
                        nmc + BlockCoordinate::new(nmc_delta, nmc_delta, 0),
                    ),
                    _ => unreachable!(),
                };

                recursively_process_lod(
                    lod_root,
                    lod_root_scale,
                    s2,
                    child_lod,
                    negative_most_coord,
                    offset,
                    to_process,
                    blocks,
                    materials,
                    meshes_registry,
                    block_textures,
                    materials_registry,
                    lighting,
                    rendering_modes,
                );
            });
        }
        Lod::Single(lod_chunk, dirty) => {
            if !*dirty {
                return;
            }

            let mut renderer = ChunkRenderer::<LodMeshBuilder>::new();

            let lod_rendering_backend = LodChunkRenderingChecker {
                lod_root_scale,
                negative_most_coord,
                scale,
                lod_root,
            };

            renderer.render(
                materials,
                materials_registry,
                lighting,
                lod_chunk.as_ref(),
                blocks,
                meshes_registry,
                rendering_modes,
                block_textures,
                &lod_rendering_backend,
                scale as f32,
                Vec3::ZERO,
                true,
            );

            let mut mutex = to_process.lock().expect("Error locking to_process vec!");

            mutex.as_mut().unwrap().push((
                renderer.create_mesh(),
                Vec3::new(offset.x as f32, offset.y as f32, offset.z as f32),
                scale as CoordinateType,
                offset,
            ));
        }
    };
}

/// If an LOD chunk is dirty, and is rerendered, its neighbors may have faces being culled that shouldn't be
/// culled. Thus, we need to mark adjacent LODs as dirty to ensure everything is rendered properly.
fn mark_adjacent_chunks_dirty(root_lod: &mut Lod, lod_root_scale: CoordinateType) {
    // match root_lod {
    //     Lod::None => {}
    //     Lod::Single(_, dirty) => *dirty = true,
    //     Lod::Children(c) => c.iter_mut().for_each(|c| mark_adjacent_chunks_dirty(c, lod_root_scale)),
    // }
    let mut to_make_dirty = vec![];
    find_adjacent_neighbors_that_need_dirty_flag(root_lod, &mut to_make_dirty, BlockCoordinate::ZERO, lod_root_scale);

    for coords in to_make_dirty {
        root_lod.mark_dirty(coords, lod_root_scale);
    }
}

/// If an LOD chunk is dirty, and is rerendered, its neighbors may have faces being culled that shouldn't be
/// culled. Thus, we need to mark adjacent LODs as dirty to ensure everything is rendered properly.
fn find_adjacent_neighbors_that_need_dirty_flag(
    lod: &Lod,
    coords_to_make_dirty: &mut Vec<BlockCoordinate>,
    negative_most_coord: BlockCoordinate,
    scale: CoordinateType,
) {
    let s2 = scale / 2;

    match lod {
        Lod::None => {}
        Lod::Children(children) => {
            children.iter().enumerate().for_each(|(i, c)| {
                let nmc_delta = s2 * CHUNK_DIMENSIONS;

                debug_assert_ne!(nmc_delta, 0);

                let negative_most_coord = match i {
                    0 => negative_most_coord,
                    1 => negative_most_coord + BlockCoordinate::new(0, 0, nmc_delta),
                    2 => negative_most_coord + BlockCoordinate::new(nmc_delta, 0, nmc_delta),
                    3 => negative_most_coord + BlockCoordinate::new(nmc_delta, 0, 0),
                    4 => negative_most_coord + BlockCoordinate::new(0, nmc_delta, 0),
                    5 => negative_most_coord + BlockCoordinate::new(0, nmc_delta, nmc_delta),
                    6 => negative_most_coord + BlockCoordinate::new(nmc_delta, nmc_delta, nmc_delta),
                    7 => negative_most_coord + BlockCoordinate::new(nmc_delta, nmc_delta, 0),
                    _ => unreachable!(),
                };

                find_adjacent_neighbors_that_need_dirty_flag(c, coords_to_make_dirty, negative_most_coord, s2);
            });
        }
        Lod::Single(_, dirty) => {
            if !*dirty {
                return;
            }

            const N_CHECKS: CoordinateType = 2;

            let sn = scale / N_CHECKS;

            for direction in ALL_BLOCK_DIRECTIONS {
                let Ok(negative_most_coord) = BlockCoordinate::try_from(negative_most_coord + direction.to_coordinates()) else {
                    continue;
                };

                match direction {
                    BlockDirection::NegX => {
                        for dz in 0..N_CHECKS {
                            for dy in 0..N_CHECKS {
                                if let Ok(coord) = BlockCoordinate::try_from(
                                    negative_most_coord
                                        + UnboundBlockCoordinate::new(
                                            -1,
                                            (dy * sn) as UnboundCoordinateType,
                                            (dz * sn) as UnboundCoordinateType,
                                        ),
                                ) {
                                    coords_to_make_dirty.push(coord);
                                }
                            }
                        }
                    }
                    BlockDirection::PosX => {
                        for dz in 0..N_CHECKS {
                            for dy in 0..N_CHECKS {
                                coords_to_make_dirty
                                    .push(negative_most_coord + BlockCoordinate::new(CHUNK_DIMENSIONS * scale, dy * sn, dz * sn));
                            }
                        }
                    }
                    BlockDirection::NegY => {
                        for dz in 0..N_CHECKS {
                            for dx in 0..N_CHECKS {
                                if let Ok(coord) = BlockCoordinate::try_from(
                                    negative_most_coord
                                        + UnboundBlockCoordinate::new(
                                            (dx * sn) as UnboundCoordinateType,
                                            -1,
                                            (dz * sn) as UnboundCoordinateType,
                                        ),
                                ) {
                                    coords_to_make_dirty.push(coord);
                                }
                            }
                        }
                    }
                    BlockDirection::PosY => {
                        for dz in 0..N_CHECKS {
                            for dx in 0..N_CHECKS {
                                coords_to_make_dirty
                                    .push(negative_most_coord + BlockCoordinate::new(dx * sn, CHUNK_DIMENSIONS * scale, dz * sn));
                            }
                        }
                    }
                    BlockDirection::NegZ => {
                        for dy in 0..N_CHECKS {
                            for dx in 0..N_CHECKS {
                                if let Ok(coord) = BlockCoordinate::try_from(
                                    negative_most_coord
                                        + UnboundBlockCoordinate::new(
                                            (dx * sn) as UnboundCoordinateType,
                                            (dy * sn) as UnboundCoordinateType,
                                            -1,
                                        ),
                                ) {
                                    coords_to_make_dirty.push(coord);
                                }
                            }
                        }
                    }
                    BlockDirection::PosZ => {
                        for dy in 0..N_CHECKS {
                            for dx in 0..N_CHECKS {
                                coords_to_make_dirty
                                    .push(negative_most_coord + BlockCoordinate::new(dx * sn, dy * sn, CHUNK_DIMENSIONS * scale));
                            }
                        }
                    }
                }
            }
        }
    };
}

fn find_non_dirty(lod: &Lod, offset: UnboundBlockCoordinate, to_process: &mut Vec<UnboundBlockCoordinate>, scale: CoordinateType) {
    match lod {
        Lod::None => {
            to_process.push(offset);
        }
        Lod::Children(children) => {
            children.iter().enumerate().for_each(|(i, c)| {
                let s4 = scale as UnboundCoordinateType / 4;

                let offset = match i {
                    0 => offset + UnboundBlockCoordinate::new(-s4, -s4, -s4),
                    1 => offset + UnboundBlockCoordinate::new(-s4, -s4, s4),
                    2 => offset + UnboundBlockCoordinate::new(s4, -s4, s4),
                    3 => offset + UnboundBlockCoordinate::new(s4, -s4, -s4),
                    4 => offset + UnboundBlockCoordinate::new(-s4, s4, -s4),
                    5 => offset + UnboundBlockCoordinate::new(-s4, s4, s4),
                    6 => offset + UnboundBlockCoordinate::new(s4, s4, s4),
                    7 => offset + UnboundBlockCoordinate::new(s4, s4, -s4),
                    _ => unreachable!(),
                };

                find_non_dirty(c, offset, to_process, scale / 2);
            });
        }
        Lod::Single(_, dirty) => {
            if !*dirty {
                to_process.push(offset);
            }
        }
    };
}

#[derive(Debug)]
struct RenderingLodData {
    keep_locations: HashSet<UnboundBlockCoordinate>,
    new_meshes: Vec<(ChunkMesh, Vec3, CoordinateType, UnboundBlockCoordinate)>,
}

#[derive(Debug)]
struct RenderingLod(Task<RenderingLodData>);

#[derive(Component, Debug)]
struct RenderedLod {
    scale: CoordinateType,
}

#[derive(Debug, Clone, DerefMut, Deref)]
struct LodRendersToDespawn(Arc<Mutex<(Entity, usize)>>);

#[derive(Debug)]
struct QueuedLodMesh {
    mesh: Mesh,
    entity: Entity,
    structure_entity: Entity,
    to_kill: Vec<LodRendersToDespawn>,
}

#[derive(Debug, Resource, Default, Deref, DerefMut)]
struct MeshesToCompute(VecDeque<QueuedLodMesh>);

/// Prevent another render batch from replacing entities whose meshes are still being installed.
#[derive(Component)]
struct LodMeshUploads(usize);

const MESHES_PER_FRAME: usize = 15;
const LOD_VERTICES_PER_FRAME: usize = 65_536;
const LOD_UPLOAD_TIME_PER_FRAME: Duration = Duration::from_millis(2);

fn kill_all(to_kill: Vec<LodRendersToDespawn>, commands: &mut Commands) {
    for x in to_kill {
        let mut unlocked = x.lock().expect("Failed lock");
        unlocked.1 -= 1;

        if unlocked.1 == 0
            && let Ok(mut ecmds) = commands.get_entity(unlocked.0)
        {
            ecmds.insert(NeedsDespawned);
        }
    }
}

fn compute_meshes_and_kill_dead_entities(
    mut meshes: ResMut<Assets<Mesh>>,
    mut commands: Commands,
    mut meshes_to_compute: ResMut<MeshesToCompute>,
    mut pending_uploads: Query<&mut LodMeshUploads>,
) {
    let started = Instant::now();
    let mut vertices = 0;

    for i in 0..MESHES_PER_FRAME {
        let Some(next_mesh) = meshes_to_compute.front() else {
            break;
        };
        let next_vertices = next_mesh.mesh.count_vertices();
        // Always allow one mesh, even if it exceeds the budget, so large meshes cannot starve.
        if i > 0 && (vertices + next_vertices > LOD_VERTICES_PER_FRAME || started.elapsed() >= LOD_UPLOAD_TIME_PER_FRAME) {
            break;
        }
        let QueuedLodMesh {
            mesh,
            entity,
            structure_entity,
            to_kill,
        } = meshes_to_compute.pop_front().unwrap();
        vertices += next_vertices;

        if let Ok(mut uploads) = pending_uploads.get_mut(structure_entity) {
            if let Ok(mut ecmds) = commands.get_entity(entity) {
                ecmds.insert(Mesh3d(meshes.add(mesh)));
            }
            uploads.0 -= 1;
            if uploads.0 == 0 {
                commands.entity(structure_entity).remove::<LodMeshUploads>();
            }
        }

        kill_all(to_kill, &mut commands);
    }
}

fn lod_regions_overlap(a: UnboundBlockCoordinate, a_scale: CoordinateType, b: UnboundBlockCoordinate, b_scale: CoordinateType) -> bool {
    let diff = (a - b).abs();
    let half_extent_sum = CHUNK_DIMENSIONS / 2 * (a_scale + b_scale);
    diff.x < half_extent_sum && diff.y < half_extent_sum && diff.z < half_extent_sum
}

#[derive(Component)]
struct MeshBlockCoordinate(UnboundBlockCoordinate);

fn poll_rendering_lods(
    mut commands: Commands,
    structure_lod_meshes_query: Query<&LodMeshes>,
    transform_query: Query<&MeshBlockCoordinate>,
    rendered_lod_query: Query<&RenderedLod>,
    mut rendering_lods: ResMut<RenderingLods>,
    mut meshes_to_compute: ResMut<MeshesToCompute>,
    mut event_writer: MessageWriter<AddMaterialMessage>,
) {
    let mut todo = Vec::with_capacity(rendering_lods.0.capacity());

    swap(&mut rendering_lods.0, &mut todo);

    for (structure_entity, mut rendering_lod) in todo {
        let Some(RenderingLodData {
            keep_locations: to_keep_locations,
            new_meshes: ent_meshes,
        }) = future::block_on(future::poll_once(&mut rendering_lod.0))
        else {
            rendering_lods.0.push((structure_entity, rendering_lod));
            continue;
        };

        if commands.get_entity(structure_entity).is_err() {
            continue;
        }

        let mut structure_meshes_component = LodMeshes::default();
        let mut entities_to_add = Vec::new();

        let old_mesh_entities = structure_lod_meshes_query
            .get(structure_entity)
            .map(|x| x.0.clone())
            .unwrap_or_default();

        // grab entities to kill
        //   insert them into list of Arc<Mutex<(Entity, usize)>> where usize represents a counter
        //   loop through every created lod and assign them the dirty entity where they go (or none)

        // once the new entity's mesh is ready, decrease the counter
        // if the counter is 0, despawn the dirty entity.
        //

        for (lod_mesh, offset, scale, bc) in ent_meshes {
            for mesh_material in lod_mesh.mesh_materials {
                // let s = (CHUNK_DIMENSIONS / 2) as f32 * lod_mesh.scale;

                let ent = commands
                    .spawn((
                        Transform::from_translation(offset),
                        Visibility::default(),
                        MeshBlockCoordinate(bc),
                        // Aabb::from_min_max(Vec3::new(-s, -s, -s), Vec3::new(s, s, s)),
                        RenderedLod { scale },
                        DespawnWithStructure,
                    ))
                    .id();

                event_writer.write(AddMaterialMessage {
                    entity: ent,
                    add_material_id: mesh_material.material_id,
                    texture_dimensions_index: mesh_material.texture_dimensions_index,
                    material_type: if scale >= 2 { MaterialType::FarAway } else { MaterialType::Normal },
                });

                entities_to_add.push((ent, scale, mesh_material.mesh, bc));

                structure_meshes_component.0.push(ent);
            }
        }

        let mut to_despawn = Vec::with_capacity(old_mesh_entities.len());

        // Any dirty entities are useless now, so kill them
        for mesh_entity in old_mesh_entities {
            let Ok(block_coord) = transform_query.get(mesh_entity) else {
                continue;
            };

            let is_clean = to_keep_locations.contains(&block_coord.0);
            if is_clean {
                structure_meshes_component.push(mesh_entity);
            } else {
                let Ok(rendered_lod) = rendered_lod_query.get(mesh_entity) else {
                    warn!("Invalid mesh entity {mesh_entity:?}!");
                    commands.entity(mesh_entity).insert(NeedsDespawned);
                    continue;
                };

                to_despawn.push((
                    block_coord.0,
                    rendered_lod.scale,
                    LodRendersToDespawn(Arc::new(Mutex::new((mesh_entity, 0)))),
                ));
            }
        }

        let Ok(mut entity_commands) = commands.get_entity(structure_entity) else {
            info!("Failed to get ecmds for planet ;(");
            continue;
        };

        let upload_count = entities_to_add.len();
        for (entity, scale, mesh, coord) in entities_to_add {
            let mut to_kill = vec![];

            for (other_coord, other_scale, counter) in to_despawn.iter() {
                if lod_regions_overlap(coord, scale, *other_coord, *other_scale) {
                    let counter = counter.clone();

                    counter.0.lock().expect("lock failed").1 += 1;

                    to_kill.push(counter);
                }
            }

            meshes_to_compute.push_back(QueuedLodMesh {
                mesh,
                entity,
                structure_entity,
                to_kill,
            });
            entity_commands.add_child(entity);
        }

        entity_commands.insert(structure_meshes_component);
        if upload_count != 0 {
            entity_commands.insert(LodMeshUploads(upload_count));
        }

        for (_, _, counter) in to_despawn {
            let locked = counter.lock().expect("failed to lock");
            if locked.1 == 0
                && let Ok(mut ecmds) = commands.get_entity(locked.0)
            {
                ecmds.insert(NeedsDespawned);
            }
        }
    }
}

fn hide_lod(mut query: Query<(&Transform, &ChildOf, &mut Visibility, &RenderedLod)>, structure_query: Query<&Structure>) {
    for (transform, parent, mut vis, rendered_lod) in query.iter_mut() {
        if rendered_lod.scale != 1 {
            continue;
        }

        let structure = structure_query.get(parent.parent()).expect("This should always be a structure");

        let translation = transform.translation;
        if let Ok(bc) = structure.relative_coords_to_local_coords_checked(translation.x, translation.y, translation.z) {
            let chunk_coord = ChunkCoordinate::for_block_coordinate(bc);

            // TODO: check if chunk has a mesh
            if structure.get_chunk_state(chunk_coord) == ChunkState::Loaded {
                *vis = Visibility::Hidden;
            } else {
                *vis = Visibility::Inherited;
            }
        }
    }
}

#[derive(Debug, Resource, Default)]
struct NeedLods(HashSet<Entity>);

fn monitor_lods_needs_rendered_system(lods_needed: Query<Entity, Changed<LodComponent>>, mut should_render_lods: ResMut<NeedLods>) {
    for needs_lod in lods_needed.iter() {
        should_render_lods.0.insert(needs_lod);
    }
}

/// Performance hot spot
fn trigger_lod_render(
    blocks: Res<ReadOnlyRegistry<Block>>,
    materials: Res<ReadOnlyManyToOneRegistry<Block, BlockMaterialMapping>>,
    materials_registry: Res<ReadOnlyRegistry<MaterialDefinition>>,
    meshes_registry: Res<ReadOnlyBlockMeshRegistry>,
    block_textures: Res<ReadOnlyRegistry<BlockTextureIndex>>,
    lighting: Res<ReadOnlyRegistry<BlockLighting>>,
    block_rendering_mode: Res<BlockRenderingModes>,
    lods_query: Query<(&LodComponent, &Structure, Option<&LodMeshUploads>)>,
    mut rendering_lods: ResMut<RenderingLods>,
    mut lods_needed: ResMut<NeedLods>,
) {
    let thread_pool = AsyncComputeTaskPool::get();

    let mut needed = HashSet::new();

    swap(&mut lods_needed.0, &mut needed);

    for entity in needed {
        let Ok((lod, structure, uploads)) = lods_query.get(entity) else {
            continue;
        };

        // Don't double-render same lod because that causes many issues. Instead put it back into the queue for when the current one finishes.
        if uploads.is_some() || rendering_lods.iter().any(|r_lod| r_lod.0 == entity) {
            lods_needed.0.insert(entity);
            continue;
        }

        debug!("NEW LOD RENDER TRIGGERED FOR {entity:?}");

        let blocks = blocks.clone();
        let block_textures = block_textures.clone();
        let materials = materials.clone();
        let meshes_registry = meshes_registry.clone();
        let materials_registry = materials_registry.clone();
        let lighting = lighting.clone();
        // TODO: This one is expensive - make it less expensive.
        let block_rendering_modes = block_rendering_mode.clone();

        let chunk_dimensions = structure.chunk_dimensions().x;
        let block_dimensions = structure.block_dimensions().x;

        let lod = lod.clone();

        let task = thread_pool.spawn(async move {
            let mut lod = lod.0.lock().unwrap();
            let mut non_dirty = vec![];

            // Might still need to do this:
            mark_adjacent_chunks_dirty(&mut lod, chunk_dimensions);

            find_non_dirty(&lod, UnboundBlockCoordinate::ZERO, &mut non_dirty, block_dimensions);

            // by making the Vec an Option<Vec> I can take ownership of it later, which I cannot do with
            // just a plain Mutex<Vec>.
            // https://stackoverflow.com/questions/30573188/cannot-move-data-out-of-a-mutex
            let to_process: Mutex<Option<Vec<(ChunkMesh, Vec3, CoordinateType, UnboundBlockCoordinate)>>> = Mutex::new(Some(Vec::new()));

            let blocks = blocks.registry();
            let block_textures = block_textures.registry();
            let materials = materials.registry();
            let meshes_registry: std::sync::RwLockReadGuard<'_, ManyToOneRegistry<Block, crate::rendering::BlockMeshInformation>> =
                meshes_registry.registry();
            let materials_registry = materials_registry.registry();
            let lighting = lighting.registry();

            recursively_process_lod(
                &lod,
                chunk_dimensions,
                chunk_dimensions,
                &lod,
                BlockCoordinate::ZERO,
                UnboundBlockCoordinate::ZERO,
                &to_process,
                &blocks,
                &materials,
                &meshes_registry,
                &block_textures,
                &materials_registry,
                &lighting,
                &block_rendering_modes,
            );

            mark_non_dirty(&mut lod);

            let to_process_chunks = to_process.lock().unwrap().take().unwrap();

            RenderingLodData {
                new_meshes: to_process_chunks,
                keep_locations: non_dirty.into_iter().collect(),
            }
        });

        rendering_lods.push((entity, RenderingLod(task)));
    }
}

fn mark_non_dirty(lod: &mut Lod) {
    match lod {
        Lod::None => {}
        Lod::Single(_, dirty) => *dirty = false,
        Lod::Children(children) => children.iter_mut().for_each(mark_non_dirty),
    }
}

#[derive(Resource, Debug, Default, Deref, DerefMut)]
struct RenderingLods(Vec<(Entity, RenderingLod)>);

#[derive(SystemParam)]
/// Whether a structure's drawn LOD meshes are still catching up with its [`LodComponent`].
pub(crate) struct LodRenderProgress<'w, 's> {
    uploading: Query<'w, 's, (), With<LodMeshUploads>>,
    rendering: Option<Res<'w, RenderingLods>>,
    needed: Option<Res<'w, NeedLods>>,
}

impl LodRenderProgress<'_, '_> {
    /// True while `structure`'s LOD is waiting to be meshed, being meshed, or having its meshes
    /// uploaded. Old meshes stay on screen until then, so what's drawn doesn't match the LOD yet.
    ///
    /// Changes to the LOD that haven't been noticed yet don't count: check the LOD for dirty
    /// nodes too.
    pub(crate) fn is_busy(&self, structure: Entity) -> bool {
        self.uploading.contains(structure)
            || self.rendering.as_ref().is_some_and(|r| r.iter().any(|(e, _)| *e == structure))
            || self.needed.as_ref().is_some_and(|n| n.0.contains(&structure))
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            monitor_lods_needs_rendered_system,
            trigger_lod_render,
            poll_rendering_lods,
            hide_lod,
            compute_meshes_and_kill_dead_entities,
        )
            .chain()
            .in_set(MaterialsSystemSet::RequestMaterialChanges)
            .run_if(in_state(GameState::Playing)),
    );

    add_statebound_resource::<RenderingLods, GameState>(app, GameState::Playing);
    add_statebound_resource::<NeedLods, GameState>(app, GameState::Playing);
    add_statebound_resource::<MeshesToCompute, GameState>(app, GameState::Playing);
}

#[cfg(test)]
mod test {
    use super::*;
    use bevy::{asset::RenderAssetUsages, mesh::PrimitiveTopology};

    fn queued_mesh(entity: Entity, structure_entity: Entity, vertices: usize, to_kill: Vec<LodRendersToDespawn>) -> QueuedLodMesh {
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0; 3]; vertices]);
        QueuedLodMesh {
            mesh,
            entity,
            structure_entity,
            to_kill,
        }
    }

    #[test]
    fn smallest_lod_mesh_centers_match_the_unchanged_mesh_locations() {
        let mut lod = Lod::Children(Box::new(std::array::from_fn(|_| Lod::Single(Box::default(), false))));
        let mut clean_locations = vec![];
        find_non_dirty(&lod, UnboundBlockCoordinate::ZERO, &mut clean_locations, 2 * CHUNK_DIMENSIONS);
        let clean_locations: HashSet<_> = clean_locations.into_iter().collect();
        assert_eq!(clean_locations.len(), 8);

        let Lod::Children(children) = &mut lod else {
            unreachable!();
        };
        for child in children.iter_mut() {
            let Lod::Single(_, dirty) = child else {
                unreachable!();
            };
            *dirty = true;
        }
        let rendered = Mutex::new(Some(vec![]));
        recursively_process_lod(
            &lod,
            2,
            2,
            &lod,
            BlockCoordinate::ZERO,
            UnboundBlockCoordinate::ZERO,
            &rendered,
            &Registry::new("blocks"),
            &ManyToOneRegistry::new(),
            &BlockMeshRegistry::new(),
            &Registry::new("textures"),
            &Registry::new("materials"),
            &Registry::new("lighting"),
            &BlockRenderingModes::default(),
        );
        let meshes = rendered.into_inner().unwrap().unwrap();
        assert_eq!(meshes.len(), 8);
        let mut rendered_locations = HashSet::new();
        for (_, translation, scale, location) in meshes {
            assert_eq!(scale, 1);
            assert_eq!(location.abs(), BlockCoordinate::new(16, 16, 16));
            assert_eq!(translation, Vec3::new(location.x as f32, location.y as f32, location.z as f32));
            rendered_locations.insert(location);
        }
        assert_eq!(rendered_locations, clean_locations);
    }

    #[test]
    fn replacement_regions_overlap_only_where_their_volumes_intersect() {
        let origin = UnboundBlockCoordinate::ZERO;
        let half_chunk = CHUNK_DIMENSIONS_UB / 2;
        assert!(lod_regions_overlap(origin, 1, origin, 1));
        for x in [-half_chunk, half_chunk] {
            for y in [-half_chunk, half_chunk] {
                for z in [-half_chunk, half_chunk] {
                    let child = UnboundBlockCoordinate::new(x, y, z);
                    assert!(lod_regions_overlap(origin, 2, child, 1));
                    assert!(lod_regions_overlap(child, 1, origin, 2));
                }
            }
        }
        for other in [
            UnboundBlockCoordinate::new(CHUNK_DIMENSIONS_UB, 0, 0),
            UnboundBlockCoordinate::new(0, -CHUNK_DIMENSIONS_UB, 0),
            UnboundBlockCoordinate::new(0, 0, CHUNK_DIMENSIONS_UB),
            UnboundBlockCoordinate::new(0, 0, CHUNK_DIMENSIONS_UB * 10),
        ] {
            assert!(!lod_regions_overlap(origin, 1, other, 1));
            assert!(!lod_regions_overlap(other, 1, origin, 1));
        }
    }

    #[test]
    fn uploads_spread_large_meshes_across_frames_and_keep_old_terrain_until_ready() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<MeshesToCompute>()
            .add_systems(Update, compute_meshes_and_kill_dead_entities);
        let planet = app.world_mut().spawn(LodMeshUploads(2)).id();
        let old = app.world_mut().spawn_empty().id();
        let first = app.world_mut().spawn_empty().id();
        let second = app.world_mut().spawn_empty().id();
        let counter = LodRendersToDespawn(Arc::new(Mutex::new((old, 2))));
        // An individual oversized mesh must still make progress.
        app.world_mut().resource_mut::<MeshesToCompute>().extend([
            queued_mesh(first, planet, LOD_VERTICES_PER_FRAME + 1, vec![counter.clone()]),
            queued_mesh(second, planet, 3, vec![counter]),
        ]);

        app.update();
        assert!(app.world().get::<Mesh3d>(first).is_some());
        assert!(app.world().get::<Mesh3d>(second).is_none());
        assert!(app.world().get::<NeedsDespawned>(old).is_none());
        assert_eq!(app.world().get::<LodMeshUploads>(planet).unwrap().0, 1);
        assert_eq!(app.world().resource::<MeshesToCompute>().len(), 1);

        app.update();
        assert!(app.world().get::<Mesh3d>(second).is_some());
        assert!(app.world().get::<NeedsDespawned>(old).is_some());
        assert!(app.world().get::<LodMeshUploads>(planet).is_none());
        assert!(app.world().resource::<MeshesToCompute>().is_empty());
    }

    #[test]
    fn discarded_uploads_release_their_replacement_counters() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<MeshesToCompute>()
            .add_systems(Update, compute_meshes_and_kill_dead_entities);
        let planet = app.world_mut().spawn(LodMeshUploads(1)).id();
        let old = app.world_mut().spawn_empty().id();
        let missing = app.world_mut().spawn_empty().id();
        app.world_mut().despawn(missing);
        app.world_mut().resource_mut::<MeshesToCompute>().push_back(queued_mesh(
            missing,
            planet,
            3,
            vec![LodRendersToDespawn(Arc::new(Mutex::new((old, 1))))],
        ));

        app.update();
        assert!(app.world().get::<NeedsDespawned>(old).is_some());
        assert!(app.world().get::<LodMeshUploads>(planet).is_none());
        assert!(app.world().resource::<MeshesToCompute>().is_empty());
        assert!(app.world().resource::<Assets<Mesh>>().is_empty());
    }

    #[test]
    fn test_make_dirty() {
        let mut lod = Lod::Children(Box::new([
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), true),
            Lod::Single(Default::default(), false),
        ]));

        // 5 6 7 2

        mark_adjacent_chunks_dirty(&mut lod, 2);

        match lod {
            Lod::Children(c) => {
                assert!(
                    matches!(
                        c.as_ref(),
                        [
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                            Lod::Single(_, true),
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                        ]
                    ),
                    "{c:?}"
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn test_make_dirty_2() {
        let mut lod = Lod::Children(Box::new([
            Lod::Single(Default::default(), true),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
        ]));

        mark_adjacent_chunks_dirty(&mut lod, 2);

        match lod {
            Lod::Children(c) => {
                assert!(
                    matches!(
                        c.as_ref(),
                        [
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                            Lod::Single(_, false),
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                        ]
                    ),
                    "{c:?}"
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn test_make_dirty_sub_child() {
        let mut lod = Lod::Children(Box::new([
            Lod::Children(Box::new([
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), true),
            ])),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
        ]));

        mark_adjacent_chunks_dirty(&mut lod, 4);

        match lod {
            Lod::Children(c) => match c.as_ref() {
                [
                    Lod::Children(c),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, true),
                    Lod::Single(_, true),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                ] => match c.as_ref() {
                    [
                        Lod::Single(_, false),
                        Lod::Single(_, false),
                        Lod::Single(_, false),
                        Lod::Single(_, true),
                        Lod::Single(_, true),
                        Lod::Single(_, false),
                        Lod::Single(_, true),
                        Lod::Single(_, true),
                    ] => {}
                    _ => panic!("{c:?}"),
                },
                _ => panic!("{c:?}"),
            },
            _ => unreachable!(),
        }
    }

    #[test]
    fn test_make_dirty_sub_child_2() {
        let mut lod = Lod::Children(Box::new([
            Lod::Children(Box::new([
                Lod::Children(Box::new([
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), false),
                    Lod::Single(Default::default(), true),
                ])),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
                Lod::Single(Default::default(), false),
            ])),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
            Lod::Single(Default::default(), false),
        ]));

        mark_adjacent_chunks_dirty(&mut lod, 8);

        match lod {
            Lod::Children(c) => match c.as_ref() {
                [
                    Lod::Children(c),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                    Lod::Single(_, false),
                ] => match c.as_ref() {
                    [
                        Lod::Children(c),
                        Lod::Single(_, false),
                        Lod::Single(_, false),
                        Lod::Single(_, true),
                        Lod::Single(_, true),
                        Lod::Single(_, false),
                        Lod::Single(_, false),
                        Lod::Single(_, false),
                    ] => match c.as_ref() {
                        [
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                            Lod::Single(_, false),
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                            Lod::Single(_, false),
                            Lod::Single(_, true),
                            Lod::Single(_, true),
                        ] => {}
                        _ => panic!("{c:?}"),
                    },
                    _ => panic!("{c:?}"),
                },
                _ => panic!("{c:?}"),
            },
            _ => unreachable!(),
        }
    }
}
