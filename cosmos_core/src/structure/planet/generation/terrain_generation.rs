//! This whole file should be defined in both the client/server at some point.
//!
//! Or maybe parts of it? Not sure yet

// I think there's a bug in something causing a bunch of unused `check` function errors in this
// file. Probably one of the derives.
#![allow(dead_code)]

use std::mem::size_of;

use super::{
    biome::{TreePart, TreeSpecies},
    planet_map,
};
use crate::structure::chunk::CHUNK_DIMENSIONS_USIZE;
use bevy::prelude::*;
use bevy_app_compute::prelude::*;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// If you change this, make sure to modify the '@workgroup_size' value in the shader aswell.
/// TODO: Make these not defined in core
pub const WORKGROUP_SIZE: u32 = 256;
/// Number of chunks generated per GPU call. TODO: Make this defined in both server/client exclusively so they can both configure
/// their optimal values.
pub const N_CHUNKS: u32 = 32;
/// The dimensions of the values array. This should also be
pub const DIMS: usize = CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE * CHUNK_DIMENSIONS_USIZE * N_CHUNKS as usize;
/// Number of surface lattice nodes along each side of one face of a chunk's lattice.
///
/// Must match `LATTICE_SIZE` in `assets/cosmos/shaders/biosphere/surface_lattice.wesl`.
pub const SURFACE_LATTICE_SIZE: usize = 72;
/// Number of surface lattice nodes reserved for all chunks generated in one GPU call (6 faces per chunk).
pub const SURFACE_LATTICE_DIMS: usize = SURFACE_LATTICE_SIZE * SURFACE_LATTICE_SIZE * 6 * N_CHUNKS as usize;
/// Tree cells stored along each side of one face of a chunk's tree anchors.
///
/// Must match `TREE_GRID` in `assets/cosmos/shaders/biosphere/trees.wesl`.
pub const TREE_GRID: usize = 42;
/// Number of tree anchors reserved for all chunks generated in one GPU call. They're stored in the
/// `columns` buffer after the surface lattices, and evaluated by the lattice pass.
pub const TREE_ANCHOR_DIMS: usize = TREE_GRID * TREE_GRID * 6 * N_CHUNKS as usize;
/// Bytes per surface lattice node (`SurfaceNode` in the shader: seven `f32`s).
const SURFACE_LATTICE_NODE_SIZE: usize = 7 * size_of::<f32>();

#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy)]
#[repr(C)]
/// The data that is sent to the GPU per chunk for generating its terrain
pub struct GenerationParams {
    // Everythihng has to be a vec4 because padding. Otherwise things get super wack
    /// The chunk's coordinates relative to the structure's origin starting in the negative-most block of the chunk
    pub chunk_coords: Vec4,
    /// A stable seed unique to this planet.
    ///
    /// The shader hashes this into a compact, exactly representable noise-domain offset.
    pub terrain_seed: U32Vec4,
    /// The structure's sea level coordinate.
    ///
    /// This only stores one value, but is stored as a `Vec4` for padding reasons. All fields of the `Vec4` store the same number.
    pub sea_level: Vec4,
    /// The chunk's scale. Used for LOD generation.
    ///
    /// This only stores one value, but is stored as a `Vec4` for padding reasons. All fields of the `Vec4` store the same number.
    pub scale: Vec4,
    /// The biosphere being generated's numeric id.
    ///
    /// This only stores one value, but is stored as a `U32Vec4` for padding reasons. All fields of the `U32Vec4` store the same number.
    pub biosphere_id: U32Vec4,
    /// Where the planet's map is in the worker's map buffers. See [`super::planet_map::gpu::map_reference`].
    pub map: U32Vec4,
}

#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy)]
#[repr(C)]
/// Data for a block of a chunk, returned by the GPU
pub struct TerrainData {
    /// The depth of this block as a block relative to the structure's sea level. 0 means exactly at sea level, 1 means 1 block below sea level.
    pub depth: i32,
    /// Biome data of the block bit-packed into a u32.
    ///
    /// Data should be packed in the GPU like so - each being an 8-bit unsigned number:
    /// `temperature_u32 << 16 | humidity_u32 << 8 | elevation_u32;`
    ///
    /// For air blocks (negative depth), this is [`TerrainData::WATER_FLAG`] if the block is under
    /// water (the sea, a lake or a river). If it's part of a tree, it has [`TerrainData::TREE_FLAG`],
    /// the biome parameters where the tree grows (packed like above), the species above
    /// [`TerrainData::TREE_SPECIES_SHIFT`], and [`TerrainData::TREE_LEAVES_FLAG`] for leaves.
    /// Otherwise it's 0.
    pub data: u32,
}

impl TerrainData {
    /// See [`TerrainData::data`]. Must match `WATER_FLAG` in `generation_utils.wesl`.
    pub const WATER_FLAG: u32 = 0x0100_0000;

