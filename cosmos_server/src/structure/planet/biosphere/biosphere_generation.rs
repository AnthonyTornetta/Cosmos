//! Responsible for the default generation of biospheres.

use crate::{init::init_world::ServerSeed, structure::planet::biosphere::biome::GenerateChunkFeaturesMessage};
use bevy::{platform::collections::HashSet, prelude::*, render::renderer::RenderQueue};
use bevy_app_compute::prelude::*;
use cosmos_core::{
    block::{Block, block_events::BlockMessagesSet},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::{
        ChunkInitMessage, Structure, StructureTypeSet,
        block_storage::BlockStorer,
        chunk::{CHUNK_DIMENSIONS, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONSF, Chunk},
        coordinates::{ChunkBlockCoordinate, CoordinateType},
        loading::StructureLoadingSet,
        planet::{
            Planet,
            generation::{
                biome::{Biome, BiosphereBiomesRegistry, Decoration, unpack_biome},
                planet_map::{self, PlanetMap, gpu::PlanetMapSlots},
                terrain_generation::{
                    BiosphereShaderWorker, ChunkData, ChunkDataSlice, GenerationParams, GpuPermutationTable, N_CHUNKS, PlanetTerrainSeed,
                    TerrainData, U32Vec4, add_terrain_compute_worker,
                },
            },
        },
    },
    utils::array_utils::{flatten, flatten_4d},
};
use std::time::Instant;

use super::{Biosphere, BiosphereMarkerComponent, TGenerateChunkMessage};

#[derive(Debug)]
pub(crate) struct NeedGeneratedChunk {
    chunk: Chunk,
    structure_entity: Entity,
    chunk_pos: Vec3,
    generation_params: GenerationParams,
    biosphere_type: &'static str,
}

#[derive(Resource, Debug, Default)]
pub(crate) struct NeedGeneratedChunks(Vec<NeedGeneratedChunk>);

#[derive(Resource, Debug, Default)]
pub(crate) struct GeneratingChunks(Vec<NeedGeneratedChunk>);

#[derive(Resource, Default)]
pub(crate) struct SentToGpuTime(Option<Instant>);

#[derive(Message)]
pub(crate) struct DoneGeneratingChunkMessage {
    needs_generated_chunk: Option<NeedGeneratedChunk>,
    chunk_data_slice: ChunkDataSlice,
}

fn read_gpu_data(
    worker: ResMut<AppComputeWorker<BiosphereShaderWorker>>,
    mut ev_writer: MessageWriter<DoneGeneratingChunkMessage>,
    mut currently_generating_chunks: ResMut<GeneratingChunks>,
    mut chunk_data: ResMut<ChunkData>,

    sent_to_gpu_time: Res<SentToGpuTime>,
) {
    if !worker.ready() {
        return;
    }

    let chunk_count = currently_generating_chunks.0.len();
    let elapsed_ms = sent_to_gpu_time
        .0
        .map(|started| started.elapsed().as_secs_f64() * 1000.0)
        .unwrap_or_default();
    info!(
        "GPU DONE - {chunk_count} chunks in {elapsed_ms:.1}ms ({:.1}ms/chunk)",
        elapsed_ms / chunk_count.max(1) as f64
    );

    let v: Vec<TerrainData> = worker.try_read_vec("values").expect("Failed to read chunk generation values!");
    *chunk_data = ChunkData::new(v);

    for (w, needs_generated_chunk) in std::mem::take(&mut currently_generating_chunks.0).into_iter().enumerate() {
        let chunk_data_slice = ChunkDataSlice {
            start: flatten_4d(0, 0, 0, w, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE),
            end: flatten_4d(
                0,
                0,
                0,
                w + 1,
                CHUNK_DIMENSIONS_USIZE,
                CHUNK_DIMENSIONS_USIZE,
                CHUNK_DIMENSIONS_USIZE,
            ),
        };

        ev_writer.write(DoneGeneratingChunkMessage {
            chunk_data_slice,
            needs_generated_chunk: Some(needs_generated_chunk),
        });
    }
}

