//! Responsible for the collider generation of a structure.structure_physics.rs

use std::collections::VecDeque;
use std::sync::{Arc, RwLockReadGuard};

use crate::block::Block;
use crate::block::blocks::fluid::FLUID_COLLISION_GROUP;
use crate::ecs::add_multi_statebound_resource;
use crate::ecs::sets::FixedUpdateSet;
use crate::events::block_events::BlockChangedMessage;
use crate::prelude::UnboundChunkBlockCoordinate;
use crate::registry::identifiable::Identifiable;
use crate::registry::{ReadOnlyRegistry, Registry};
use crate::state::GameState;
use crate::structure::block_storage::BlockStorer;
use crate::structure::chunk::{CHUNK_DIMENSIONS, Chunk, ChunkUnloadMessage};
use crate::structure::coordinates::{ChunkBlockCoordinate, ChunkCoordinate, UnboundChunkCoordinate};
use crate::structure::events::ChunkSetMessage;
use crate::structure::{ChunkNeighbors, Structure};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy_rapier3d::geometry::{CollisionGroups, Group};
use bevy_rapier3d::math::Vect;
use bevy_rapier3d::plugin::RapierContextEntityLink;
use bevy_rapier3d::prelude::{Collider, ColliderMassProperties, ReadMassProperties, Rot, Sensor};
use rayon::prelude::{IntoParallelIterator, ParallelIterator};

use super::block_colliders::{BlockCollider, BlockColliderMode, BlockColliderType, ConnectedCollider, CustomCollider};

type GenerateCollider = (Collider, f32, BlockColliderMode, Option<Group>);

#[derive(Component, Debug, Reflect, Clone, Copy)]
/// Often times chunks will need multiple entities to store their physics information.
///
/// As such, each entity that stores the colliders of a chunk as well as the chunk entity itself will have this component.
/// When doing things such as raycasting, make sure to query against the [`ChunkPhysicsPart`] component instead
/// of the [`crate::structure::chunk::ChunkEntity`] component.
pub struct ChunkPhysicsPart {
    /// The chunk this belongs to
    pub chunk_entity: Entity,
    /// The structure this belongs to
    pub structure_entity: Entity,
}

#[derive(Debug, Reflect)]
struct ColliderChunkPair {
    collider_entity: Entity,
    chunk_entity: Entity,
}

#[derive(Debug, Default, Component, Reflect)]
struct ChunkPhysicsParts {
    pairs: Vec<ColliderChunkPair>,
}

/// Blocks along each side of a chunk.
const DIM: usize = CHUNK_DIMENSIONS as usize;

/// Index of a block in a chunk-sized mask.
fn mask_index(x: usize, y: usize, z: usize) -> usize {
    (z * DIM + y) * DIM + x
}

/// Covers every set block of `mask` with as few boxes as is quick to find, and clears `mask`.
///
/// Greedy: from each block not yet covered, a box grows along x as far as it can, then along y
/// while every row is full, then along z while every layer is full. A chunk that's all one kind of
/// block becomes a single box, where the old octree only merged aligned power-of-two cubes.
///
/// Returns each box's center (relative to the chunk's center) and half extents.
fn merge_into_boxes(mask: &mut [bool]) -> Vec<(Vect, Vect)> {
    debug_assert_eq!(mask.len(), DIM * DIM * DIM);
    let mut boxes = vec![];
    for z in 0..DIM {
        for y in 0..DIM {
            for x in 0..DIM {
                if !mask[mask_index(x, y, z)] {
                    continue;
                }

                let mut w = 1;
                while x + w < DIM && mask[mask_index(x + w, y, z)] {
                    w += 1;
                }
                let mut h = 1;
                while y + h < DIM && (x..x + w).all(|xx| mask[mask_index(xx, y + h, z)]) {
                    h += 1;
                }
                let mut d = 1;
                while z + d < DIM && (y..y + h).all(|yy| (x..x + w).all(|xx| mask[mask_index(xx, yy, z + d)])) {
                    d += 1;
                }

                for zz in z..z + d {
                    for yy in y..y + h {
                        for xx in x..x + w {
                            mask[mask_index(xx, yy, zz)] = false;
                        }
                    }
                }

                let half = Vect::new(w as f32, h as f32, d as f32) / 2.0;
                let center = Vect::new(x as f32, y as f32, z as f32) + half - DIM as f32 / 2.0;
                boxes.push((center, half));
            }
        }
    }
    boxes
}

