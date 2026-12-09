//! GPU worker that evaluates biosphere surfaces on square grids of directions ("patches").
//!
//! Runs `surface_patches.wesl`, which the server assembles and sends along with the other
//! biosphere shaders.

use bevy::prelude::*;
use bevy_app_compute::prelude::*;
use bytemuck::{Pod, Zeroable};
use cosmos_core::structure::planet::generation::terrain_generation::{
    GRAD_TABLE, GenerationParams, GpuPermutationTable, U32Vec4, WORKGROUP_SIZE,
};

/// Quads along each side of a patch.
pub const PATCH_QUADS: usize = 32;
/// Grid nodes along each side of a patch: one per vertex, plus a border node on each side so
/// edge normals can be computed.
///
/// Must match `PATCH_NODES` in `surface_patches.wesl`.
pub const PATCH_NODES: usize = PATCH_QUADS + 3;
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
    /// xy: face coordinates of node (0, 0). z: distance between neighboring nodes in face coordinates.
    pub region: Vec4,
    /// x: the face (+X, -X, +Y, -Y, +Z, -Z).
    pub face: U32Vec4,
}

#[derive(Default, Debug, ShaderType, Pod, Zeroable, Clone, Copy, PartialEq)]
#[repr(C)]
/// The surface in one direction. Mirrors `SurfaceNode` in `surface_lattice.wesl`.
pub struct SurfaceNode {
    /// `lp_radius` of the terrain surface in this direction (`Planet::surface_distance` on the CPU).
    pub surface_radius: f32,
    /// Biome temperature parameter, 0 to 100.
    pub temperature: f32,
    /// Biome humidity parameter, 0 to 100.
    pub humidity: f32,
    /// Biome elevation parameter, 0 to 100 (50 is sea level).
    pub elevation: f32,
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
            // Binding numbers are the index into this list.
            .add_pass::<SurfacePatchShader>(
                [workgroups, 1, 1],
                &["permutation_table", "patches", "patch_count", "patch_nodes", "grad_table"],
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