    /// See [`TerrainData::data`]. Must match `TREE_FLAG` in `generation_utils.wesl`.
    pub const TREE_FLAG: u32 = 0x0200_0000;
    /// See [`TerrainData::data`].
    pub const TREE_LEAVES_FLAG: u32 = 0x0400_0000;
    /// See [`TerrainData::data`].
    pub const TREE_SPECIES_SHIFT: u32 = 27;

    /// True if this is an air block under water.
    pub fn is_water(&self) -> bool {
        self.depth < 0 && self.data & Self::WATER_FLAG != 0
    }

    /// The tree part here, if this block is part of a tree.
    pub fn tree_part(&self) -> Option<(TreeSpecies, TreePart)> {
        if self.depth >= 0 || self.data & Self::TREE_FLAG == 0 {
            return None;
        }
        let species = TreeSpecies::from_gpu(self.data >> Self::TREE_SPECIES_SHIFT)?;
        let part = if self.data & Self::TREE_LEAVES_FLAG != 0 {
            TreePart::Leaves
        } else {
            TreePart::Trunk
        };
        Some((species, part))
    }
}

#[derive(Clone, Copy, Debug)]
/// A slice that represents a part of TerrainData
pub struct ChunkDataSlice {
    /// The start of the data (inclusive)
    pub start: usize,
    /// The end of the data (exclusive)
    pub end: usize,
}

#[derive(Resource, Default)]
/// Represents all the data returned by the GPU for terrain generation
pub struct ChunkData(Vec<TerrainData>);

impl ChunkData {
    /// Create ChunkData from raw GPU data
    pub fn new(data: Vec<TerrainData>) -> Self {
        Self(data)
    }

    /// Get the data as a slice from the [`ChunkDataSlice`] structure
    pub fn data_slice(&self, chunk_data_slice: ChunkDataSlice) -> &[TerrainData] {
        &self.0.as_slice()[chunk_data_slice.start..chunk_data_slice.end]
    }
}

#[derive(TypePath, Default)]
/// Internally used by `bevy_app_compute`
struct ComputeShaderInstance;

impl ComputeShader for ComputeShaderInstance {
    fn shader() -> ShaderRef {
        "temp/shaders/biosphere/main.wesl".into()
    }
}

#[derive(TypePath, Default)]
/// Internally used by `bevy_app_compute`. Evaluates each chunk's surface lattice before the voxel pass.
struct SurfaceLatticeShaderInstance;

impl ComputeShader for SurfaceLatticeShaderInstance {
    fn shader() -> ShaderRef {
        "temp/shaders/biosphere/main.wesl".into()
    }

    fn entry_point<'a>() -> &'a str {
        "generate_surface_lattice"
    }
}

#[derive(Default)]
/// The shader worker that is responsible for Biophere terrain generation
///
/// Used as the generic type for [`AppComputeWorker`]
pub struct BiosphereShaderWorker;

/// This system must be run once we have generated the shader data from the server
pub fn add_terrain_compute_worker(world: &mut World) {
    let worker = BiosphereShaderWorker::build(world);
    world.insert_resource(worker);
}

#[repr(C)]
#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy, Serialize, Deserialize)]
/// Gives 16 bit packing that wgpu loves
pub struct U32Vec4 {
    /// X
    pub x: u32,
    /// Y
    pub y: u32,
    /// Y
    pub z: u32,
    /// Z
    pub w: u32,
}

impl U32Vec4 {
    /// Creates a new U32Vec4
    pub fn new(x: u32, y: u32, z: u32, w: u32) -> Self {
        Self { x, y, z, w }
    }

    /// Sets every field to the same value
    pub fn splat(val: u32) -> Self {
        Self::new(val, val, val, val)
    }

    /// Stores a 64-bit value in the first two lanes.
    pub fn from_u64(val: u64) -> Self {
        Self::new(val as u32, (val >> 32) as u32, 0, 0)
    }
}

#[derive(Component, Debug, Clone, Copy, Reflect)]
/// A deterministic seed unique to one planet's terrain.
pub struct PlanetTerrainSeed(u64);

impl PlanetTerrainSeed {
    /// Creates a planet terrain seed.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Returns the raw seed.
    pub fn value(self) -> u64 {
        self.0
    }

    /// Returns the seed packed for use by the terrain compute shader.
    pub fn as_gpu_value(self) -> U32Vec4 {
        U32Vec4::from_u64(self.0)
    }
}

