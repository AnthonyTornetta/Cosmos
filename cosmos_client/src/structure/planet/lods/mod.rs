use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::renderer::RenderQueue,
    tasks::{AsyncComputeTaskPool, Task},
};
use bevy_app_compute::prelude::{AppComputeWorker, BevyEasyComputeSet};
use cosmos_core::{
    block::{Block, block_face::BlockFace},
    physics::location::Location,
    registry::{ReadOnlyRegistry, Registry, identifiable::Identifiable},
    state::GameState,
    structure::{
        Structure,
        block_storage::BlockStorer,
        chunk::{CHUNK_DIMENSIONS, CHUNK_DIMENSIONS_USIZE},
        coordinates::{BlockCoordinate, ChunkBlockCoordinate, CoordinateType, UnboundChunkCoordinate, UnboundCoordinateType},
        lod::{Lod, LodComponent},
        lod_chunk::{LodBlockSubScale, LodChunk},
        planet::{
            Planet,
            biosphere::Biosphere,
            generation::{
                biome::{Biome, BiomeParameters, BiosphereBiomesRegistry},
                planet_map::{self, PlanetMap, gpu::PlanetMapSlots},
                terrain_generation::{BiosphereShaderWorker, GenerationParams, N_CHUNKS, PlanetTerrainSeed, TerrainData, U32Vec4},
            },
        },
    },
    utils::array_utils::{flatten, flatten_4d},
};
use cosmos_core::{netty::client::LocalPlayer, structure::planet::biosphere::BiosphereMarker};
use futures_lite::future;
use rayon::prelude::*;

/// The largest LOD scale drawn with voxels. Farther than that, the surface patches
/// (`super::surface`, block columns) draw the terrain instead.
pub(crate) const MAX_VOXEL_LOD_SCALE: CoordinateType = 8;

#[derive(Debug, Default)]
enum LodRequest {
    #[default]
    Same,
    /// Nothing is drawn here with voxels (it's beyond [`MAX_VOXEL_LOD_SCALE`]).
    Empty,
    /// Waiting for this chunk to be generated.
    Single(LodKey),
    /// Breaks a single cube into 8 sub-cubes.
    ///
    /// The indicies of each cube follow a clockwise direction starting on the bottom-left-back
    ///
    /// ```
    ///    +-----------+
    ///   /  5    6   /|
    ///  /  4    7   / |
    /// +-----------+  |
    /// |           |  |
    /// |           |  +
    /// |   1    2  | /
    /// |  0    3   |/
    /// +-----------+
    /// ```
    Multi(Box<[LodRequest; 8]>),
    Done(LodKey, Box<LodChunk>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// Identifies a LOD chunk by where it is and its scale, so one generated for an abandoned request
/// can fill the same chunk in the next one.
struct LodKey {
    structure: Entity,
    /// The bits of the chunk's corner (`GenerationParams::chunk_coords`).
    corner: [u32; 3],
    /// The bits of the chunk's scale.
    scale: u32,
}

#[derive(Resource, Default)]
/// LOD chunks generated, or being generated, outside of the request that needs them.
///
/// When the player moves on before a request finishes, it's replaced by one for where they are now
/// (see [`generate_player_lods`]). The chunks the old request already generated, and the ones the
/// GPU is still working on, are kept here so the new request reuses them.
struct LodGenerationProgress {
    /// Generated chunks not yet part of a request.
    finished: HashMap<LodKey, LodChunk>,
    /// Chunks sent to the GPU whose results haven't come back yet.
    in_flight: HashSet<LodKey>,
}

#[derive(Debug, Component)]
pub(crate) struct LodBeingGenerated(LodRequest);

#[derive(Debug)]
pub(crate) struct NeedsGeneratedChunk {
    steps: Vec<usize>,
    scale: f32,
    structure_entity: Entity,
    structure_dimensions: CoordinateType,
    generation_params: GenerationParams,
    biosphere_unlocalized_name: String,
}

#[derive(Resource, Debug, Default)]
pub(crate) struct NeedGeneratedLodChunks(Vec<NeedsGeneratedChunk>);

impl NeedsGeneratedChunk {
    fn key(&self) -> LodKey {
        let corner = self.generation_params.chunk_coords;
        LodKey {
            structure: self.structure_entity,
            corner: [corner.x.to_bits(), corner.y.to_bits(), corner.z.to_bits()],
            scale: self.scale.to_bits(),
        }
    }
}

#[derive(Resource, Debug, Default)]
pub(crate) struct GeneratingLodChunks(Vec<NeedsGeneratedChunk>);

struct GeneratedLodChunk {
    structure_entity: Entity,
    key: LodKey,
    steps: Vec<usize>,
    chunk: LodChunk,
}

/// Only one GPU batch is converted at a time, so CPU work cannot accumulate behind the GPU.
#[derive(Resource, Default)]
struct GeneratingLodBlocks(Option<Task<Vec<GeneratedLodChunk>>>);

#[derive(Component)]
struct LastLodRequest(UnboundChunkCoordinate);

#[derive(Component, Debug)]
struct LodStuffTodo {
    request: LodRequest,
    chunks: Vec<NeedsGeneratedChunk>,
}

fn create_lod_request(
    scale: CoordinateType,
    render_distance: CoordinateType,
    rel_coords: UnboundChunkCoordinate,
    first: bool,
    current_lod: Option<&Lod>,
    lod_chunks: &mut Vec<NeedsGeneratedChunk>,
    structure: &Structure,
    biosphere_id: &str,
    terrain_seed: PlanetTerrainSeed,
    structure_entity: Entity,
    (min_block_range_inclusive, max_block_range_exclusive): (BlockCoordinate, BlockCoordinate),
    steps: Vec<usize>,
    biospheres: &Registry<Biosphere>,
) -> LodRequest {
    if scale == 1 {
        return match current_lod {
            Some(Lod::Single(_, _)) => LodRequest::Same,
            _ => {
                let key = add_new_needs_generated_chunk(
                    min_block_range_inclusive,
                    max_block_range_exclusive,
                    structure,
                    biosphere_id,
                    lod_chunks,
                    scale,
                    structure_entity,
                    steps,
                    terrain_seed,
                    biospheres,
                );

                LodRequest::Single(key)
            }
        };
    }

    let diameter = scale + render_distance - 1;

    let max_dist = diameter as UnboundCoordinateType;

    if !first && (rel_coords.x.abs() >= max_dist || rel_coords.y.abs() >= max_dist || rel_coords.z.abs() >= max_dist) {
        if scale > MAX_VOXEL_LOD_SCALE {
            return match current_lod {
                None | Some(Lod::None) => LodRequest::Same,
                _ => LodRequest::Empty,
            };
        }

        match current_lod {
            Some(Lod::Single(_, _)) => LodRequest::Same,
            _ => {
                let key = add_new_needs_generated_chunk(
                    min_block_range_inclusive,
                    max_block_range_exclusive,
                    structure,
                    biosphere_id,
                    lod_chunks,
                    scale,
                    structure_entity,
                    steps,
                    terrain_seed,
                    biospheres,
                );

                LodRequest::Single(key)
            }
        }
    } else {
        let s4 = scale as UnboundCoordinateType / 4;

        let (dx, dy, dz) = (
            (max_block_range_exclusive.x - min_block_range_inclusive.x) / 2,
            (max_block_range_exclusive.y - min_block_range_inclusive.y) / 2,
            (max_block_range_exclusive.z - min_block_range_inclusive.z) / 2,
        );

        let min = min_block_range_inclusive;
        let max = max_block_range_exclusive;

        let mut new_steps = (0..8)
            .map(|x| {
                let mut s = steps.clone();
                s.push(x);
                s
            })
            .collect::<Vec<Vec<usize>>>();

        let children = [
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(-s4, -s4, -s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[0]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x, min.y, min.z).into(), (max.x - dx, max.y - dy, max.z - dz).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(-s4, -s4, s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[1]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x, min.y, min.z + dz).into(), (max.x - dx, max.y - dy, max.z).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(s4, -s4, s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[2]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x + dx, min.y, min.z + dz).into(), (max.x, max.y - dy, max.z).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(s4, -s4, -s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[3]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x + dx, min.y, min.z).into(), (max.x, max.y - dy, max.z - dz).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(-s4, s4, -s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[4]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x, min.y + dy, min.z).into(), (max.x - dx, max.y, max.z - dz).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(-s4, s4, s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[5]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x, min.y + dy, min.z + dz).into(), (max.x - dx, max.y, max.z).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(s4, s4, s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[6]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x + dx, min.y + dy, min.z + dz).into(), (max.x, max.y, max.z).into()),
                new_steps.remove(0),
                biospheres,
            ),
            create_lod_request(
                scale / 2,
                render_distance,
                rel_coords - UnboundChunkCoordinate::new(s4, s4, -s4),
                false,
                match current_lod {
                    Some(Lod::Children(c)) => Some(&c[7]),
                    _ => None,
                },
                lod_chunks,
                structure,
                biosphere_id,
                terrain_seed,
                structure_entity,
                ((min.x + dx, min.y + dy, min.z).into(), (max.x, max.y, max.z - dz).into()),
                new_steps.remove(0),
                biospheres,
            ),
        ];

        if children.iter().all(|x| matches!(x, LodRequest::Same)) {
            LodRequest::Same
        } else {
            LodRequest::Multi(Box::new(children))
        }
    }
}