/// The colliders of a chunk's blocks.
///
/// Full solid blocks and fluid blocks are merged into as few boxes as possible (see
/// [`merge_into_boxes`]): planet chunks are mostly those, and every box costs physics time (a chunk
/// of sea used to be 32768 of them). Every other block gets its own colliders.
///
/// The mass is the total density of the full solid blocks.
fn generate_colliders(
    neighbors: ChunkNeighbors<'_>,
    chunk: &Chunk,
    blocks: &RwLockReadGuard<Registry<Block>>,
    colliders_registry: &RwLockReadGuard<Registry<BlockCollider>>,
    colliders: &mut Vec<(Vect, Rot, Collider)>,
    sensor_colliders: &mut Vec<(Vect, Rot, Collider)>,
    fluid_colliders: &mut Vec<(Vect, Rot, Collider)>,
    mass: &mut f32,
) {
    let mut solid = vec![false; DIM * DIM * DIM];
    let mut fluid = vec![false; DIM * DIM * DIM];

    for z in 0..CHUNK_DIMENSIONS {
        for y in 0..CHUNK_DIMENSIONS {
            for x in 0..CHUNK_DIMENSIONS {
                let coord = ChunkBlockCoordinate::new(x, y, z).expect("Invalid chunk coordinate");
                let block = blocks.from_numeric_id(chunk.block_at(coord));
                let index = mask_index(x as usize, y as usize, z as usize);
                let location = Vect::new(x as f32, y as f32, z as f32) + 0.5 - DIM as f32 / 2.0;

                match colliders_registry.from_id(block.unlocalized_name()).map(|x| &x.collider) {
                    Some(BlockColliderType::Full(BlockColliderMode::NormalCollider)) => {
                        solid[index] = true;
                        // mass = volume * density = 1*1*1*density = density
                        *mass += block.density();
                    }
                    Some(BlockColliderType::Full(BlockColliderMode::SensorCollider)) => {
                        sensor_colliders.push((location, Rot::IDENTITY, Collider::cuboid(0.5, 0.5, 0.5)));
                    }
                    Some(BlockColliderType::Fluid) => fluid[index] = true,
                    Some(BlockColliderType::Empty) => {}
                    Some(BlockColliderType::Custom(custom_colliders)) => {
                        let block_rotation = chunk.block_rotation(coord).as_quat();
                        process_custom_collider(custom_colliders, location, block_rotation, colliders, sensor_colliders);
                    }
                    Some(BlockColliderType::Connected(connected_colliders)) => {
                        let block_rotation = chunk.block_rotation(coord).as_quat();

                        let check_coord_connection = |dir: UnboundChunkBlockCoordinate| {
                            ChunkBlockCoordinate::try_from(coord + dir)
                                .map(|x| block.should_connect_with(blocks.from_numeric_id(chunk.block_at(x))))
                                .unwrap_or_else(|_| {
                                    neighbors
                                        .check_at(coord + dir)
                                        .map(|(c, coord)| block.should_connect_with(blocks.from_numeric_id(c.block_at(coord))))
                                        .unwrap_or(false)
                                })
                        };

                        process_connected_colliders(
                            check_coord_connection(UnboundChunkBlockCoordinate::POS_X),
                            check_coord_connection(UnboundChunkBlockCoordinate::NEG_X),
                            check_coord_connection(UnboundChunkBlockCoordinate::POS_Y),
                            check_coord_connection(UnboundChunkBlockCoordinate::NEG_Y),
                            check_coord_connection(UnboundChunkBlockCoordinate::POS_Z),
                            check_coord_connection(UnboundChunkBlockCoordinate::NEG_Z),
                            connected_colliders,
                            location,
                            block_rotation,
                            colliders,
                            sensor_colliders,
                        );
                    }
                    None => panic!("Got None for block collider for block {}!", block.unlocalized_name()),
                }
            }
        }
    }

    for (mask, out) in [(&mut solid, colliders), (&mut fluid, fluid_colliders)] {
        out.extend(
            merge_into_boxes(mask)
                .into_iter()
                .map(|(center, half)| (center, Rot::IDENTITY, Collider::cuboid(half.x, half.y, half.z))),
        );
    }
}

