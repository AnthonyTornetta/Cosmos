import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    TerrainData,
    expand,
    touch_noise_tables,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    LATTICE_SIZE,
    N_FACES,
    columns,
    face_footprint,
    lattice_node_surface_point,
};

import package::cosmos::shaders::biosphere::planet_map::{
    touch_planet_map,
};

import package::cosmos::shaders::biosphere::default_generation::{
    default_generate_voxel,
};

// generate_imports

const N_CHUNKS: u32 = 32;
const CHUNK_DIMENSIONS: u32 = 32;

@group(0) @binding(1) var<uniform> params: array<GenerationParams, N_CHUNKS>;
@group(0) @binding(2) var<uniform> chunk_count: u32;
@group(0) @binding(3) var<storage, read_write> values: array<TerrainData>;

/// Pass 1: evaluates each chunk's biosphere surface on its lattice of directions.
///
/// One invocation per (chunk, face, node). Faces a chunk doesn't touch, and nodes outside its
/// footprint, exit immediately.
@compute @workgroup_size(256)
fn generate_surface_lattice(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let idx = invocation_id.x;

    if chunk_count == 0xffffffffu {
        // Never runs - see `touch_noise_tables`. Keeps `values` and the map in this pass's bindings.
        values[0] = TerrainData(0, touch_planet_map());
    }

    let node = vec2(idx % LATTICE_SIZE, (idx / LATTICE_SIZE) % LATTICE_SIZE);
    let face = (idx / (LATTICE_SIZE * LATTICE_SIZE)) % N_FACES;
    let chunk = idx / (LATTICE_SIZE * LATTICE_SIZE * N_FACES);

    if chunk >= chunk_count {
        return;
    }

    let param = params[chunk];

    let footprint = face_footprint(param, face);
    if !footprint.valid || node.x >= footprint.size.x || node.y >= footprint.size.y {
        return;
    }

    let surface_point = lattice_node_surface_point(param, face, footprint, node);

    // generate_biosphere_switch
}

/// Pass 2: fills every voxel from its chunk's surface lattice.
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let idx = invocation_id.x;

    if chunk_count == 0xffffffffu {
        // Never runs - see `touch_noise_tables`.
        values[0] = TerrainData(0, touch_noise_tables() + touch_planet_map());
    }

    let coords = expand(idx, CHUNK_DIMENSIONS, CHUNK_DIMENSIONS, CHUNK_DIMENSIONS);
    if coords.w >= chunk_count {
        // Most times we won't be generating the full number of chunks we can at the same time, 
        // so exit early if we aren't generating this one.
        return;
    }

    values[idx] = default_generate_voxel(params[coords.w], coords.w, coords);
}