/// Gradient vectors used by the terrain shaders' simplex noise.
pub const GRAD_TABLE: [Vec3; 24] = [
    Vec3::new(-11.0, 4.0, 4.0),
    Vec3::new(-4.0, 11.0, 4.0),
    Vec3::new(-4.0, 4.0, 11.0),
    Vec3::new(11.0, 4.0, 4.0),
    Vec3::new(4.0, 11.0, 4.0),
    Vec3::new(4.0, 4.0, 11.0),
    Vec3::new(-11.0, -4.0, 4.0),
    Vec3::new(-4.0, -11.0, 4.0),
    Vec3::new(-4.0, -4.0, 11.0),
    Vec3::new(11.0, -4.0, 4.0),
    Vec3::new(4.0, -11.0, 4.0),
    Vec3::new(4.0, -4.0, 11.0),
    Vec3::new(-11.0, 4.0, -4.0),
    Vec3::new(-4.0, 11.0, -4.0),
    Vec3::new(-4.0, 4.0, -11.0),
    Vec3::new(11.0, 4.0, -4.0),
    Vec3::new(4.0, 11.0, -4.0),
    Vec3::new(4.0, 4.0, -11.0),
    Vec3::new(-11.0, -4.0, -4.0),
    Vec3::new(-4.0, -11.0, -4.0),
    Vec3::new(-4.0, -4.0, -11.0),
    Vec3::new(11.0, -4.0, -4.0),
    Vec3::new(4.0, -11.0, -4.0),
    Vec3::new(4.0, -4.0, -11.0),
];

/// The buffers bound by both voxel generation passes. A buffer's binding number is its index here.
const BINDINGS: [&str; 8] = [
    "permutation_table",
    "params",
    "chunk_count",
    "values",
    "grad_table",
    "columns",
    planet_map::gpu::TEXELS_BUFFER,
    planet_map::gpu::RIVERS_BUFFER,
];

impl ComputeWorker for BiosphereShaderWorker {
    fn build(world: &mut bevy::prelude::World) -> AppComputeWorker<Self> {
        assert!((DIMS as u32).is_multiple_of(WORKGROUP_SIZE));
        assert!((SURFACE_LATTICE_DIMS as u32).is_multiple_of(WORKGROUP_SIZE));
        assert!((TREE_ANCHOR_DIMS as u32).is_multiple_of(WORKGROUP_SIZE));

        AppComputeWorkerBuilder::new(world)
            .one_shot()
            .add_empty_uniform(
                "permutation_table",
                size_of::<[U32Vec4; GpuPermutationTable::TALBE_SIZE / 4]>() as u64,
            ) // Vec<f32>
            .add_empty_uniform("params", size_of::<[GenerationParams; N_CHUNKS as usize]>() as u64) // GenerationParams
            .add_empty_uniform("chunk_count", size_of::<u32>() as u64)
            .add_empty_staging("values", size_of::<[TerrainData; DIMS]>() as u64)
            .add_uniform("grad_table", &GRAD_TABLE)
            .add_empty_storage(
                "columns",
                ((SURFACE_LATTICE_DIMS + TREE_ANCHOR_DIMS) * SURFACE_LATTICE_NODE_SIZE) as u64,
            )
            .add_empty_storage(planet_map::gpu::TEXELS_BUFFER, planet_map::gpu::texel_buffer_size())
            .add_empty_storage(planet_map::gpu::RIVERS_BUFFER, planet_map::gpu::river_buffer_size())
            // Binding numbers are the index into these lists, so both passes bind the same buffers in the same order.
            .add_pass::<SurfaceLatticeShaderInstance>(
                [(SURFACE_LATTICE_DIMS + TREE_ANCHOR_DIMS) as u32 / WORKGROUP_SIZE, 1, 1],
                &BINDINGS,
            )
            .add_pass::<ComputeShaderInstance>([DIMS as u32 / WORKGROUP_SIZE, 1, 1], &BINDINGS)
            // Never wait on the GPU from the main thread: the batch is read once it's finished.
            .asynchronous(None)
            .build()
    }
}

#[derive(Clone, Resource, Serialize, Deserialize, Debug, Default)]
/// The permutation table sent to the GPU for terrain generation
///
/// This is generated on the server & sent to the clients
pub struct GpuPermutationTable(pub Vec<U32Vec4>);

impl GpuPermutationTable {
    /// Size of the permutation table (number of u32s)
    ///
    /// Note the actual vector will be 1/4 this size because it stores
    /// the u32s in pairs of 4.
    pub const TALBE_SIZE: usize = 2048;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_voxels_decode_their_species_and_part() {
        let data = TerrainData::TREE_FLAG | TerrainData::TREE_LEAVES_FLAG | (2 << TerrainData::TREE_SPECIES_SHIFT) | 0x00_32_10;
        let leaves = TerrainData { depth: -1, data };
        assert_eq!(leaves.tree_part(), Some((TreeSpecies::Conifer, TreePart::Leaves)));

        let trunk = TerrainData {
            depth: -1,
            data: TerrainData::TREE_FLAG | (3 << TerrainData::TREE_SPECIES_SHIFT),
        };
        assert_eq!(trunk.tree_part(), Some((TreeSpecies::Cactus, TreePart::Trunk)));

        // Solid ground and plain air are never trees.
        assert_eq!(TerrainData { depth: 0, data }.tree_part(), None);
        assert_eq!(TerrainData { depth: -1, data: 0 }.tree_part(), None);
        assert!(!leaves.is_water());
    }
}