fn add_new_needs_generated_chunk(
    min_block_range_inclusive: BlockCoordinate,
    max_block_range_exclusive: BlockCoordinate,
    structure: &Structure,
    biosphere_id: &str,
    lod_chunks: &mut Vec<NeedsGeneratedChunk>,
    scale: u64,
    structure_entity: Entity,
    steps: Vec<usize>,
    terrain_seed: PlanetTerrainSeed,
    biospheres: &Registry<Biosphere>,
) -> LodKey {
    debug_assert!(
        max_block_range_exclusive.x - min_block_range_inclusive.x == max_block_range_exclusive.y - min_block_range_inclusive.y
            && max_block_range_exclusive.x - min_block_range_inclusive.x == max_block_range_exclusive.z - min_block_range_inclusive.z
    );

    let block_pos = structure.block_relative_position(min_block_range_inclusive) - Vec3::new(-0.5, 0.5, 0.5);

    let biosphere = biospheres.from_id(biosphere_id).expect("Missing biosphere ;(");
    let sea_level = biosphere.sea_level_percent();

    let chunk = NeedsGeneratedChunk {
        biosphere_unlocalized_name: biosphere_id.into(),
        steps,
        generation_params: GenerationParams {
            biosphere_id: U32Vec4::splat(biosphere.id() as u32),
            chunk_coords: Vec4::new(block_pos.x, block_pos.y, block_pos.z, 0.0),
            scale: Vec4::splat(scale as f32),
            sea_level: Vec4::splat(sea_level * structure.block_dimensions().x as f32 / 2.0),
            terrain_seed: terrain_seed.as_gpu_value(),
            // Filled in when the chunk is sent to the GPU.
            map: U32Vec4::default(),
        },
        scale: scale as f32,
        structure_dimensions: structure.block_dimensions().x,
        structure_entity,
    };
    let key = chunk.key();
    lod_chunks.push(chunk);
    key
}

fn flag_for_generation(
    mut commands: Commands,
    mut q_structures: Query<(Entity, &mut LodStuffTodo), (Without<LodBeingGenerated>, With<Planet>)>,
    mut needs_generated_lod_chunks: ResMut<NeedGeneratedLodChunks>,
    mut progress: ResMut<LodGenerationProgress>,
) {
    for (ent, mut lod_request) in q_structures.iter_mut() {
        let chunks = std::mem::take(&mut lod_request.chunks);
        let wanted: HashSet<LodKey> = chunks.iter().map(|c| c.key()).collect();
        // Finished chunks this request doesn't use won't be needed again soon.
        progress.finished.retain(|key, _| key.structure != ent || wanted.contains(key));
        for request in chunks {
            // Already generated (`fill_from_finished` uses it), or on its way.
            let key = request.key();
            if progress.finished.contains_key(&key) || progress.in_flight.contains(&key) {
                continue;
            }
            needs_generated_lod_chunks.0.push(request);
        }

        debug!("Inserting LOD being generated!");
        commands
            .entity(ent)
            .remove::<LodStuffTodo>()
            .insert(LodBeingGenerated(std::mem::take(&mut lod_request.request)));
    }
}