fn process_connected_colliders(
    right: bool,
    left: bool,
    top: bool,
    bottom: bool,
    front: bool,
    back: bool,
    cc: &ConnectedCollider,
    location: Vec3,
    block_rotation: Quat,
    colliders: &mut Vec<(Vec3, Quat, Collider)>,
    sensor_colliders: &mut Vec<(Vec3, Quat, Collider)>,
) {
    if right {
        process_custom_collider(&cc.right.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.right.non_connected, location, block_rotation, colliders, sensor_colliders);
    }

    if left {
        process_custom_collider(&cc.left.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.left.non_connected, location, block_rotation, colliders, sensor_colliders);
    }

    if top {
        process_custom_collider(&cc.top.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.top.non_connected, location, block_rotation, colliders, sensor_colliders);
    }

    if bottom {
        process_custom_collider(&cc.bottom.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.bottom.non_connected, location, block_rotation, colliders, sensor_colliders);
    }

    if front {
        process_custom_collider(&cc.front.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.front.non_connected, location, block_rotation, colliders, sensor_colliders);
    }

    if back {
        process_custom_collider(&cc.back.connected, location, block_rotation, colliders, sensor_colliders);
    } else {
        process_custom_collider(&cc.back.non_connected, location, block_rotation, colliders, sensor_colliders);
    }
}

fn process_custom_collider(
    custom_colliders: &[CustomCollider],
    location: Vec3,
    block_rotation: Quat,
    colliders: &mut Vec<(Vec3, Quat, Collider)>,
    sensor_colliders: &mut Vec<(Vec3, Quat, Collider)>,
) {
    for custom_collider in custom_colliders.iter() {
        let loc = location + block_rotation.mul_vec3(custom_collider.offset);
        let rot = block_rotation.mul_quat(custom_collider.rotation);

        let collider_info = (loc, rot, custom_collider.collider.clone());

        match custom_collider.mode {
            BlockColliderMode::NormalCollider => {
                colliders.push(collider_info);
            }
            BlockColliderMode::SensorCollider => {
                sensor_colliders.push(collider_info);
            }
        }
    }
}

fn generate_chunk_collider(
    structure: ChunkNeighbors<'_>,
    chunk: &Chunk,
    blocks: &RwLockReadGuard<Registry<Block>>,
    colliders_registry: &RwLockReadGuard<Registry<BlockCollider>>,
) -> Vec<GenerateCollider> {
    let mut colliders: Vec<(Vect, Rot, Collider)> = Vec::new();
    let mut sensor_colliders: Vec<(Vect, Rot, Collider)> = Vec::new();
    let mut fluid_colliders: Vec<(Vect, Rot, Collider)> = Vec::new();

    let mut mass: f32 = 0.0;

    generate_colliders(
        structure,
        chunk,
        blocks,
        colliders_registry,
        &mut colliders,
        &mut sensor_colliders,
        &mut fluid_colliders,
        &mut mass,
    );

    let mut all_colliders = Vec::with_capacity(3);

    if !colliders.is_empty() {
        all_colliders.push((Collider::compound(colliders), mass, BlockColliderMode::NormalCollider, None));
    }
    if !sensor_colliders.is_empty() {
        // 0.0 for mass because it's all accounted for in non-sensor colliders.
        all_colliders.push((Collider::compound(sensor_colliders), 0.0, BlockColliderMode::SensorCollider, None));
    }
    if !fluid_colliders.is_empty() {
        // 0.0 for mass because it's all accounted for in non-fluid colliders.
        all_colliders.push((
            Collider::compound(fluid_colliders),
            0.0,
            BlockColliderMode::SensorCollider,
            Some(FLUID_COLLISION_GROUP),
        ));
    }

    all_colliders
}

#[derive(Debug, Hash, PartialEq, Eq, Message)]
/// This event is sent when a chunk needs new physics applied to it.
struct ChunkNeedsPhysicsMessage {
    chunk: ChunkCoordinate,
    structure_entity: Entity,
}

#[derive(Resource, Default)]
/// Chunks waiting for their colliders to be generated, oldest first, each at most once.
struct ChunksToGenerateColliders {
    queue: VecDeque<(ChunkCoordinate, Entity)>,
    queued: HashSet<(ChunkCoordinate, Entity)>,
}

