import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    TerrainData,
    BF_BACK, BF_FRONT, BF_LEFT, BF_RIGHT, BF_TOP, BF_BOTTOM,
    planet_face_relative,
    pack_biome_parameters,
    WATER_FLAG,
    fastfloor_i,
    lp_radius,
};

import package::cosmos::shaders::biosphere::terrain::{
    calculate_surface,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
    sample_surface,
};

/// Evaluates the terrain surface in the direction of `surface_point` (a point on the sea-level surface).
///
/// Runs once per surface lattice node, not once per voxel.
fn default_generate_surface(
    param: GenerationParams,
    surface_point: vec3<f32>,
) -> SurfaceNode {
    let shape = calculate_surface(surface_point, param.terrain_seed, param.sea_level.y, param.map);
    return SurfaceNode(shape.surface_radius, shape.temperature, shape.humidity, shape.elevation, shape.water_radius);
}

fn depth_at(param: GenerationParams, chunk: u32, p: vec3<f32>) -> i32 {
    return fastfloor_i(sample_surface(param, chunk, p).surface_radius - lp_radius(p));
}

/// Turns the chunk's surface lattice into a voxel's depth below the surface and its biome parameters.
fn default_generate_voxel(
    param: GenerationParams,
    chunk: u32,
    coords: vec4u
) -> TerrainData {
    let coords_f32: vec4<f32> = vec4(f32(coords.x), f32(coords.y), f32(coords.z), 0.0) * param.scale + param.chunk_coords;
    let coords_vec3 = vec3(coords_f32.x, coords_f32.y, coords_f32.z);

    let surface = sample_surface(param, chunk, coords_vec3);
    var depth_here = fastfloor_i(surface.surface_radius - lp_radius(coords_vec3));

    if depth_here >= 0 && depth_here < i32(10.0 * param.scale.x) {
        let face = planet_face_relative(coords_vec3);
        var delta: vec3<f32> = vec3(0, 0, 0);

        switch face {
            case BF_TOP: {
                delta = vec3(0.0, 1.0, 0.0);
                break;
            }
            case BF_BOTTOM: {
                delta = vec3(0.0, -1.0, 0.0);
                break;
            }
            case BF_RIGHT: {
                delta = vec3(1.0, 0.0, 0.0);
                break;
            }
            case BF_LEFT: {
                delta = vec3(-1.0, 0.0, 0.0);
                break;
            }
            case BF_FRONT: {
                delta = vec3(0.0, 0.0, 1.0);
                break;
            }
            case BF_BACK: {
                delta = vec3(0.0, 0.0, -1.0);
                break;
            }
            default: {
                break;
            }
        }

        let scale_f32 = vec3(param.scale.x, param.scale.y, param.scale.z);
        let value_above = depth_at(param, chunk, coords_vec3 + delta * scale_f32);
        if value_above < 0 {
            depth_here = 0;
        } else if depth_here == 0 {
            depth_here = 1;
        }
    }

    var biome_data = 0u;
    if depth_here >= 0 {
        biome_data = pack_biome_parameters(surface.temperature, surface.humidity, surface.elevation);
    } else if fastfloor_i(lp_radius(coords_vec3)) <= fastfloor_i(surface.water_radius) {
        // Same rule the sea always used: a block is water if its distance, rounded down, is at
        // most the water surface's, rounded down.
        biome_data = WATER_FLAG;
    }

    return TerrainData(depth_here, biome_data);
}