#[derive(Resource)]
struct ChunkGenerationTimer(Instant);

#[derive(Resource, Default)]
/// Which planets' maps are in the LOD worker's map buffers.
struct LodMapSlots(PlanetMapSlots);

fn send_chunks_to_gpu(
    mut currently_generating_chunks: ResMut<GeneratingLodChunks>,
    mut needs_generated_chunks: ResMut<NeedGeneratedLodChunks>,
    mut worker: ResMut<AppComputeWorker<BiosphereShaderWorker>>,
    mut commands: Commands,
    generating_blocks: Res<GeneratingLodBlocks>,
    mut map_slots: ResMut<LodMapSlots>,
    q_maps: Query<&PlanetMap>,
    render_queue: Res<RenderQueue>,
    mut progress: ResMut<LodGenerationProgress>,
) {
    if !currently_generating_chunks.0.is_empty() || generating_blocks.0.is_some() {
        return;
    }

    if !needs_generated_chunks.0.is_empty() {
        let (Some(texels), Some(rivers)) = (
            worker.get_buffer(planet_map::gpu::TEXELS_BUFFER).cloned(),
            worker.get_buffer(planet_map::gpu::RIVERS_BUFFER).cloned(),
        ) else {
            error!("Terrain worker is missing its planet map buffers!");
            return;
        };

        let mut chunk_count: u32 = 0;

        let mut todo: [GenerationParams; N_CHUNKS as usize] = [GenerationParams::default(); N_CHUNKS as usize];

        // Chunks whose planet map isn't ready yet, or doesn't fit on the GPU this time.
        let mut waiting = Vec::new();
        map_slots.0.begin_batch();

        while chunk_count < N_CHUNKS {
            let Some(mut doing) = needs_generated_chunks.0.pop() else {
                break;
            };

            let Ok(map) = q_maps.get(doing.structure_entity) else {
                waiting.push(doing);
                continue;
            };
            let Some(map_reference) = map_slots.0.reference(doing.structure_entity, map, &render_queue, &texels, &rivers) else {
                waiting.push(doing);
                continue;
            };
            doing.generation_params.map = map_reference;

            todo[chunk_count as usize] = doing.generation_params;
            chunk_count += 1;

            progress.in_flight.insert(doing.key());
            currently_generating_chunks.0.push(doing);
        }

        needs_generated_chunks.0.extend(waiting.into_iter().rev());

        if chunk_count == 0 {
            return;
        }

        worker.write("params", &todo);
        worker.write("chunk_count", &chunk_count);

        debug!("Executing GPU shader to generate LODs!");

        commands.insert_resource(ChunkGenerationTimer(Instant::now()));

        worker.execute();
    }
}

fn read_gpu_data(
    worker: ResMut<AppComputeWorker<BiosphereShaderWorker>>,
    mut currently_generating_chunks: ResMut<GeneratingLodChunks>,
    mut generating_blocks: ResMut<GeneratingLodBlocks>,
    biosphere_biomes: Res<ReadOnlyRegistry<BiosphereBiomesRegistry>>,
    biomes: Res<ReadOnlyRegistry<Biome>>,
    biospheres: Res<ReadOnlyRegistry<Biosphere>>,
    blocks: Res<ReadOnlyRegistry<Block>>,
    timer: Res<ChunkGenerationTimer>,
    mut commands: Commands,
) {
    if !worker.ready() {
        return;
    }

    let millis_took = timer.0.elapsed().as_millis();

    if millis_took > 1000 {
        warn!(
            "Got lod chunks back from gpu after a long wait! Took {millis_took}ms for {} lod chunks.",
            currently_generating_chunks.0.len()
        );
    }

    let values: Vec<TerrainData> = worker.try_read_vec("values").expect("Failed to read chunk generation values!");
    let chunks = std::mem::take(&mut currently_generating_chunks.0);
    let biosphere_biomes = biosphere_biomes.clone();
    let biomes = biomes.clone();
    let biospheres = biospheres.clone();
    let blocks = blocks.clone();

    // Move the readback into the task instead of copying it or waiting for a Rayon batch this frame.
    generating_blocks.0 = Some(AsyncComputeTaskPool::get().spawn(async move {
        let biosphere_biomes = biosphere_biomes.registry();
        let biomes = biomes.registry();
        let biospheres = biospheres.registry();
        let blocks = blocks.registry();

        chunks
            .into_par_iter()
            .enumerate()
            .map(|(w, chunk)| {
                let start = flatten_4d(0, 0, 0, w, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE);
                let end = start + CHUNK_DIMENSIONS_USIZE.pow(3);
                generate_chunk_from_gpu_data(chunk, &values[start..end], &biosphere_biomes, &biomes, &biospheres, &blocks)
            })
            .collect()
    }));
    commands.remove_resource::<ChunkGenerationTimer>();
}

fn poll_generated_blocks(
    mut generating_blocks: ResMut<GeneratingLodBlocks>,
    mut q_lod: Query<&mut LodBeingGenerated>,
    mut progress: ResMut<LodGenerationProgress>,
) {
    let Some(task) = generating_blocks.0.as_mut() else {
        return;
    };
    let Some(chunks) = future::block_on(future::poll_once(task)) else {
        return;
    };
    generating_blocks.0 = None;

    for chunk in chunks {
        progress.in_flight.remove(&chunk.key);
        // Chunks the current request doesn't need (it was replaced) are kept for the next one.
        let unused = match q_lod.get_mut(chunk.structure_entity) {
            Ok(mut lod_being_generated) => fill_request(&mut lod_being_generated.0, &chunk.steps, chunk.key, chunk.chunk).err(),
            Err(_) => Some(chunk.chunk),
        };
        if let Some(unused) = unused {
            progress.finished.insert(chunk.key, unused);
        }
    }
}