impl ChunksToGenerateColliders {
    fn push(&mut self, chunk: ChunkCoordinate, structure_entity: Entity) {
        if self.queued.insert((chunk, structure_entity)) {
            self.queue.push_back((chunk, structure_entity));
        }
    }

    /// Takes up to `max` of the oldest chunks.
    fn take_batch(&mut self, max: usize) -> Vec<(ChunkCoordinate, Entity)> {
        let batch = self.queue.drain(..self.queue.len().min(max)).collect::<Vec<_>>();
        for entry in &batch {
            self.queued.remove(entry);
        }
        batch
    }
}

struct GeneratingChunkCollidersResult {
    chunk_entity: Entity,
    structure_entity: Entity,
    colliders: Vec<GenerateCollider>,
}

#[derive(Resource)]
struct GeneratingChunkCollidersTask(Task<Vec<GeneratingChunkCollidersResult>>);

fn read_physics_task(
    mut task: ResMut<GeneratingChunkCollidersTask>,
    mut commands: Commands,
    q_entity_link: Query<&RapierContextEntityLink>,
    transform_query: Query<&Transform>,
    mut physics_components_query: Query<&mut ChunkPhysicsParts>,
) {
    let Some(processed_chunk_colliders) = future::block_on(future::poll_once(&mut task.0)) else {
        return;
    };

    commands.remove_resource::<GeneratingChunkCollidersTask>();

    // Create new colliders

    // let processed_chunk_colliders =
    let mut new_physics_entities = vec![];

    for processed in processed_chunk_colliders {
        let GeneratingChunkCollidersResult {
            chunk_entity,
            structure_entity,
            colliders,
        } = processed;

        remove_chunk_colliders(&mut commands, &mut physics_components_query, structure_entity, chunk_entity);

        let mut first = true;

        if let Ok(mut chunk_entity_commands) = commands.get_entity(chunk_entity) {
            chunk_entity_commands.remove::<(Collider, Sensor, CollisionGroups)>();
        }

        let ent_link = q_entity_link.get(structure_entity).ok();

        for (collider, mass, collider_mode, collision_group) in colliders {
            if first {
                if let Ok(mut entity_commands) = commands.get_entity(chunk_entity) {
                    entity_commands.insert((
                        collider,
                        ColliderMassProperties::Mass(mass),
                        ChunkPhysicsPart {
                            chunk_entity,
                            structure_entity,
                        },
                    ));

                    if let Some(group) = collision_group {
                        entity_commands.insert(CollisionGroups::new(group, group));
                    }

                    if matches!(collider_mode, BlockColliderMode::SensorCollider) {
                        entity_commands.insert(Sensor);
                    }
                } else {
                    break; // No chunk found - may have been deleted
                }

                first = false;
            } else {
                let chunk_trans = transform_query
                    .get(chunk_entity)
                    .expect("No transform on a chunk??? (megamind face)");

                let mut child = commands.spawn((
                    ChunkPhysicsPart {
                        chunk_entity,
                        structure_entity,
                    },
                    *chunk_trans,
                    collider,
                    ColliderMassProperties::Mass(mass),
                ));

                if let Some(ent_link) = ent_link {
                    child.insert(*ent_link);
                }

                if let Some(group) = collision_group {
                    child.insert(CollisionGroups::new(group, group));
                }

                if matches!(collider_mode, BlockColliderMode::SensorCollider) {
                    child.insert(Sensor);
                }

                let child_entity = child.id();
                if let Ok(mut chunk_entity_cmds) = commands.get_entity(structure_entity) {
                    chunk_entity_cmds.add_child(child_entity);

                    // Store these children in a container so they can be properly deleted when new colliders are generated
                    new_physics_entities.push((
                        ColliderChunkPair {
                            chunk_entity,
                            collider_entity: child_entity,
                        },
                        structure_entity,
                    ));
                }
            }
        }
    }

    for (pair, structure_entity) in new_physics_entities {
        let Ok(mut chunk_phys_parts) = physics_components_query.get_mut(structure_entity) else {
            continue;
        };

        chunk_phys_parts.pairs.push(pair);
    }
}

/// The most chunks whose colliders are generated in one batch. Copying the chunks for the batch
/// happens on the main thread, so this keeps a burst of new chunks (like flying over a planet)
/// from stalling a frame.
const MAX_CHUNKS_PER_COLLIDER_BATCH: usize = 64;

