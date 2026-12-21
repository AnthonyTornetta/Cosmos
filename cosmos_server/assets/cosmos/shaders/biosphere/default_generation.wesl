import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    TerrainData,
    BF_BACK, BF_FRONT, BF_LEFT, BF_RIGHT, BF_TOP, BF_BOTTOM,
    planet_face_relative,
    pack_biome_parameters,
    WATER_FLAG,
    TREE_FLAG,
    TREE_LEAVES_FLAG,
    TREE_SPECIES_SHIFT,
    fastfloor_i,
    lp_radius,
    noise,
    terrain_seed_offset,
};

import package::cosmos::shaders::biosphere::terrain::{
    calculate_surface,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
    columns,
    face_axis,
    face_sign,
    lattice_face,
    sample_surface,
    to_face_space,
};

import package::cosmos::shaders::biosphere::trees::{
    PART_LEAVES,
    PART_NONE,
    TREE_CELL,
    TREE_GRID,
    TREE_HEIGHT,
    tree_anchor_index,
    tree_cell_origin,
    tree_column,
    tree_hash,
    tree_part_at,
};

/// Evaluates the terrain surface in the direction of `surface_point` (a point on the sea-level surface).
///
/// Runs once per surface lattice node, not once per voxel.
fn default_generate_surface(
    param: GenerationParams,
    surface_point: vec3<f32>,
) -> SurfaceNode {
    let shape = calculate_surface(surface_point, param.terrain_seed, param.sea_level.y, param.map, param.scale.x);
    return SurfaceNode(shape.surface_radius, shape.temperature, shape.humidity, shape.elevation, shape.water_radius, 0.0, shape.rare_patch);
}

// Near-surface 3D shape: overhangs on steep slopes and caves below the surface.
//
// Only real voxel chunks (scale 1) get these. Everything here is a function of the planet-local
// position alone, so it lines up across chunk and cube face boundaries.

/// How far (in blocks) overhangs can push the surface in or out on the steepest slopes.
const OVERHANG_REACH: f32 = 9.0;
/// Slopes (blocks of height per block across) where overhangs start, and where they're strongest.
const OVERHANG_SLOPE_START: f32 = 0.45;
const OVERHANG_SLOPE_FULL: f32 = 1.2;
/// Caves only reach this far below the surface.
const CAVE_BAND: f32 = 64.0;
/// Under the sea, lakes and rivers, caves stay at least this deep so they don't open into the water.
const CAVE_MIN_DEPTH_UNDERWATER: f32 = 12.0;

/// How steep the terrain surface is around `p` (blocks of height per block across).
///
/// Measured with world axes rather than the face's, so it's the same on both sides of a cube edge.
fn surface_slope(param: GenerationParams, chunk: u32, p: vec3<f32>) -> f32 {
    let s = param.scale.x;
    let r = vec3(
        sample_surface(param, chunk, p + vec3(s, 0.0, 0.0)).surface_radius - sample_surface(param, chunk, p - vec3(s, 0.0, 0.0)).surface_radius,
        sample_surface(param, chunk, p + vec3(0.0, s, 0.0)).surface_radius - sample_surface(param, chunk, p - vec3(0.0, s, 0.0)).surface_radius,
        sample_surface(param, chunk, p + vec3(0.0, 0.0, s)).surface_radius - sample_surface(param, chunk, p - vec3(0.0, 0.0, s)).surface_radius,
    ) / (2.0 * s);
    let up = normalize(p);
    return length(r - up * dot(r, up));
}

/// Distance below the terrain surface at `p` (negative above it), including overhangs.
///
/// `surface` must be `sample_surface(param, chunk, p)`.
fn shaped_depth(param: GenerationParams, chunk: u32, p: vec3<f32>, surface: SurfaceNode) -> f32 {
    var depth = surface.surface_radius - lp_radius(p);
    if param.scale.x != 1.0 || abs(depth) >= OVERHANG_REACH {
        return depth;
    }

    let steepness = smoothstep(OVERHANG_SLOPE_START, OVERHANG_SLOPE_FULL, surface_slope(param, chunk, p));
    if steepness > 0.0 {
        // Fades out toward the edge of the band, so the surface moves smoothly.
        let taper = 1.0 - smoothstep(0.6 * OVERHANG_REACH, OVERHANG_REACH, abs(depth));
        let q = (terrain_seed_offset(param.terrain_seed) + p) * (1.0 / 20.0);
        let n = noise(q.x, q.y, q.z) * 0.7 + noise(q.x * 2.3 + 17.0, q.y * 2.3, q.z * 2.3) * 0.3;
        depth += OVERHANG_REACH * steepness * taper * n;
    }
    return depth;
}