pub(crate) fn generate_chunks_from_gpu_data<T: BiosphereMarkerComponent>(
    mut ev_reader: MessageMutator<DoneGeneratingChunkMessage>,
    chunk_data: Res<ChunkData>,
    biosphere_biomes: Res<Registry<BiosphereBiomesRegistry>>,
    biospheres: Res<Registry<Biosphere>>,
    mut ev_writer: MessageWriter<GenerateChunkFeaturesMessage>,
    mut q_structure: Query<&mut Structure>,
    biome_registry: Res<Registry<Biome>>,
    blocks: Res<Registry<Block>>,
) {
    for ev in ev_reader.read() {
        let Some(needs_generated_chunk) = &mut ev.needs_generated_chunk else {
            continue;
        };

        let biosphere_unlocalized_name = T::unlocalized_name();

        if needs_generated_chunk.biosphere_type != biosphere_unlocalized_name {
            continue;
        }

        let chunk_data = chunk_data.data_slice(ev.chunk_data_slice);

        let mut needs_generated_chunk = std::mem::take(&mut ev.needs_generated_chunk).expect("Verified to be Some above.");

        let Ok(mut structure) = q_structure.get_mut(needs_generated_chunk.structure_entity) else {
            continue;
        };

        // let mut biome_ids = Box::new([0u16; CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE]);
        let mut included_biomes = HashSet::new();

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

                    if value.depth >= 0 {
                        let (params, patch) = unpack_biome(value.data);
                        let ideal_biome = biosphere_biomes.ideal_biome_for(params, patch, &biome_registry);

                        let biome_id = ideal_biome.id();
                        // biome_ids[idx] = biome_id;
                        included_biomes.insert(biome_id);

                        let block_layers = ideal_biome.block_layers();

                        let block = block_layers.block_for_depth(value.depth as u64);

                        let block_relative_coord = needs_generated_chunk.chunk_pos + Vec3::new(x as f32, y as f32, z as f32);

                        let face = Planet::planet_face_relative(block_relative_coord);

                        needs_generated_chunk.chunk.set_block_at(
                            ChunkBlockCoordinate::new(x as CoordinateType, y as CoordinateType, z as CoordinateType).unwrap(),
                            block,
                            face.into(),
                        );
                    } else if let Some((species, part)) = value.tree_part() {
                        let (params, patch) = unpack_biome(value.data);
                        let ideal_biome = biosphere_biomes.ideal_biome_for(params, patch, &biome_registry);
                        if let Some(block) = ideal_biome.tree_block(species, part) {
                            included_biomes.insert(ideal_biome.id());
                            let block_relative_coord = needs_generated_chunk.chunk_pos + Vec3::new(x as f32, y as f32, z as f32);
                            let face = Planet::planet_face_relative(block_relative_coord);
                            needs_generated_chunk.chunk.set_block_at(
                                ChunkBlockCoordinate::new(x as CoordinateType, y as CoordinateType, z as CoordinateType).unwrap(),
                                block,
                                face.into(),
                            );
                        }
                    } else if let Some(sea_level_block) = sea_level_block
                        && value.is_water()
                    {
                        let block_relative_coord = needs_generated_chunk.chunk_pos + Vec3::new(x as f32, y as f32, z as f32);
                        let face = Planet::planet_face_relative(block_relative_coord);

                        needs_generated_chunk.chunk.set_block_at(
                            ChunkBlockCoordinate::new(x as CoordinateType, y as CoordinateType, z as CoordinateType).unwrap(),
                            sea_level_block,
                            face.into(),
                        );
                    }
                }
            }
        }

        decorate(
            &mut needs_generated_chunk.chunk,
            needs_generated_chunk.chunk_pos,
            chunk_data,
            biosphere_biomes,
            &biome_registry,
        );

        ev_writer.write(GenerateChunkFeaturesMessage {
            included_biomes,
            // biome_ids,
            chunk: needs_generated_chunk.chunk.chunk_coordinates(),
            structure_entity: needs_generated_chunk.structure_entity,
        });

        structure.set_chunk(needs_generated_chunk.chunk);
    }
}