/// Fills chunks requests wait for with ones already generated.
fn fill_from_finished(mut q_lod: Query<&mut LodBeingGenerated>, mut progress: ResMut<LodGenerationProgress>) {
    fn fill(request: &mut LodRequest, finished: &mut HashMap<LodKey, LodChunk>) {
        match request {
            LodRequest::Single(key) => {
                if let Some(chunk) = finished.remove(key) {
                    *request = LodRequest::Done(*key, Box::new(chunk));
                }
            }
            LodRequest::Multi(children) => children.iter_mut().for_each(|c| fill(c, finished)),
            _ => {}
        }
    }
    if progress.finished.is_empty() {
        return;
    }
    for mut lod_being_generated in &mut q_lod {
        fill(&mut lod_being_generated.0, &mut progress.finished);
    }
}

/// Moves every generated chunk out of an abandoned `request`, into `finished`.
fn harvest_finished(request: LodRequest, finished: &mut HashMap<LodKey, LodChunk>) {
    match request {
        LodRequest::Done(key, chunk) => {
            finished.insert(key, *chunk);
        }
        LodRequest::Multi(children) => {
            for child in *children {
                harvest_finished(child, finished);
            }
        }
        _ => {}
    }
}

/// Requests the LOD for where the player is, each time they enter another chunk.
///
/// If the previous request hasn't finished by then, it's replaced: otherwise every chunk of it
/// would be generated for where the player was, before any for where they are, and requests fall
/// further behind the longer the player keeps moving. The replaced request's chunks that are
/// already generated or on the GPU are reused by the new one (see [`LodGenerationProgress`]).
fn generate_player_lods(
    mut commands: Commands,
    players: Query<&Location, With<LocalPlayer>>,
    mut structures: Query<
        (
            Entity,
            &Structure,
            &Location,
            &GlobalTransform,
            &LodComponent,
            &BiosphereMarker,
            &PlanetTerrainSeed,
            Option<&LastLodRequest>,
            Option<&mut LodBeingGenerated>,
        ),
        (Without<LodStuffTodo>, With<Planet>),
    >,
    biospheres: Res<Registry<Biosphere>>,
    mut needs_generated_chunks: ResMut<NeedGeneratedLodChunks>,
    mut progress: ResMut<LodGenerationProgress>,
) {
    let Ok(player_location) = players.single() else {
        return;
    };

    let render_distance = 4;

    for (
        structure_ent,
        structure,
        structure_location,
        g_trans,
        current_lod,
        biospehre_marker,
        terrain_seed,
        last_request,
        mut being_generated,
    ) in structures.iter_mut()
    {
        // A finished request is about to be applied; replacing it would waste it.
        if being_generated.as_ref().is_some_and(|b| !is_still_working(&b.0)) {
            continue;
        }

        let Structure::Dynamic(ds) = structure else {
            panic!("Planet was a non-dynamic!!!");
        };

        let inv_rotation = Quat::from_affine3a(&g_trans.affine().inverse());
        let rel_coords = inv_rotation.mul_vec3(structure_location.relative_coords_to(player_location));

        let scale = ds.chunk_dimensions();

        let rel_coords = UnboundChunkCoordinate::for_unbound_block_coordinate(ds.relative_coords_to_local_coords(
            rel_coords.x,
            rel_coords.y,
            rel_coords.z,
        ));

        let middle_chunk = UnboundChunkCoordinate::new(
            scale as UnboundCoordinateType / 2,
            scale as UnboundCoordinateType / 2,
            scale as UnboundCoordinateType / 2,
        );

        if last_request.is_some_and(|last| last.0 == rel_coords) {
            continue;
        }

        // Meshing owns this lock for the whole rebuild. Check again next frame instead of stalling gameplay.
        let Ok(lod) = current_lod.0.try_lock() else {
            continue;
        };
        let mut chunks = vec![];
        let request = create_lod_request(
            scale,
            render_distance,
            rel_coords - middle_chunk,
            true,
            Some(&lod),
            &mut chunks,
            structure,
            biospehre_marker.biosphere_name(),
            *terrain_seed,
            structure_ent,
            (BlockCoordinate::new(0, 0, 0), structure.block_dimensions()),
            vec![],
            &biospheres,
        );
        // Remove lock on lod
        drop(lod);
        commands.entity(structure_ent).insert(LastLodRequest(rel_coords));

        if let Some(being_generated) = being_generated.as_mut() {
            // Replace the old request. Nothing of it reached the LOD, so the new one is planned
            // against the same LOD and covers everything it still needs.
            harvest_finished(std::mem::take(&mut being_generated.0), &mut progress.finished);
            needs_generated_chunks.0.retain(|c| c.structure_entity != structure_ent);
            commands.entity(structure_ent).remove::<LodBeingGenerated>();
        }

        // Same lod, don't generate
        if matches!(request, LodRequest::Same) {
            continue;
        }

        debug!("Requesting new lod generation for {structure_ent:?}");

        let lods_todo = LodStuffTodo { chunks, request };

        commands.entity(structure_ent).insert(lods_todo);
    }
}

/// The biome parameters packed in `TerrainData::data`: `temperature << 16 | humidity << 8 | elevation`.
fn biome_parameters(data: u32) -> BiomeParameters {
    BiomeParameters {
        ideal_elevation: (data & 0xFF) as f32,
        ideal_humidity: ((data >> 8) & 0xFF) as f32,
        ideal_temperature: ((data >> 16) & 0xFF) as f32,
    }
}

