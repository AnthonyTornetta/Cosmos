// Finds terrain column heights on square grids of block columns, for drawing planets from afar.
//
// This is a template: `shader_assembler.rs` fills in the biosphere imports and switch, and sends
// the result to clients as `surface_patches.wesl`.
//
// A column is a line of blocks along a cube face's axis (the direction gravity uses on that face),
// at fixed coordinates along the face's other two axes. Each patch is a square grid of
// `PATCH_NODES` x `PATCH_NODES` columns on one face.

import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    biome_point,
    lp_radius,
};

import package::cosmos::shaders::biosphere::planet_map::{
    touch_planet_map,
};

import package::cosmos::shaders::biosphere::trees::{
    canopy_cover,
    tree_hash,
    tree_random,
    woods,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
    columns,
    height_at_radius,
    face_axis,
    face_sign,
    from_face_space,
};

// generate_imports

// The biosphere's biomes and the trees they grow (see `biome_rules.rs`), as
// `biome_trees(param, biome_point, r) -> vec2(species, density)`.
// generate_biome_rules

/// Must match `PATCH_NODES` and `MAX_PATCHES` in `cosmos_client/src/structure/planet/surface/worker.rs`.
const PATCH_NODES: u32 = 34;
const MAX_PATCHES: u32 = 64;

/// The column's top is found like the voxel world defines it: the highest point where
/// `lp_radius(p) <= terrain radius in p's direction`. Search downward from above the highest
/// possible terrain in steps of `SEARCH_STEP` blocks, then bisect the step that crosses the surface.
const SEARCH_STEP: f32 = 48.0;
/// Columns that lean far from radial (near cube edges) cover the terrain's height range in a
/// longer stretch, so allow plenty of steps.
const MAX_SEARCH_STEPS: u32 = 64;
const BISECTION_STEPS: u32 = 8;
/// Terrain is never more than this far above / below sea level (see `terrain.wesl`).
const MAX_HEIGHT_ABOVE_SEA: f32 = 1000.0;
const MAX_DEPTH_BELOW_SEA: f32 = 300.0;

struct PatchParams {
    generation: GenerationParams,
    /// xy: planet-local block coordinates (along the face's two other axes) of column (0, 0).
    /// z: distance between neighboring columns in blocks.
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

    let uv = patch_params.region.xy + vec2<f32>(node) * patch_params.region.z;
    let face = patch_params.face.x;
    let axis = face_axis(face);
    let sign = face_sign(face);

    let param = patch_params.generation;
    let sea_level = param.sea_level.x;

    if patch_count == 0xffffffffu {
        // Never runs. Binding 5 (`columns`) is only used by voxel generation, but the patch
        // worker binds a placeholder there so the map can use the same binding numbers.
        columns[0] = SurfaceNode(f32(touch_planet_map()), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    }

    var surface = SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    var solid_surface = SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);

    let top = height_at_radius(uv.x, uv.y, sea_level + MAX_HEIGHT_ABOVE_SEA);
    let bottom = height_at_radius(uv.x, uv.y, max(sea_level - MAX_DEPTH_BELOW_SEA, 1.0));

    // Highest height known to be solid / lowest known to be air.
    var solid = 0.0;
    var air = top;
    var found = false;
    var search_steps = 0u;
    var bisection_steps = 0u;

    // `top` is 0 when this column never reaches the terrain on this face.
    while top > 0.0 && select(search_steps < MAX_SEARCH_STEPS, bisection_steps < BISECTION_STEPS, found) {
        var height: f32;
        if found {
            height = 0.5 * (solid + air);
        } else {
            height = max(top - SEARCH_STEP * f32(search_steps + 1u), bottom);
        }

        let position = from_face_space(vec3(uv, sign * height), axis);
        let surface_point = position * (sea_level / lp_radius(position));

        // generate_biosphere_switch

        let is_solid = surface.surface_radius >= lp_radius(position);
        if found {
            bisection_steps += 1u;
            if is_solid {
                solid = height;
                solid_surface = surface;
            } else {
                air = height;
            }
        } else {
            search_steps += 1u;
            if is_solid {
                found = true;
                solid = height;
                solid_surface = surface;
            } else {
                air = height;
                if height <= bottom {
                    break;
                }
            }
        }
    }

    let last_surface = surface;
    surface = solid_surface;
    let height = solid;

    // For patches, `surface_radius` and `water_radius` hold heights along the face axis instead:
    // the column's top, and the top of the water above it (0 if none).
    surface.surface_radius = height;
    // Water is reported even if the column never reaches the ground on this face: near cube edges,
    // the sea floor turns onto the next face before the sea's surface does.
    var water_radius = solid_surface.water_radius;
    if !found {
        water_radius = last_surface.water_radius;
    }
    surface.water_radius = 0.0;
    if water_radius > 0.0 {
        surface.water_radius = height_at_radius(uv.x, uv.y, water_radius);
    }

    // Columns are too wide to draw trees in, so a share of them (as much as trees cover the ground
    // there) get a canopy instead. Which ones is random but fixed for each column.
    surface.trees = 0.0;
    if height > 0.0 && surface.water_radius <= height {
        let column = vec2<i32>(floor(uv / patch_params.region.z));
        let hash = tree_hash(param.terrain_seed, face, column);
        let trees = biome_trees(param, biome_point(surface.temperature, surface.humidity, surface.elevation, surface.rare_patch), tree_random(hash, 8u));
        let species = u32(trees.x);
        let position = from_face_space(vec3(uv, sign * height), axis);
        let cover = canopy_cover(species, trees.y * woods(position, param.terrain_seed));
        if tree_random(hash, 7u) < cover {
            surface.trees = f32(species);
        }
    }
    patch_nodes[idx] = surface;
}