/// A random number in [0, 1) for block `coords` (planet-relative), number `k` of those it needs.
fn block_random(coords: [i64; 3], k: u64) -> f32 {
    // SplitMix64 of the coordinates.
    let mut x = (coords[0] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (coords[1] as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (coords[2] as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
        ^ k.wrapping_mul(0x27D4_EB2F_1656_67C5);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Scatters each biome's decorations on a newly generated chunk's ground: on (or in place of) top
/// blocks with air above them in the same chunk. Which go where only depends on the blocks'
/// coordinates.
fn decorate(
    chunk: &mut Chunk,
    chunk_pos: Vec3,
    chunk_data: &[TerrainData],
    biosphere_biomes: &BiosphereBiomesRegistry,
    biomes: &Registry<Biome>,
) {
    let in_chunk = |c: [i64; 3]| -> Option<ChunkBlockCoordinate> {
        let range = 0..CHUNK_DIMENSIONS as i64;
        (range.contains(&c[0]) && range.contains(&c[1]) && range.contains(&c[2]))
            .then(|| ChunkBlockCoordinate::new(c[0] as CoordinateType, c[1] as CoordinateType, c[2] as CoordinateType).unwrap())
    };

    for z in 0..CHUNK_DIMENSIONS_USIZE {
        for y in 0..CHUNK_DIMENSIONS_USIZE {
            for x in 0..CHUNK_DIMENSIONS_USIZE {
                let value = chunk_data[flatten(x, y, z, CHUNK_DIMENSIONS_USIZE, CHUNK_DIMENSIONS_USIZE)];
                if value.depth != 0 {
                    continue;
                }

                let local = [x as i64, y as i64, z as i64];
                let world = (chunk_pos + Vec3::new(x as f32, y as f32, z as f32)).round();
                let world = [world.x as i64, world.y as i64, world.z as i64];
                let face = Planet::planet_face_relative(chunk_pos + Vec3::new(x as f32, y as f32, z as f32));
                let up = face.direction().to_coordinates();
                let up = [up.x, up.y, up.z];
                let step = |from: [i64; 3], by: [i64; 3]| [from[0] + by[0], from[1] + by[1], from[2] + by[2]];

                let Some(above) = in_chunk(step(local, up)) else {
                    continue;
                };
                if chunk.has_block_at(above) {
                    continue;
                }

                let (params, patch) = unpack_biome(value.data);
                let biome = biosphere_biomes.ideal_biome_for(params, patch, biomes);
                let Some(decoration) = biome.decoration(block_random(world, 0)) else {
                    continue;
                };

                let ground = in_chunk(local).expect("Inside the chunk");
                match decoration {
                    Decoration::Plant(block) => chunk.set_block_at(above, block, face.into()),
                    Decoration::Ground(block) => chunk.set_block_at(ground, block, face.into()),
                    Decoration::Boulder(block) => {
                        chunk.set_block_at(above, block, face.into());
                        // A block or two more: on top, and to one side.
                        let sides: Vec<[i64; 3]> = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]
                            .into_iter()
                            .filter(|d| d[0] * up[0] + d[1] * up[1] + d[2] * up[2] == 0)
                            .collect();
                        let side = sides[(block_random(world, 1) * sides.len() as f32) as usize % sides.len()];
                        let extra = [step(step(local, up), up), step(step(local, up), side)];
                        for (k, coords) in extra.into_iter().enumerate() {
                            if block_random(world, 2 + k as u64) < 0.5
                                && let Some(coords) = in_chunk(coords)
                                && !chunk.has_block_at(coords)
                            {
                                chunk.set_block_at(coords, block, face.into());
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Sends the chunk init event once it receives the generate chunk features event.
///
/// This is because during this set, the chunk features should be being generated,
/// so by the end of this set the chunk is ready to go.
fn send_chunk_init_event(
    mut chunk_init_event_writer: MessageWriter<ChunkInitMessage>,
    mut ev_reader: MessageReader<GenerateChunkFeaturesMessage>,
) {
    for generate_chunk_features_event_reader in ev_reader.read() {
        chunk_init_event_writer.write(ChunkInitMessage {
            coords: generate_chunk_features_event_reader.chunk,
            serialized_block_data: None,
            structure_entity: generate_chunk_features_event_reader.structure_entity,
        });
    }
}

#[derive(Resource, Default)]
/// Which planets' maps are in the generation worker's map buffers.
struct WorkerMapSlots(PlanetMapSlots);

fn send_chunks_to_gpu(
    mut currently_generating_chunks: ResMut<GeneratingChunks>,
    mut needs_generated_chunks: ResMut<NeedGeneratedChunks>,
    mut worker: ResMut<AppComputeWorker<BiosphereShaderWorker>>,
    mut sent_to_gpu_time: ResMut<SentToGpuTime>,
    mut map_slots: ResMut<WorkerMapSlots>,
    q_maps: Query<&PlanetMap>,
    render_queue: Res<RenderQueue>,
) {
    if !currently_generating_chunks.0.is_empty() {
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

            currently_generating_chunks.0.push(doing);
        }

        // Put them back in the same order, so they're the next to come off the end.
        needs_generated_chunks.0.extend(waiting.into_iter().rev());

        if chunk_count == 0 {
            return;
        }

        // let vals: Vec<TerrainData> = vec![TerrainData::zeroed(); DIMS]; // Useless, but nice for debugging (and line below)
        // worker.write_slice("values", &vals);

        worker.write("params", &todo);
        worker.write("chunk_count", &chunk_count);

        worker.execute();

        sent_to_gpu_time.0 = Some(Instant::now());
    }
}

/// Calls generate_face_chunk, generate_edge_chunk, and generate_corner_chunk to generate the chunks of a planet.
pub(crate) fn generate_planet<T: BiosphereMarkerComponent, E: TGenerateChunkMessage>(
    mut query: Query<(&mut Structure, &PlanetTerrainSeed)>,
    mut events: MessageReader<E>,
    biosphere_registry: Res<Registry<Biosphere>>,

    mut needs_generated_chunks: ResMut<NeedGeneratedChunks>,
) {
    let unlocalized_name = T::unlocalized_name();

    let chunks = events
        .read()
        .filter_map(|ev| {
            let structure_entity = ev.get_structure_entity();
            let coords = ev.get_chunk_coordinates();

            if let Ok((mut structure, _)) = query.get_mut(structure_entity) {
                let Structure::Dynamic(planet) = structure.as_mut() else {
                    panic!("A planet must be dynamic!");
                };
                Some((structure_entity, planet.take_or_create_chunk_for_loading(coords)))
            } else {
                None
            }
        })
        .collect::<Vec<(Entity, Chunk)>>();

    if chunks.is_empty() {
        return;
    }

    let Some(registered_biosphere) = biosphere_registry.from_id(T::unlocalized_name()) else {
        return;
    };

    needs_generated_chunks
        .0
        .extend(chunks.into_iter().flat_map(|(structure_entity, chunk)| {
            let Ok((structure, terrain_seed)) = query.get(structure_entity) else {
                return None;
            };

            let Structure::Dynamic(planet) = structure else {
                panic!("A planet must be dynamic!");
            };

            let s_dimensions = planet.block_dimensions();
            // This should be negative-most position of chunk, but chunk_relative_position returns the middle coordinate.
            let chunk_rel_pos = planet.chunk_relative_position(chunk.chunk_coordinates()) - Vec3::splat(CHUNK_DIMENSIONSF / 2.0);

            Some(NeedGeneratedChunk {
                chunk,
                chunk_pos: chunk_rel_pos,
                structure_entity,
                generation_params: GenerationParams {
                    chunk_coords: Vec4::new(chunk_rel_pos.x, chunk_rel_pos.y, chunk_rel_pos.z, 0.0),
                    scale: Vec4::splat(1.0),
                    sea_level: Vec4::splat(registered_biosphere.sea_level(s_dimensions) as f32),
                    terrain_seed: terrain_seed.as_gpu_value(),
                    biosphere_id: U32Vec4::splat(registered_biosphere.id() as u32),
                    // Filled in when the chunk is sent to the GPU.
                    map: U32Vec4::default(),
                },
                biosphere_type: unlocalized_name,
            })
        }));
}

fn set_permutation_table(perm_table: Res<GpuPermutationTable>, mut worker: ResMut<AppComputeWorker<BiosphereShaderWorker>>) {
    worker.write_slice("permutation_table", &perm_table.0);
}

/// https://github.com/Mapet13/opensimplex_noise_rust/blob/master/src/lib.rs#L54
fn generate_perm_table(seed: u64) -> GpuPermutationTable {
    let mut perm = [0; GpuPermutationTable::TALBE_SIZE];

    let mut source: Vec<i64> = (0..GpuPermutationTable::TALBE_SIZE).map(|x| x as i64).collect();

    let mut state = seed;
    for i in (0..GpuPermutationTable::TALBE_SIZE).rev() {
        // SplitMix64 gives the Fisher-Yates shuffle a fresh, well-distributed
        // value each iteration while remaining deterministic for the world seed.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut random = state;
        random = (random ^ (random >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        random = (random ^ (random >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        random ^= random >> 31;

        let r = (random % (i as u64 + 1)) as usize;
        perm[i] = source[r];
        source[r] = source[i];
    }

    GpuPermutationTable(
        perm.into_iter()
            .array_chunks::<4>()
            // Unfortunately must truncate the i64 to u32 to play nice with the gpu
            .map(|[x, y, z, w]| U32Vec4::new(x as u32, y as u32, z as u32, w as u32))
            .collect(),
    )
}

fn setup_permutation_table(seed: Res<ServerSeed>, mut commands: Commands) {
    let permutation_table = generate_perm_table(seed.as_u64());

    commands.insert_resource(permutation_table);
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Stages a biosphere must go through to generate a chunk
pub enum BiosphereGenerationSet {
    /// The biosphere should flag the chunks they want generated by adding them to the [`NeedGeneratedChunks`] resource.
    FlagChunksNeedGenerated,
    /// Chunks that are ready to be populated with blocks are now sent and can be read via the MessageReader for [`DoneGeneratingChunkMessage`].
    GenerateChunks,
    /// Called after the [`BiosphereGenerationSet::GenerateChunks`] set. This should be used for things like trees.
    GenerateChunkFeatures,

    /// Chunk generation requests are sent to the GPU when it is available for new generations. This is handled for all biospheres
    /// automatically that put their chunk requests in [`NeedGeneratedChunks`]
    ///
    /// Note that this runs in [`Update`] instead of the normal [`FixedUpdate`]
    GpuInteraction,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        FixedUpdate,
        (
            BiosphereGenerationSet::FlagChunksNeedGenerated,
            BiosphereGenerationSet::GenerateChunks,
            BiosphereGenerationSet::GenerateChunkFeatures,
        )
            .before(StructureLoadingSet::CreateChunkEntities)
            .before(BlockMessagesSet::PreProcessMessages)
            .in_set(StructureTypeSet::Planet)
            .run_if(in_state(GameState::Playing))
            .chain(),
    )
    .configure_sets(
        Update,
        BiosphereGenerationSet::GpuInteraction
            .in_set(StructureTypeSet::Planet)
            .run_if(in_state(GameState::Playing)),
    )
    .add_plugins(AppComputeWorkerPlugin::<BiosphereShaderWorker>::default())
    .add_systems(OnEnter(GameState::PreLoading), setup_permutation_table)
    .add_systems(OnExit(GameState::PostLoading), add_terrain_compute_worker)
    .add_systems(OnEnter(GameState::Playing), set_permutation_table)
    .add_systems(
        Update,
        (send_chunks_to_gpu, read_gpu_data)
            .in_set(BiosphereGenerationSet::GpuInteraction)
            .before(BevyEasyComputeSet::ExtractPipelines)
            .chain(),
    )
    .add_systems(
        FixedUpdate,
        send_chunk_init_event.in_set(BiosphereGenerationSet::GenerateChunkFeatures),
    )
    .init_resource::<NeedGeneratedChunks>()
    .init_resource::<GeneratingChunks>()
    .init_resource::<ChunkData>()
    .init_resource::<SentToGpuTime>()
    .init_resource::<WorkerMapSlots>()
    .add_message::<DoneGeneratingChunkMessage>();
}
