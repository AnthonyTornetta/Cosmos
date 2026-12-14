//! GPU worker that finds terrain column heights on square grids of block columns ("patches").
//!
//! Runs `surface_patches.wesl`, which the server assembles and sends along with the other
//! biosphere shaders.

use bevy::prelude::*;
use bevy_app_compute::prelude::*;
use bytemuck::{Pod, Zeroable};
use cosmos_core::structure::planet::generation::{
    planet_map::gpu,
    terrain_generation::{GRAD_TABLE, GenerationParams, GpuPermutationTable, U32Vec4, WORKGROUP_SIZE},
};

/// Columns along each side of a patch.
pub const PATCH_QUADS: usize = 32;
/// Columns evaluated along each side of a patch: the patch's own, plus a border column on each
/// side so the patch knows its neighbors' heights.
///
/// Must match `PATCH_NODES` in `surface_patches.wesl`.
pub const PATCH_NODES: usize = PATCH_QUADS + 2;
/// Patches evaluated per GPU dispatch.
///
/// Must match `MAX_PATCHES` in `surface_patches.wesl`.
pub const MAX_PATCHES: usize = 64;
/// Grid nodes in one patch.
pub const NODES_PER_PATCH: usize = PATCH_NODES * PATCH_NODES;

const TOTAL_NODES: usize = NODES_PER_PATCH * MAX_PATCHES;

#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy)]
#[repr(C)]
/// One patch to evaluate. Mirrors `PatchParams` in `surface_patches.wesl`.
pub struct PatchParams {
    /// The planet's generation parameters. Only the seed, sea level and biosphere are used.
    pub generation: GenerationParams,
    /// xy: planet-local block coordinates (along the face's two other axes) of column (0, 0).
    /// z: distance between neighboring columns in blocks.
    pub region: Vec4,
    /// x: the face (+X, -X, +Y, -Y, +Z, -Z).
    pub face: U32Vec4,
}

#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy, PartialEq)]
#[repr(C)]
/// The terrain at the top of one column. Mirrors `SurfaceNode` in `surface_lattice.wesl`.
pub struct SurfaceNode {
    /// The column's top: the height along the face's axis (outward) of the highest solid point, or
    /// 0 if the column never reaches terrain.
    pub surface_radius: f32,
    /// Biome temperature parameter, 0 to 100.
    pub temperature: f32,
    /// Biome humidity parameter, 0 to 100.
    pub humidity: f32,
    /// Biome elevation parameter, 0 to 100 (50 is sea level).
    pub elevation: f32,
    /// The top of any water above the column (the sea, a lake or a river): a height along the
    /// face's axis like `surface_radius`, or 0 if there's none.
    pub water_radius: f32,
    /// The species of the tree canopy covering the column (`TreeSpecies::from_gpu`), or 0 for none.
    pub trees: f32,
    /// The rare biome patch the column is in (see `BiomeRange::rare_patch`), or 0 for none.
    pub rare_patch: f32,
}

#[derive(TypePath, Default)]
struct SurfacePatchShader;

impl ComputeShader for SurfacePatchShader {
    fn shader() -> ShaderRef {
        "temp/shaders/biosphere/surface_patches.wesl".into()
    }
}

#[derive(Default)]
/// The worker that evaluates surface patches. Used as the generic type for [`AppComputeWorker`].
pub struct SurfacePatchWorker;

impl ComputeWorker for SurfacePatchWorker {
    fn build(world: &mut World) -> AppComputeWorker<Self> {
        let workgroups = TOTAL_NODES.div_ceil(WORKGROUP_SIZE as usize) as u32;

        AppComputeWorkerBuilder::new(world)
            .one_shot()
            .add_empty_uniform(
                "permutation_table",
                size_of::<[U32Vec4; GpuPermutationTable::TALBE_SIZE / 4]>() as u64,
            )
            .add_empty_uniform("patches", size_of::<[PatchParams; MAX_PATCHES]>() as u64)
            .add_empty_uniform("patch_count", size_of::<u32>() as u64)
            .add_empty_staging("patch_nodes", size_of::<[SurfaceNode; TOTAL_NODES]>() as u64)
            .add_uniform("grad_table", &GRAD_TABLE)
            // Only voxel generation uses binding 5; this placeholder keeps the map's binding
            // numbers the same in both.
            .add_empty_storage("columns", size_of::<SurfaceNode>() as u64)
            .add_empty_storage(gpu::TEXELS_BUFFER, gpu::texel_buffer_size())
            .add_empty_storage(gpu::RIVERS_BUFFER, gpu::river_buffer_size())
            // Binding numbers are the index into this list.
            .add_pass::<SurfacePatchShader>(
                [workgroups, 1, 1],
                &[
                    "permutation_table",
                    "patches",
                    "patch_count",
                    "patch_nodes",
                    "grad_table",
                    "columns",
                    gpu::TEXELS_BUFFER,
                    gpu::RIVERS_BUFFER,
                ],
            )
            .asynchronous(None)
            .build()
    }
}

/// Creates the worker. Must run after the server's shaders have been written to disk.
pub(super) fn add_surface_patch_worker(world: &mut World) {
    let worker = SurfacePatchWorker::build(world);
    world.insert_resource(worker);
}

pub(super) fn send_permutation_table(
    mut worker: ResMut<AppComputeWorker<SurfacePatchWorker>>,
    permutation_table: Option<Res<GpuPermutationTable>>,
) {
    let Some(permutation_table) = permutation_table else {
        error!("No terrain permutation table from the server - planets will not be drawn from afar.");
        return;
    };
    worker.write_slice("permutation_table", &permutation_table.0);
}