fn generate_chunk_from_gpu_data(
    needs_generated_chunk: NeedsGeneratedChunk,
    chunk_data: &[TerrainData],
    biosphere_biomes: &Registry<BiosphereBiomesRegistry>,
    biomes: &Registry<Biome>,
    biospheres: &Registry<Biosphere>,
    blocks: &Registry<Block>,
) -> GeneratedLodChunk {
    let mut chunk = LodChunk::default();
    let structure_dimensions = needs_generated_chunk.structure_dimensions;

    let biosphere_unlocalized_name = &needs_generated_chunk.biosphere_unlocalized_name;

    let biosphere_biomes = biosphere_biomes
        .from_id(biosphere_unlocalized_name)
        .unwrap_or_else(|| panic!("Missing biosphere biomes registry entry for {biosphere_unlocalized_name}"));

    let biosphere = biospheres
        .from_id(biosphere_unlocalized_name)
        .unwrap_or_else(|| panic!("Missing biosphere biomes registry entry for {biosphere_unlocalized_name}"));

    let sea_level_block = biosphere.sea_level_block().and_then(|x| blocks.from_id(x));

    for z in 0..CHUNK_DIMENSIONS {
        for y in 0..CHUNK_DIMENSIONS {
            for x in 0..CHUNK_DIMENSIONS {
                let idx = flatten(x as usize, y as usize, z as usize, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE);

                let value = chunk_data[idx];

                let chunk_pos = Vec3::new(
                    needs_generated_chunk.generation_params.chunk_coords.x,
                    needs_generated_chunk.generation_params.chunk_coords.y,
                    needs_generated_chunk.generation_params.chunk_coords.z,
                );

                // TODO: figure out why I need to subtract 1 from the X coordinate here?!?!??!
                let wacky_offset = Vec3::new(-1.0, 0.0, 0.0);
                let block_relative_coord = chunk_pos + Vec3::new(x as f32, y as f32, z as f32) * needs_generated_chunk.scale + wacky_offset;

                let face = Planet::planet_face_relative(block_relative_coord);

                let coords = ChunkBlockCoordinate::new(x as CoordinateType, y as CoordinateType, z as CoordinateType).unwrap();
                if value.depth >= 0 {
                    let ideal_biome = biosphere_biomes.ideal_biome_for(biome_parameters(value.data), biomes);

                    let block_layers = ideal_biome.block_layers();

                    let block = block_layers.block_for_depth(value.depth as u64);

                    chunk.set_block_at(coords, block, face.into());
                } else if let Some((species, part)) = value.tree_part() {
                    let ideal_biome = biosphere_biomes.ideal_biome_for(biome_parameters(value.data), biomes);
                    if let Some(block) = ideal_biome.tree_block(species, part) {
                        chunk.set_block_at(coords, block, face.into());
                    }
                } else if let Some(sea_level_block) = sea_level_block
                    && value.is_water()
                {
                    let sea_level_coordinate = biosphere.sea_level(structure_dimensions) as CoordinateType;

                    let abs_coord = Planet::surface_distance(block_relative_coord) as CoordinateType;

                    // Lakes and rivers above sea level are plain blocks. The sea's surface is
                    // trimmed to sit at sea level.
                    if abs_coord > sea_level_coordinate {
                        chunk.set_block_at(coords, sea_level_block, face.into());
                    } else {
                        let all_faces = Planet::planet_face_relative_multiple(block_relative_coord);

                        let scale_scalar = needs_generated_chunk.scale as CoordinateType;
                        let mut scale = LodBlockSubScale::default();

                        if abs_coord + scale_scalar > sea_level_coordinate {
                            // This prevents z-fighting. Note that this currently doesn't do anything to negative faces, since those
                            // are commented out below, so they will still have z-fighting. Idk how to fix them, so I'll deal with that later.
                            let sea_level_coordinate = sea_level_coordinate + 1;

                            for face in all_faces {
                                let diff = (sea_level_coordinate - abs_coord) as f32;

                                let new_scale = 1.0 - diff / scale_scalar as f32;

                                let taken_away = new_scale * scale_scalar as f32;

                                // Idk why this has the negative faces disabled. It's quite perplexing.
                                match face {
                                    // BlockFace::Left => {
                                    //     scale.scaling_x = new_scale;
                                    //     scale.x_offset = taken_away;
                                    // }
                                    BlockFace::Right => {
                                        scale.scaling_x = new_scale;
                                        scale.x_offset = -taken_away;
                                    }
                                    // BlockFace::Bottom => {
                                    //     scale.scaling_y = new_scale;
                                    //     scale.y_offset = taken_away;
                                    // }
                                    BlockFace::Top => {
                                        scale.scaling_y = new_scale;
                                        scale.y_offset = -taken_away;
                                    }
                                    // BlockFace::Front => {
                                    //     scale.scaling_z = new_scale;
                                    //     scale.z_offset = taken_away;
                                    // }
                                    BlockFace::Back => {
                                        scale.scaling_z = new_scale;
                                        scale.z_offset = -taken_away;
                                    }
                                    _ => {}
                                }
                            }
                        }

                        chunk.set_block_at(coords, sea_level_block, face.into());
                        chunk.set_block_scale_at(coords, scale);
                    }
                }
            }
        }
    }

    GeneratedLodChunk {
        structure_entity: needs_generated_chunk.structure_entity,
        key: needs_generated_chunk.key(),
        steps: needs_generated_chunk.steps,
        chunk,
    }
}

fn is_still_working(lod_requst: &LodRequest) -> bool {
    match lod_requst {
        LodRequest::Same | LodRequest::Empty | LodRequest::Done(..) => false,
        LodRequest::Single(_) => true,
        LodRequest::Multi(c) => c.iter().any(is_still_working),
    }
}

fn propagate_changes(lod_requst: LodRequest, lod: &mut Lod) {
    match lod_requst {
        LodRequest::Single(_) => panic!("Invalid state! LOD changes should always have differing `Single` locations"),
        LodRequest::Multi(c) => {
            if !matches!(lod, Lod::Children(_)) {
                const NONE_LOD: Lod = Lod::None;
                *lod = Lod::Children(Box::new([NONE_LOD; 8]));
            }

            let Lod::Children(children) = lod else {
                unreachable!("Set to children above.")
            };

            for (i, lod_req) in c.into_iter().enumerate() {
                propagate_changes(lod_req, &mut children[i])
            }
        }
        LodRequest::Done(_, lod_chunk) => *lod = Lod::Single(lod_chunk, true),
        LodRequest::Empty => *lod = Lod::None,
        LodRequest::Same => {}
    }
}

fn on_change_being_generated(mut commands: Commands, mut q_changed: Query<(Entity, &mut LodBeingGenerated, &mut LodComponent)>) {
    for (ent, mut lod_being_generated, mut lod) in q_changed.iter_mut() {
        if is_still_working(&lod_being_generated.0) {
            continue;
        }

        let lod_data = Arc::clone(&lod.0);
        let Ok(mut current_lod) = lod_data.try_lock() else {
            // Keep the completed request intact and retry even if it isn't changed next frame.
            continue;
        };

        // Because lods use interior mutability, we have to manually trigger change detection
        lod.set_changed();
        propagate_changes(std::mem::take(&mut lod_being_generated.0), &mut current_lod);

        commands.entity(ent).remove::<LodBeingGenerated>();
    }
}