/// Whether `p`, `depth` blocks below the surface, is inside a cave.
///
/// Two kinds: winding tunnels, where the zero surfaces of two noise fields cross, which
/// occasionally break through to the surface; and larger chambers where a noise field is high,
/// which stay a few blocks down.
fn is_cave(param: GenerationParams, p: vec3<f32>, depth: f32, underwater: bool) -> bool {
    if param.scale.x != 1.0 || depth < 1.0 || depth > CAVE_BAND {
        return false;
    }
    if underwater && depth < CAVE_MIN_DEPTH_UNDERWATER {
        return false;
    }

    let q = terrain_seed_offset(param.terrain_seed) * 0.37 + p + vec3(5311.0, -2203.0, 977.0);
    // Caves thin out toward the bottom of the band instead of stopping at a flat floor.
    let deep_fade = 1.0 - smoothstep(CAVE_BAND - 20.0, CAVE_BAND, depth);

    // Tunnels.
    let t = q * (1.0 / 64.0);
    let a = noise(t.x, t.y, t.z);
    let b = noise(t.x + 71.3, t.y - 19.7, t.z + 44.1);
    // Tunnels reach the surface only where this allows, so entrances are occasional.
    let entrance = smoothstep(0.35, 0.6, noise(q.x * (1.0 / 400.0), q.y * (1.0 / 400.0), q.z * (1.0 / 400.0)));
    let near_surface = max(smoothstep(2.0, 8.0, depth), entrance);
    let radius = 0.11 * near_surface * deep_fade;
    if a * a + b * b < radius * radius {
        return true;
    }

    // Chambers.
    let c = q * (1.0 / 44.0);
    let chamber = noise(c.x, c.y, c.z) * 0.7 + noise(c.x * 2.5 - 31.0, c.y * 2.5, c.z * 2.5) * 0.3;
    let threshold = 0.5 + 0.4 * (1.0 - smoothstep(8.0, 20.0, depth)) + 0.4 * (1.0 - deep_fade);
    return chamber > threshold;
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
    let shaped = shaped_depth(param, chunk, coords_vec3, surface);
    var depth_here = fastfloor_i(shaped);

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

        // The top block is the one with open air above it. Caves don't count: their floors are rock.
        let scale_f32 = vec3(param.scale.x, param.scale.y, param.scale.z);
        let above = coords_vec3 + delta * scale_f32;
        let value_above = fastfloor_i(shaped_depth(param, chunk, above, sample_surface(param, chunk, above)));
        if value_above < 0 {
            depth_here = 0;
        } else if depth_here == 0 {
            depth_here = 1;
        }
    }

    let underwater = surface.water_radius > surface.surface_radius;
    if depth_here >= 0 && is_cave(param, coords_vec3, shaped, underwater) {
        // Caves are dry, even below sea level.
        return TerrainData(-1, 0u);
    }

    var biome_data = 0u;
    if depth_here >= 0 {
        biome_data = pack_biome_parameters(surface.temperature, surface.humidity, surface.elevation, surface.rare_patch);
    } else if fastfloor_i(lp_radius(coords_vec3)) <= fastfloor_i(surface.water_radius) {
        // Same rule the sea always used: a block is water if its distance, rounded down, is at
        // most the water surface's, rounded down.
        biome_data = WATER_FLAG;
    } else if shaped > -TREE_HEIGHT * param.scale.x {
        biome_data = tree_at(param, chunk, coords_vec3 + vec3(0.5 * param.scale.x));
    }

    return TerrainData(depth_here, biome_data);
}

/// The tree block at `center` (a voxel's center), packed for `TerrainData::data` with the tree's
/// climate, or 0 if there's none.
fn tree_at(param: GenerationParams, chunk: u32, center: vec3<f32>) -> u32 {
    let scale = param.scale.x;
    let face = lattice_face(center);
    let q = to_face_space(center, face_axis(face));
    let column = q.xy;
    let height = q.z * face_sign(face);

    // How far sideways a tree reaches at this scale (see `tree_part_at`).
    let reach = 5.0 + 0.85 * scale;
    let origin = tree_cell_origin(param, face);
    let first = vec2<i32>(floor((column - reach) / TREE_CELL));
    let last = vec2<i32>(floor((column + reach) / TREE_CELL));
    for (var y = first.y; y <= last.y; y++) {
        for (var x = first.x; x <= last.x; x++) {
            let local = vec2(x, y) - origin;
            if any(local < vec2(0)) || any(local >= vec2(i32(TREE_GRID))) {
                continue;
            }
            let anchor = columns[tree_anchor_index(chunk, face, vec2<u32>(local))];
            if anchor.surface_radius <= 0.0 {
                continue;
            }
            let cell = vec2(x, y);
            let hash = tree_hash(param.terrain_seed, face, cell);
            let species = u32(anchor.water_radius);
            let part = tree_part_at(species, hash, column - tree_column(hash, cell), height - anchor.surface_radius, scale);
            if part != PART_NONE {
                var data = TREE_FLAG | (species << TREE_SPECIES_SHIFT) | pack_biome_parameters(anchor.temperature, anchor.humidity, anchor.elevation, anchor.rare_patch);
                if part == PART_LEAVES {
                    data |= TREE_LEAVES_FLAG;
                }
                return data;
            }
        }
    }
    return 0u;
}