/// Whether any block on `chunk`'s side facing `toward` (a unit offset) has connected colliders,
/// which depend on the blocks next to them.
fn face_has_connected_colliders(chunk: &Chunk, toward: UnboundChunkBlockCoordinate, connected: &[bool]) -> bool {
    let edge = |d| if d > 0 { CHUNK_DIMENSIONS - 1 } else { 0 };
    (0..CHUNK_DIMENSIONS).any(|a| {
        (0..CHUNK_DIMENSIONS).any(|b| {
            let (x, y, z) = if toward.x != 0 {
                (edge(toward.x), a, b)
            } else if toward.y != 0 {
                (a, edge(toward.y), b)
            } else {
                (a, b, edge(toward.z))
            };
            let id = chunk.block_at(ChunkBlockCoordinate::new(x, y, z).expect("On the chunk"));
            connected.get(id as usize).copied().unwrap_or(false)
        })
    })
}

/// This system is responsible for adding colliders to chunks
///
/// Due to bevy_rapier issues, the colliders cannot be children of the chunks, but rather have to be
/// children of the structure itself. This causes a bunch of issues, namely having to clean them up
/// seperately whenever we delete a chunk.
fn listen_for_new_physics_event(
    mut commands: Commands,
    structure_query: Query<&Structure>,
    mut event_reader: MessageReader<ChunkNeedsPhysicsMessage>,
    blocks: Res<ReadOnlyRegistry<Block>>,
    colliders: Res<ReadOnlyRegistry<BlockCollider>>,
    mut todo: ResMut<ChunksToGenerateColliders>,
    generating: Option<Res<GeneratingChunkCollidersTask>>,
) {
    if event_reader.is_empty() && todo.queue.is_empty() {
        return;
    }

    if !event_reader.is_empty() {
        // Which blocks (by numeric id) have colliders that connect to their neighbors.
        let connected = {
            let blocks = blocks.registry();
            let colliders = colliders.registry();
            let mut connected = vec![];
            for block in blocks.iter() {
                let id = block.id() as usize;
                if connected.len() <= id {
                    connected.resize(id + 1, false);
                }
                connected[id] = matches!(
                    colliders.from_id(block.unlocalized_name()).map(|x| &x.collider),
                    Some(BlockColliderType::Connected(_))
                );
            }
            connected
        };

        for ev in event_reader.read() {
            todo.push(ev.chunk, ev.structure_entity);

            // A neighbor's colliders only change with this chunk if it has connected colliders
            // touching it, which planet terrain never does.
            let Ok(structure) = structure_query.get(ev.structure_entity) else {
                continue;
            };
            let unbound = UnboundChunkCoordinate::from(ev.chunk);
            for dir in [
                UnboundChunkBlockCoordinate::POS_X,
                UnboundChunkBlockCoordinate::NEG_X,
                UnboundChunkBlockCoordinate::POS_Y,
                UnboundChunkBlockCoordinate::NEG_Y,
                UnboundChunkBlockCoordinate::POS_Z,
                UnboundChunkBlockCoordinate::NEG_Z,
            ] {
                let neighbor = UnboundChunkCoordinate::new(unbound.x + dir.x, unbound.y + dir.y, unbound.z + dir.z);
                let Ok(neighbor) = ChunkCoordinate::try_from(neighbor) else {
                    continue;
                };
                let Some(chunk) = structure.chunk_at(neighbor) else {
                    continue;
                };
                let back = UnboundChunkBlockCoordinate::new(-dir.x, -dir.y, -dir.z);
                if face_has_connected_colliders(chunk, back, &connected) {
                    todo.push(neighbor, ev.structure_entity);
                }
            }
        }
    }

    if generating.is_some() {
        return;
    }

    let batch = todo.take_batch(MAX_CHUNKS_PER_COLLIDER_BATCH);

    // Each chunk is copied once, even if it's a neighbor of several chunks in the batch.
    let mut copies: HashMap<(Entity, ChunkCoordinate), Option<Arc<Chunk>>> = HashMap::default();
    let mut copy = |structure: &Structure, structure_entity: Entity, coord: UnboundChunkCoordinate| -> Option<Arc<Chunk>> {
        let coord = ChunkCoordinate::try_from(coord).ok()?;
        copies
            .entry((structure_entity, coord))
            .or_insert_with(|| structure.chunk_at(coord).map(|c| Arc::new(c.clone())))
            .clone()
    };

    let moved_todo = batch
        .into_iter()
        .flat_map(|(chunk_coord, structure_entity)| {
            let structure = structure_query.get(structure_entity).ok()?;
            let chunk_entity = structure.chunk_entity(chunk_coord)?;
            let u = UnboundChunkCoordinate::from(chunk_coord);
            let chunk = copy(structure, structure_entity, u)?;
            let neighbors = [
                u.neg_x(),
                u.pos_x(),
                u.neg_y(),
                u.pos_y(),
                u.neg_z(),
                u.pos_z(),
            ]
            .map(|n| copy(structure, structure_entity, n));
            Some((chunk_entity, structure_entity, chunk, neighbors))
        })
        .collect::<Vec<_>>();

    if moved_todo.is_empty() {
        return;
    }

    let blocks = blocks.clone();
    let colliders = colliders.clone();

    let task = AsyncComputeTaskPool::get().spawn(async move {
        let blocks = blocks.registry();
        let colliders = colliders.registry();

        moved_todo
            .into_par_iter()
            .map(|(chunk_entity, structure_entity, chunk, [neg_x, pos_x, neg_y, pos_y, neg_z, pos_z])| {
                let neighbors = ChunkNeighbors {
                    neg_x: neg_x.as_deref(),
                    pos_x: pos_x.as_deref(),
                    neg_y: neg_y.as_deref(),
                    pos_y: pos_y.as_deref(),
                    neg_z: neg_z.as_deref(),
                    pos_z: pos_z.as_deref(),
                };

                GeneratingChunkCollidersResult {
                    structure_entity,
                    chunk_entity,
                    colliders: generate_chunk_collider(neighbors, &chunk, &blocks, &colliders),
                }
            })
            .collect::<Vec<_>>()
    });

    commands.insert_resource(GeneratingChunkCollidersTask(task));
}