/// Puts `chunk` in `request` at `steps`, if that's where the request waits for the chunk `key`.
/// Otherwise (the request was replaced by one that doesn't need it there), gives it back.
fn fill_request(request: &mut LodRequest, steps: &[usize], key: LodKey, chunk: LodChunk) -> Result<(), LodChunk> {
    match steps.split_first() {
        None if matches!(request, LodRequest::Single(k) if *k == key) => {
            *request = LodRequest::Done(key, Box::new(chunk));
            Ok(())
        }
        Some((first, rest)) => match request {
            LodRequest::Multi(children) => fill_request(&mut children[*first], rest, key, chunk),
            _ => Err(chunk),
        },
        None => Err(chunk),
    }
}

/// Whether any node of `lod` has been generated but not meshed yet.
pub(crate) fn has_unmeshed_nodes(lod: &Lod) -> bool {
    match lod {
        Lod::None => false,
        Lod::Single(_, dirty) => *dirty,
        Lod::Children(children) => children.iter().any(has_unmeshed_nodes),
    }
}

/// Planet-local boxes (min, max) where the voxel LOD draws terrain: every octree node at or below
/// [`MAX_VOXEL_LOD_SCALE`] whose voxels have all been meshed. The surface patches stay out of
/// these, so they keep drawing an area until the voxels there are ready.
///
/// `chunk_dimensions` and `block_dimensions` are the planet's size in chunks and blocks.
pub(crate) fn voxel_lod_coverage(lod: &Lod, chunk_dimensions: CoordinateType, block_dimensions: CoordinateType) -> Vec<(Vec3, Vec3)> {
    // Child octants, in the order `Lod::Children` stores them (see `create_lod_request`).
    const OCTANTS: [[CoordinateType; 3]; 8] = [
        [0, 0, 0],
        [0, 0, 1],
        [1, 0, 1],
        [1, 0, 0],
        [0, 1, 0],
        [0, 1, 1],
        [1, 1, 1],
        [1, 1, 0],
    ];

    /// Whether every voxel LOD node under `lod` has been generated and meshed.
    fn meshed(lod: &Lod) -> bool {
        match lod {
            // Not generated yet (nodes this small are always generated eventually).
            Lod::None => false,
            Lod::Single(_, dirty) => !dirty,
            Lod::Children(children) => children.iter().all(meshed),
        }
    }

    fn visit(lod: &Lod, scale: CoordinateType, min: [CoordinateType; 3], half_planet: f32, out: &mut Vec<(Vec3, Vec3)>) {
        if scale <= MAX_VOXEL_LOD_SCALE {
            if !meshed(lod) {
                return;
            }
            let size = (scale * CHUNK_DIMENSIONS) as f32;
            let min = Vec3::new(min[0] as f32, min[1] as f32, min[2] as f32) - half_planet;
            out.push((min, min + size));
            return;
        }
        if let Lod::Children(children) = lod {
            let half = scale * CHUNK_DIMENSIONS / 2;
            for (child, octant) in children.iter().zip(OCTANTS) {
                let child_min = [0, 1, 2].map(|k| min[k] + octant[k] * half);
                visit(child, scale / 2, child_min, half_planet, out);
            }
        }
    }

    let mut out = vec![];
    visit(lod, chunk_dimensions, [0, 0, 0], block_dimensions as f32 / 2.0, &mut out);
    out
}

fn on_add_planet(mut commands: Commands, q_planets: Query<Entity, Added<Planet>>) {
    for ent in &q_planets {
        commands.entity(ent).insert(LodComponent(Arc::new(Mutex::new(Lod::None))));
    }
}

