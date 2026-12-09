// Evaluates biosphere surfaces on grids of directions, for drawing planets as heightfields from afar.
//
// This is a template: `shader_assembler.rs` fills in the biosphere imports and switch, and sends
// the result to clients as `surface_patches.wesl`. Each patch is a square grid of
// `PATCH_NODES` x `PATCH_NODES` directions on one cube face.

import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    lp_radius,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
    face_axis,
    face_sign,
    from_face_space,
};

// generate_imports

/// Must match `PATCH_NODES` and `MAX_PATCHES` in `cosmos_client/src/structure/planet/surface/worker.rs`.
const PATCH_NODES: u32 = 35;
const MAX_PATCHES: u32 = 64;

struct PatchParams {
    generation: GenerationParams,
    /// xy: face coordinates of node (0, 0). z: distance between neighboring nodes in face coordinates.
    region: vec4<f32>,
    /// x: the face (+X, -X, +Y, -Y, +Z, -Z).
    face: vec4<u32>,
}

@group(0) @binding(1) var<uniform> patches: array<PatchParams, MAX_PATCHES>;
@group(0) @binding(2) var<uniform> patch_count: u32;
@group(0) @binding(3) var<storage, read_write> patch_nodes: array<SurfaceNode>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let idx = invocation_id.x;
    let nodes_per_patch = PATCH_NODES * PATCH_NODES;
    let patch_index = idx / nodes_per_patch;
    if patch_index >= patch_count {
        return;
    }

    let local = idx % nodes_per_patch;
    let node = vec2(local % PATCH_NODES, local / PATCH_NODES);
    let patch_params = patches[patch_index];

    let c = patch_params.region.xy + vec2<f32>(node) * patch_params.region.z;
    let face = patch_params.face.x;
    let direction = from_face_space(vec3(c, face_sign(face)), face_axis(face));

    let param = patch_params.generation;
    let surface_point = direction * (param.sea_level.x / lp_radius(direction));

    // generate_biosphere_switch
}