fn clean_unloaded_chunk_colliders(
    mut commands: Commands,
    mut physics_components_query: Query<&mut ChunkPhysicsParts>,
    mut event_reader: MessageReader<ChunkUnloadMessage>,
) {
    for ev in event_reader.read() {
        remove_chunk_colliders(&mut commands, &mut physics_components_query, ev.structure_entity, ev.chunk_entity);
    }
}

fn remove_chunk_colliders(
    commands: &mut Commands,
    physics_components_query: &mut Query<&mut ChunkPhysicsParts>,
    structure_entity: Entity,
    chunk_entity: Entity,
) {
    let Ok(mut chunk_phys_parts) = physics_components_query.get_mut(structure_entity) else {
        return;
    };

    chunk_phys_parts.pairs.retain(|chunk_part_entity| {
        if chunk_part_entity.chunk_entity != chunk_entity {
            return true;
        }

        if let Ok(mut x) = commands.get_entity(chunk_part_entity.collider_entity) {
            x.despawn();

            false
        } else {
            true
        }
    });
}

fn add_physics_parts(mut commands: Commands, query: Query<Entity, Added<Structure>>) {
    for ent in query.iter() {
        commands.entity(ent).insert(ChunkPhysicsParts::default());
    }
}

fn listen_for_structure_event(
    mut event: MessageReader<BlockChangedMessage>,
    mut chunk_set_event: MessageReader<ChunkSetMessage>,
    mut event_writer: MessageWriter<ChunkNeedsPhysicsMessage>,
) {
    let mut to_do: HashSet<ChunkNeedsPhysicsMessage> = HashSet::new();

    for ev in event.read() {
        to_do.insert(ChunkNeedsPhysicsMessage {
            chunk: (ev.block.chunk_coords()),
            structure_entity: ev.block.structure(),
        });
    }

    for ev in chunk_set_event.read() {
        to_do.insert(ChunkNeedsPhysicsMessage {
            chunk: ev.coords,
            structure_entity: ev.structure_entity,
        });
    }

    for event in to_do {
        event_writer.write(event);
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
enum StructurePhysicsSet {
    StructurePhysicsLogic,
}

pub(super) fn register(app: &mut App) {
    // OLD: This goes in `PreUpdate` because rapier seems to hate adding a rigid body w/ children that have colliders in the same frame.
    // If you feel like fixing this, more power to you.
    app.configure_sets(
        FixedUpdate,
        StructurePhysicsSet::StructurePhysicsLogic,
        // StructurePhysicsSet::StructurePhysicsLogic.after(StructureLoadingSet::StructureLoaded),
    );

    #[cfg(feature = "client")]
    add_multi_statebound_resource::<ChunksToGenerateColliders, GameState>(app, GameState::LoadingData, GameState::Playing);
    #[cfg(feature = "server")]
    add_multi_statebound_resource::<ChunksToGenerateColliders, GameState>(app, GameState::Playing, GameState::Playing);

    app.add_message::<ChunkNeedsPhysicsMessage>()
        // This wasn't registered in bevy_rapier
        .register_type::<ReadMassProperties>()
        .register_type::<ColliderMassProperties>()
        .register_type::<ChunkPhysicsParts>()
        .add_systems(
            FixedUpdate,
            (
                add_physics_parts,
                listen_for_structure_event,
                listen_for_new_physics_event,
                read_physics_task.run_if(resource_exists::<GeneratingChunkCollidersTask>),
                clean_unloaded_chunk_colliders,
            )
                .in_set(FixedUpdateSet::Main)
                .run_if(resource_exists::<ChunksToGenerateColliders>)
                .chain()
                .in_set(StructurePhysicsSet::StructurePhysicsLogic),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Merges `mask` and checks the boxes cover exactly its blocks, each once. Returns the box count.
    fn merge_and_check(mask: &[bool]) -> usize {
        let mut work = mask.to_vec();
        let boxes = merge_into_boxes(&mut work);
        assert!(work.iter().all(|x| !x), "merging clears the mask");

        let mut covered = vec![0u8; mask.len()];
        for (center, half) in &boxes {
            let min = (*center - *half + DIM as f32 / 2.0).round();
            let max = (*center + *half + DIM as f32 / 2.0).round();
            for z in min.z as usize..max.z as usize {
                for y in min.y as usize..max.y as usize {
                    for x in min.x as usize..max.x as usize {
                        covered[mask_index(x, y, z)] += 1;
                    }
                }
            }
        }
        for (i, (&want, &got)) in mask.iter().zip(&covered).enumerate() {
            assert_eq!(got, want as u8, "block {i} covered {got} times");
        }
        boxes.len()
    }

    fn mask_from(f: impl Fn(usize, usize, usize) -> bool) -> Vec<bool> {
        let mut mask = vec![false; DIM * DIM * DIM];
        for z in 0..DIM {
            for y in 0..DIM {
                for x in 0..DIM {
                    mask[mask_index(x, y, z)] = f(x, y, z);
                }
            }
        }
        mask
    }

    #[test]
    fn a_full_chunk_is_one_box() {
        let mask = mask_from(|_, _, _| true);
        assert_eq!(merge_and_check(&mask), 1);
        let (center, half) = merge_into_boxes(&mut mask.clone())[0];
        assert_eq!(center, Vect::ZERO);
        assert_eq!(half, Vect::splat(DIM as f32 / 2.0));
    }

    #[test]
    fn an_empty_chunk_has_no_boxes() {
        assert_eq!(merge_and_check(&mask_from(|_, _, _| false)), 0);
    }

    #[test]
    fn a_flat_sea_is_one_box() {
        // Water up to a level that isn't a power of two still makes one box.
        assert_eq!(merge_and_check(&mask_from(|_, y, _| y < 13)), 1);
    }

    #[test]
    fn bumpy_ground_needs_far_fewer_boxes_than_blocks() {
        // Rolling terrain: the surface height changes every few blocks.
        let height = |x: usize, z: usize| 10 + ((x as f32 * 0.4).sin() * 4.0 + (z as f32 * 0.3).cos() * 4.0) as usize;
        let mask = mask_from(|x, y, z| y < height(x, z));
        let blocks = mask.iter().filter(|x| **x).count();
        let boxes = merge_and_check(&mask);
        assert!(boxes * 20 < blocks, "{boxes} boxes for {blocks} blocks");
    }

    #[test]
    fn scattered_blocks_are_covered_exactly() {
        // A pseudo-random mask: the worst case, but still exact.
        let mask = mask_from(|x, y, z| (x * 7 + y * 13 + z * 29 + x * y * z) % 5 < 2);
        merge_and_check(&mask);
    }
}