fn reset_lod_generation(mut commands: Commands) {
    commands.remove_resource::<ChunkGenerationTimer>();
    commands.insert_resource(GeneratingLodBlocks::default());
    commands.insert_resource(NeedGeneratedLodChunks::default());
    commands.insert_resource(LodGenerationProgress::default());
    commands.insert_resource(GeneratingLodChunks::default());
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            on_add_planet,
            (
                generate_player_lods,
                flag_for_generation,
                send_chunks_to_gpu,
                read_gpu_data.run_if(resource_exists::<ChunkGenerationTimer>),
                poll_generated_blocks,
                fill_from_finished,
                on_change_being_generated,
            )
                .run_if(resource_exists::<AppComputeWorker<BiosphereShaderWorker>>)
                .chain(),
        )
            .before(BevyEasyComputeSet::ExtractPipelines)
            .chain()
            .run_if(in_state(GameState::Playing).or_else(in_state(GameState::LoadingWorld))),
    )
    .init_resource::<GeneratingLodBlocks>()
    .init_resource::<NeedGeneratedLodChunks>()
    .init_resource::<LodGenerationProgress>()
    .init_resource::<GeneratingLodChunks>()
    .init_resource::<LodMapSlots>()
    .add_systems(OnExit(GameState::Playing), reset_lod_generation);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmos_core::structure::{dynamic_structure::DynamicStructure, planet::generation::{biome::BiomeRange, block_layers::BlockLayers}};

    fn test_key(n: u32) -> LodKey {
        LodKey {
            structure: Entity::PLACEHOLDER,
            corner: [n, 0, 0],
            scale: 1.0f32.to_bits(),
        }
    }

    #[test]
    fn chunks_only_fill_the_request_slot_waiting_for_them() {
        let mut request = LodRequest::Multi(Box::new(std::array::from_fn(|i| LodRequest::Single(test_key(i as u32)))));
        // Right slot, wrong chunk: given back.
        assert!(fill_request(&mut request, &[2], test_key(5), LodChunk::default()).is_err());
        // A slot that doesn't exist in this request: given back.
        assert!(fill_request(&mut request, &[2, 1], test_key(2), LodChunk::default()).is_err());
        assert!(fill_request(&mut request, &[2], test_key(2), LodChunk::default()).is_ok());
        let LodRequest::Multi(children) = &request else { unreachable!() };
        assert!(matches!(children[2], LodRequest::Done(k, _) if k == test_key(2)));
        assert!(is_still_working(&request));
    }

    #[test]
    fn a_replaced_requests_chunks_fill_the_next_one() {
        let mut app = App::new();
        app.init_resource::<LodGenerationProgress>().add_systems(Update, fill_from_finished);

        // The old request had generated chunk 1 when it was replaced.
        let mut finished = HashMap::default();
        let old = LodRequest::Multi(Box::new(std::array::from_fn(|i| {
            if i == 1 {
                LodRequest::Done(test_key(1), Box::default())
            } else {
                LodRequest::Single(test_key(i as u32))
            }
        })));
        harvest_finished(old, &mut finished);
        assert_eq!(finished.len(), 1);
        app.world_mut().resource_mut::<LodGenerationProgress>().finished = finished;

        // The new request needs chunk 1 somewhere else in its tree.
        let new = LodRequest::Multi(Box::new(std::array::from_fn(|i| {
            if i == 6 {
                LodRequest::Single(test_key(1))
            } else {
                LodRequest::Same
            }
        })));
        let planet = app.world_mut().spawn(LodBeingGenerated(new)).id();
        app.update();

        let request = &app.world().get::<LodBeingGenerated>(planet).unwrap().0;
        assert!(!is_still_working(request), "the reused chunk completes the request");
        assert!(app.world().resource::<LodGenerationProgress>().finished.is_empty());
    }

    #[test]
    fn completed_generation_retries_after_meshing_releases_the_lod() {
        let mut app = App::new();
        app.add_systems(Update, on_change_being_generated);
        let lod = Arc::new(Mutex::new(Lod::None));
        let entity = app
            .world_mut()
            .spawn((LodComponent(lod.clone()), LodBeingGenerated(LodRequest::Done(test_key(0), Box::default()))))
            .id();

        let guard = lod.lock().unwrap();
        // Both frames must complete without acquiring the mesher's lock or consuming the request.
        app.update();
        app.update();
        assert!(matches!(
            app.world().get::<LodBeingGenerated>(entity).unwrap().0,
            LodRequest::Done(..)
        ));
        assert!(matches!(*guard, Lod::None));
        drop(guard);

        app.update();
        assert!(app.world().get::<LodBeingGenerated>(entity).is_none());
        assert!(matches!(*lod.lock().unwrap(), Lod::Single(_, true)));
    }

    #[test]
    fn player_lod_request_defers_without_caching_a_busy_lod() {
        let mut app = App::new();
        let mut biospheres = Registry::new("cosmos:biosphere");
        biospheres.register(Biosphere::new("test:planet", 0.5, None));
        app.insert_resource(biospheres)
            .init_resource::<NeedGeneratedLodChunks>()
            .init_resource::<LodGenerationProgress>()
            .add_systems(Update, generate_player_lods);
        app.world_mut().spawn((LocalPlayer, Location::ZERO));
        let lod = Arc::new(Mutex::new(Lod::None));
        let planet = app
            .world_mut()
            .spawn((
                Planet::new(300.0),
                Structure::Dynamic(DynamicStructure::new(2)),
                Location::ZERO,
                GlobalTransform::IDENTITY,
                LodComponent(lod.clone()),
                BiosphereMarker::new("test:planet"),
                PlanetTerrainSeed::new(42),
            ))
            .id();

        let guard = lod.lock().unwrap();
        app.update();
        assert!(app.world().get::<LastLodRequest>(planet).is_none());
        assert!(app.world().get::<LodStuffTodo>(planet).is_none());
        drop(guard);

        app.update();
        assert!(app.world().get::<LastLodRequest>(planet).is_some());
        assert_eq!(app.world().get::<LodStuffTodo>(planet).unwrap().chunks.len(), 8);
    }

    #[test]
    fn moving_on_replaces_an_unfinished_request() {
        let mut app = App::new();
        let mut biospheres = Registry::new("cosmos:biosphere");
        biospheres.register(Biosphere::new("test:planet", 0.5, None));
        app.insert_resource(biospheres)
            .init_resource::<NeedGeneratedLodChunks>()
            .init_resource::<LodGenerationProgress>()
            .add_systems(Update, generate_player_lods);
        app.world_mut().spawn((LocalPlayer, Location::ZERO));
        let planet = app
            .world_mut()
            .spawn((
                Planet::new(300.0),
                Structure::Dynamic(DynamicStructure::new(2)),
                Location::ZERO,
                GlobalTransform::IDENTITY,
                LodComponent(Arc::new(Mutex::new(Lod::None))),
                BiosphereMarker::new("test:planet"),
                PlanetTerrainSeed::new(42),
                // Requested from somewhere else, with one chunk generated and one still waiting.
                LastLodRequest(UnboundChunkCoordinate::new(99, 99, 99)),
                LodBeingGenerated(LodRequest::Multi(Box::new(std::array::from_fn(|i| match i {
                    0 => LodRequest::Done(test_key(0), Box::default()),
                    1 => LodRequest::Single(test_key(1)),
                    _ => LodRequest::Same,
                })))),
            ))
            .id();
        // A queued chunk of the old request.
        let queued = NeedsGeneratedChunk {
            steps: vec![1],
            scale: 1.0,
            structure_entity: planet,
            structure_dimensions: 64,
            generation_params: GenerationParams::default(),
            biosphere_unlocalized_name: "test:planet".into(),
        };
        app.world_mut().resource_mut::<NeedGeneratedLodChunks>().0.push(queued);

        app.update();

        assert!(app.world().get::<LodBeingGenerated>(planet).is_none());
        assert_eq!(app.world().get::<LodStuffTodo>(planet).unwrap().chunks.len(), 8);
        assert!(app.world().resource::<NeedGeneratedLodChunks>().0.is_empty());
        // The generated chunk is kept for reuse.
        assert!(app.world().resource::<LodGenerationProgress>().finished.contains_key(&test_key(0)));
    }

    #[test]
    fn gpu_conversion_preserves_block_layers_and_sea_level_scaling() {
        let mut blocks = Registry::new("cosmos:block");
        for name in ["cosmos:air", "test:surface", "test:stone", "test:water"] {
            blocks.register(Block::new(&[], 0, name.into(), 0.0, 0.0, 0.0, vec![], vec![], None, false));
        }
        let layers = BlockLayers::new()
            .add_fixed_layer("test:surface", &blocks, 0)
            .unwrap()
            .add_fixed_layer("test:stone", &blocks, 4)
            .unwrap();
        let mut biomes = Registry::new("cosmos:biome");
        biomes.register(Biome::new("test:biome", layers));
        let mut planet_biomes = BiosphereBiomesRegistry::new("test:planet");
        planet_biomes.register(
            biomes.from_numeric_id(0),
            BiomeParameters {
                ideal_elevation: 50.0,
                ideal_humidity: 50.0,
                ideal_temperature: 50.0,
            },
            BiomeRange::ANY,
        );
        planet_biomes.construct_lookup_table();
        let mut biosphere_biomes = Registry::new("cosmos:biosphere_biomes");
        biosphere_biomes.register(planet_biomes);
        let mut biospheres = Registry::new("cosmos:biosphere");
        biospheres.register(Biosphere::new("test:planet", 0.5, Some("test:water".into())));
        let mut values = vec![TerrainData { depth: -1, data: 0 }; CHUNK_DIMENSIONS_USIZE.pow(3)];
        values[0] = TerrainData {
            depth: -1,
            data: TerrainData::WATER_FLAG,
        };
        values[1] = TerrainData { depth: 0, data: 0 };
        values[2] = TerrainData { depth: 5, data: 0 };

        let result = generate_chunk_from_gpu_data(
            NeedsGeneratedChunk {
                steps: vec![1, 3],
                scale: 4.0,
                structure_entity: Entity::PLACEHOLDER,
                structure_dimensions: 128,
                generation_params: GenerationParams {
                    chunk_coords: Vec4::new(0.0, 30.0, 0.0, 0.0),
                    ..default()
                },
                biosphere_unlocalized_name: "test:planet".into(),
            },
            &values,
            &biosphere_biomes,
            &biomes,
            &biospheres,
            &blocks,
        );

        assert_eq!(result.structure_entity, Entity::PLACEHOLDER);
        assert_eq!(result.steps, vec![1, 3]);
        assert_eq!(result.chunk.block_at(ChunkBlockCoordinate::new(1, 0, 0).unwrap()), 1);
        assert_eq!(result.chunk.block_at(ChunkBlockCoordinate::new(2, 0, 0).unwrap()), 2);
        assert_eq!(result.chunk.block_at(ChunkBlockCoordinate::new(0, 1, 0).unwrap()), 0);
        let water = ChunkBlockCoordinate::new(0, 0, 0).unwrap();
        assert_eq!(result.chunk.block_at(water), 3);
        let scaling = result.chunk.block_scale(water);
        assert_eq!(scaling.scaling_y, 0.25);
        assert_eq!(scaling.y_offset, -1.0);
    }

    #[test]
    fn voxel_coverage_only_includes_nodes_at_or_below_the_voxel_cap() {
        const NONE_LOD: Lod = Lod::None;
        let meshed = || Lod::Single(Box::new(LodChunk::new()), false);
        // A 64-chunk planet (2048 blocks): root scale 64 -> 32 -> 16 -> 8.
        // Split the root, its child 6 (+x +y +z), and that child's child 0.
        let mut scale_8: [Lod; 8] = std::array::from_fn(|_| meshed());
        let mut scale_16 = [NONE_LOD; 8];
        scale_16[0] = Lod::Children(Box::new(std::mem::replace(&mut scale_8, std::array::from_fn(|_| meshed()))));
        let mut scale_32 = [NONE_LOD; 8];
        scale_32[6] = Lod::Children(Box::new(scale_16));
        let root = Lod::Children(Box::new(scale_32));

        let coverage = voxel_lod_coverage(&root, 64, 2048);
        assert_eq!(coverage.len(), 8);
        // Child 6 of the root starts at block (1024, 1024, 1024); its child 0 too. Scale-8 nodes are 256 blocks.
        let min = coverage.iter().fold(Vec3::splat(f32::MAX), |m, (a, _)| m.min(*a));
        let max = coverage.iter().fold(Vec3::splat(f32::MIN), |m, (_, b)| m.max(*b));
        assert_eq!(min, Vec3::splat(0.0));
        assert_eq!(max, Vec3::splat(512.0));
        assert!(coverage.iter().all(|(a, b)| *b - *a == Vec3::splat(256.0)));

        // Nodes that still need meshing don't count yet.
        let Lod::Children(mut root_children) = root else { unreachable!() };
        let Lod::Children(scale_32_children) = &mut root_children[6] else {
            unreachable!()
        };
        let Lod::Children(scale_16_children) = &mut scale_32_children[0] else {
            unreachable!()
        };
        scale_16_children[3] = Lod::Single(Box::new(LodChunk::new()), true);
        scale_16_children[5] = NONE_LOD;
        assert_eq!(voxel_lod_coverage(&Lod::Children(root_children), 64, 2048).len(), 6);
    }

    #[test]
    fn far_nodes_beyond_the_voxel_cap_are_left_empty() {
        let structure = Structure::Dynamic(DynamicStructure::new(64));
        let mut chunks = vec![];
        // Player at the planet's center chunk: everything far away above scale 8 must not generate.
        let request = create_lod_request(
            64,
            4,
            UnboundChunkCoordinate::new(100, 100, 100),
            true,
            None,
            &mut chunks,
            &structure,
            "cosmos:grass",
            PlanetTerrainSeed::new(1),
            Entity::PLACEHOLDER,
            (BlockCoordinate::new(0, 0, 0), structure.block_dimensions()),
            vec![],
            &Registry::<Biosphere>::new("cosmos:biosphere"),
        );
        assert!(chunks.is_empty(), "no GPU work for nodes beyond the voxel cap");
        match request {
            // Nothing changes anywhere, so the whole request collapses to `Same`.
            LodRequest::Same => {}
            LodRequest::Multi(children) => assert!(children.iter().all(|c| matches!(c, LodRequest::Same))),
            other => panic!("unexpected request {other:?}"),
        }
    }
}
