import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    TerrainData,
    biome_point,
    expand,
    lp_radius,
    touch_noise_tables,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    LATTICE_SIZE,
    N_FACES,
    SURFACE_LATTICE_NODES,
    SurfaceNode,
    columns,
    face_axis,
    face_footprint,
    face_sign,
    from_face_space,
    height_at_radius,
    lattice_node_surface_point,
};

import package::cosmos::shaders::biosphere::trees::{
    TREE_GRID,
    TREE_MAX_SLOPE,
    TREE_REACH,
    tree_anchor_index,
    tree_cell_origin,
    tree_column,
    tree_hash,
    tree_random,
    woods,
};

import package::cosmos::shaders::biosphere::planet_map::{
    touch_planet_map,
};

import package::cosmos::shaders::biosphere::default_generation::{
    default_generate_voxel,
};

// generate_imports

// The biosphere's biomes and the trees they grow (see `biome_rules.rs`), as
// `biome_trees(param, biome_point, r) -> vec2(species, density)`.
// generate_biome_rules

const N_CHUNKS: u32 = 32;
const CHUNK_DIMENSIONS: u32 = 32;

@group(0) @binding(1) var<uniform> params: array<GenerationParams, N_CHUNKS>;
@group(0) @binding(2) var<uniform> chunk_count: u32;
@group(0) @binding(3) var<storage, read_write> values: array<TerrainData>;

/// The planet's biosphere surface in the direction of `surface_point`, a point on its sea-level surface.
fn biosphere_surface(param: GenerationParams, surface_point: vec3<f32>) -> SurfaceNode {
    var surface = SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);

    // generate_biosphere_switch

    return surface;
}

/// Pass 1: evaluates each chunk's biosphere surface on its lattice of directions, then the trees
/// around it.
///
/// One invocation per (chunk, face, node), then one per (chunk, face, tree cell). Faces a chunk
/// doesn't touch, and nodes outside its footprint, exit immediately.
@compute @workgroup_size(256)
fn generate_surface_lattice(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let idx = invocation_id.x;

    if chunk_count == 0xffffffffu {
        // Never runs - see `touch_noise_tables`. Keeps `values` and the map in this pass's bindings.
        values[0] = TerrainData(0, touch_planet_map());
    }

    if idx >= SURFACE_LATTICE_NODES {
        generate_tree_anchor(idx - SURFACE_LATTICE_NODES);
        return;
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

    columns[idx] = biosphere_surface(param, lattice_node_surface_point(param, face, footprint, node));
}

/// The surface at the top of the block column `column` of a face (along `axis`, outward `sign`),
/// with `surface_radius` replaced by the height of the ground along the axis (0 if the column
/// never reaches the ground on this face).
fn column_ground(param: GenerationParams, axis: u32, sign: f32, column: vec2<f32>, guess: f32) -> SurfaceNode {
    var height = guess;
    var surface = SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    // The ground's direction depends on its height, so refine twice from the guess.
    for (var i = 0; i < 2; i++) {
        let direction = from_face_space(vec3(column, sign * height), axis);
        surface = biosphere_surface(param, direction * (param.sea_level.x / lp_radius(direction)));
        height = height_at_radius(column.x, column.y, surface.surface_radius);
        if height <= 0.0 {
            break;
        }
    }
    surface.surface_radius = height;
    return surface;
}

/// Works out whether one tree cell near a chunk has a tree, and stores it (see `trees.wesl`):
/// `surface_radius` is the ground height along the face's axis (0 if there's no tree),
/// `temperature`, `humidity` and `elevation` the climate there, and `water_radius` the species.
fn generate_tree_anchor(index: u32) {
    let local = vec2(index % TREE_GRID, (index / TREE_GRID) % TREE_GRID);
    let face = (index / (TREE_GRID * TREE_GRID)) % N_FACES;
    let chunk = index / (TREE_GRID * TREE_GRID * N_FACES);
    if chunk >= chunk_count {
        return;
    }

    let out = tree_anchor_index(chunk, face, local);
    columns[out] = SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);

    let param = params[chunk];
    if !face_footprint(param, face).valid {
        return;
    }

    let cell = tree_cell_origin(param, face) + vec2<i32>(local);
    let hash = tree_hash(param.terrain_seed, face, cell);
    let column = tree_column(hash, cell);
    let axis = face_axis(face);
    let sign = face_sign(face);

    let guess = height_at_radius(column.x, column.y, param.sea_level.x);
    if guess <= 0.0 {
        return;
    }
    let ground = column_ground(param, axis, sign, column, guess);
    let height = ground.surface_radius;
    // Keep trees whole: none so close to a face's edge that they'd reach onto the next face.
    if height <= 0.0 || max(abs(column.x), abs(column.y)) + TREE_REACH > height {
        return;
    }
    // No trees under water.
    let water = height_at_radius(column.x, column.y, ground.water_radius);
    if water > height {
        return;
    }

    let trees = biome_trees(param, biome_point(ground.temperature, ground.humidity, ground.elevation, ground.rare_patch), tree_random(hash, 8u));
    let species = u32(trees.x);
    let position = from_face_space(vec3(column, sign * height), axis);
    if species == 0u || tree_random(hash, 0u) >= trees.y * woods(position, param.terrain_seed) {
        return;
    }

    // Only on gentle ground.
    let east = column_ground(param, axis, sign, column + vec2(2.0, 0.0), height).surface_radius;
    let north = column_ground(param, axis, sign, column + vec2(0.0, 2.0), height).surface_radius;
    if max(abs(east - height), abs(north - height)) > 2.0 * TREE_MAX_SLOPE {
        return;
    }

    columns[out] = SurfaceNode(height, ground.temperature, ground.humidity, ground.elevation, f32(species), 0.0, ground.rare_patch);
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
