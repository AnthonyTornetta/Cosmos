const GRAD_TABLE_LEN: u32 = 24;

@group(0) @binding(0) var<uniform> permutation_table: array<vec4<u32>, 512>; // 2048/4

// This should be constant defined in this shader, but wgpu hates cool things like indexing
// a constant array dynamically.
@group(0) @binding(4) var<uniform> grad_table: array<vec3f, GRAD_TABLE_LEN>;

struct GenerationParams {
    // Everythihng has to be a vec4 because padding. Otherwise things get super wack
    chunk_coords: vec4<f32>,
    terrain_seed: vec4<u32>,
    sea_level: vec4<f32>,
    scale: vec4<f32>,
    biosphere_id: vec4<u32>,
    /// Where the planet's map is in the map buffers (see `planet_map.wesl`).
    map: vec4<u32>,
}

/// References the noise tables without changing anything.
///
/// Each compute pass binds the same buffers, and wgpu only accepts a binding if the entry point
/// uses it, so passes that don't need noise call this behind a branch that never runs.
fn touch_noise_tables() -> u32 {
    return permutation_table[0].x + u32(grad_table[0].x);
}

struct TerrainData {
    depth: i32,
    data: u32,
}

const BF_BACK: i32 = 1;
const BF_FRONT: i32 = 2;
const BF_LEFT: i32 = 3;
const BF_RIGHT: i32 = 4;
const BF_BOTTOM: i32 = 5;
const BF_TOP: i32 = 6;

/// Gets the face of a planet this location is closest to. Prioritizes negative sides to make positive-to-negative edges look ok.
fn planet_face_relative(relative_position: vec3<f32>) -> i32 {
    let normalized = normalize(relative_position);
    let abs = abs(normalized);

    let max = max(abs.x, max(abs.y, abs.z));

    if normalized.z < 0 && abs.z == max {
        return BF_BACK;
    } else if normalized.y < 0 && abs.y == max {
        return BF_BOTTOM;
    } else if normalized.x < 0 && abs.x == max {
        return BF_LEFT;
    } else if abs.z == max {
        return BF_FRONT;
    } else if abs.y == max {
        return BF_TOP;
    } else {
        return BF_RIGHT;
    }
}

/// Reverses the operation of flatten, and gives the 3d x/y/z coordinates for a 3d array given a 1d array coordinate
fn expand(index: u32, width: u32, height: u32, length: u32) -> vec4<u32> {
    let whl = width * height * length;
    let wh = width * height;

    let w = index / whl;
    let z = (index - w * whl) / wh;
    let y = ((index - w * whl) - z * wh) / width;
    let x = ((index - w * whl) - z * wh) - y * width;

    return vec4(x, y, z, w);
}

fn saturate(v: f32) -> f32 {
    return clamp(v, f32(0.0), f32(1.0));
}

const PLANET_SHAPE_POWER: f32 = 10.0;

// Keep this calculation in sync with Planet::surface_distance in
// cosmos_core/src/structure/planet/mod.rs so CPU ocean fill follows this field.
fn lp_radius(point: vec3<f32>) -> f32 {
    let p = abs(point);
    let max_component = max(p.x, max(p.y, p.z));
    if max_component == 0.0 {
        return 0.0;
    }

    let normalized = p / max_component;
    let squared = normalized * normalized;
    let fourth = squared * squared;
    let tenth = fourth * fourth * squared;

    // sum^(1/10) for sum in [1, 3], matching `Planet::surface_distance` on the CPU exactly. This
    // uses exp2/log2 because pow() has crashed RADV's shader compiler with a cold Mesa cache. A
    // polynomial approximation used to be here, but it was up to 0.2% off (13 blocks on the
    // largest planets near cube edges), so water and terrain disagreed about where sea level was.
    let sum = tenth.x + tenth.y + tenth.z;
    return max_component * exp2(log2(sum) * (1.0 / PLANET_SHAPE_POWER));
}

fn hash_seed(value: u32) -> u32 {
    var x = value;
    x = x ^ (x >> 16u);
    x = x * 0x7feb352du;
    x = x ^ (x >> 15u);
    x = x * 0x846ca68bu;
    return x ^ (x >> 16u);
}

fn terrain_seed_offset(seed: vec4<u32>) -> vec3<f32> {
    let mixed = seed.x ^ hash_seed(seed.y ^ 0x27d4eb2du);
    let x = hash_seed(mixed ^ 0x9e3779b9u);
    let y = hash_seed(mixed ^ 0x85ebca6bu);
    let z = hash_seed(mixed ^ 0xc2b2ae35u);

    // Keep every value exactly representable as f32 and in a compact noise domain.
    return vec3<f32>(
        f32(x & 0x000fffffu),
        f32(y & 0x000fffffu),
        f32(z & 0x000fffffu),
    ) * 0.125;
}

/// Set in `TerrainData::data` for air blocks that are under water (the sea, a lake or a river).
///
/// Must match `TerrainData::WATER_FLAG` on the CPU.
const WATER_FLAG: u32 = 0x01000000u;

/// Set in `TerrainData::data` for air blocks that are part of a tree. The low 24 bits then hold
/// the biome parameters where the tree grows, bits 27 and up its species (see `trees.wesl`), and
/// `TREE_LEAVES_FLAG` says whether it's leaves (or else trunk).
///
/// Must match `TerrainData` on the CPU.
const TREE_FLAG: u32 = 0x02000000u;
const TREE_LEAVES_FLAG: u32 = 0x04000000u;
const TREE_SPECIES_SHIFT: u32 = 27u;

/// Packs biome parameters (each in [0, 100]) and the rare patch (0 to 7) into the format the CPU
/// expects (`unpack_biome`): each parameter in the low 7 bits of a byte, and the patch's three bits
/// in the bytes' top bits.
fn pack_biome_parameters(temperature: f32, humidity: f32, elevation_percent: f32, rare_patch: f32) -> u32 {
    let temperature_u32 = u32(clamp(temperature, 0.0, 99.999));
    let humidity_u32 = u32(clamp(humidity, 0.0, 99.999));
    let elevation_u32 = u32(clamp(elevation_percent, 0.0, 100.0));
    let patch_u32 = u32(clamp(rare_patch, 0.0, 7.0));
    let patch_bits = ((patch_u32 & 1u) << 7u) | ((patch_u32 & 2u) << 14u) | ((patch_u32 & 4u) << 21u);

    return (temperature_u32 << 16) | (humidity_u32 << 8) | elevation_u32 | patch_bits;
}

/// The whole-number (elevation, humidity, temperature, rare patch) the CPU picks a biome for, from
/// the same values given to `pack_biome_parameters`. The GPU picks biomes from these too, so both
/// agree.
fn biome_point(temperature: f32, humidity: f32, elevation_percent: f32, rare_patch: f32) -> vec4<f32> {
    let packed = pack_biome_parameters(temperature, humidity, elevation_percent, 0.0);
    return vec4(f32(packed & 0x7fu), f32((packed >> 8u) & 0x7fu), f32((packed >> 16u) & 0x7fu), f32(u32(clamp(rare_patch, 0.0, 7.0))));
}

// Nosie functions

// Stolen from: https://github.com/Mapet13/opensimplex_noise_rust/blob/master/src/open_simplex_noise_3d.rs#L40

// STRETCH SHOULD BE NEGATIVE, but the compiler crashes whenever I make this negative. I don't know why.
/// Squared radius of each simplex corner's influence.
///
/// Must be at most 0.5: only the 4 corners of the containing simplex are summed, and a larger
/// radius would reach points outside that simplex, leaving small jumps along every simplex face.
const SIMPLEX_RADIUS_SQUARED: f32 = 0.5;
/// Scales samples to about [-1, 1] for the length-sqrt(153) gradient vectors (measured: peak 0.97).
const SIMPLEX_NORMALIZATION: f32 = 8.6;

fn extrapolate(grid: vec3<f32>, delta: vec3<f32>) -> f32 {
    let point = grad_table[get_grad_table_index(grid)];

    return f32(point.x) * delta.x + f32(point.y) * delta.y + f32(point.z) * delta.z;
}

fn simplex_contribution(cell: vec3<f32>, delta: vec3<f32>) -> f32 {
    let attenuation = max(0.0, SIMPLEX_RADIUS_SQUARED - dot(delta, delta));
    let attenuation_squared = attenuation * attenuation;

    return attenuation_squared * attenuation_squared * extrapolate(cell, delta);
}

fn noise(x: f32, y: f32, z: f32) -> f32 {
    const F3: f32 = 0.3333333333333333;
    const G3: f32 = 0.1666666666666667;

    let input = vec3<f32>(x, y, z);
    let skew = (input.x + input.y + input.z) * F3;
    let cell = floor(input + vec3<f32>(skew));

    let unskew = (cell.x + cell.y + cell.z) * G3;
    let x0 = input - cell + vec3<f32>(unskew);

    // Rank x0's components without control flow to select the remaining
    // two corners of this simplex.
    let greater = step(x0.yzx, x0.xyz);
    let lesser = vec3<f32>(1.0) - greater;
    let i1 = min(greater.xyz, lesser.zxy);
    let i2 = max(greater.xyz, lesser.zxy);

    let x1 = x0 - i1 + vec3<f32>(G3);
    let x2 = x0 - i2 + vec3<f32>(2.0 * G3);
    let x3 = x0 - vec3<f32>(1.0) + vec3<f32>(3.0 * G3);

    return SIMPLEX_NORMALIZATION * (
        simplex_contribution(cell, x0)
        + simplex_contribution(cell + i1, x1)
        + simplex_contribution(cell + i2, x2)
        + simplex_contribution(cell + vec3<f32>(1.0), x3)
    );
}

fn simplex_contribution_d(cell: vec3<f32>, delta: vec3<f32>) -> vec4<f32> {
    let t = SIMPLEX_RADIUS_SQUARED - dot(delta, delta);
    if t <= 0.0 {
        return vec4(0.0);
    }

    let gradient = grad_table[get_grad_table_index(cell)];
    let g_dot_d = dot(gradient, delta);
    let t2 = t * t;
    let t4 = t2 * t2;

    // d/d(delta) of t^4 * (g . delta) = t^4 * g - 8 * t^3 * (g . delta) * delta
    return vec4(t4 * g_dot_d, t4 * gradient - 8.0 * t2 * t * g_dot_d * delta);
}

/// Same noise as `noise`, plus its analytic gradient.
///
/// Returns `vec4(value, d/dx, d/dy, d/dz)`. The value is in about [-1, 1].
fn noise_d(input: vec3<f32>) -> vec4<f32> {
    const F3: f32 = 0.3333333333333333;
    const G3: f32 = 0.1666666666666667;

    let skew = (input.x + input.y + input.z) * F3;
    let cell = floor(input + vec3<f32>(skew));

    let unskew = (cell.x + cell.y + cell.z) * G3;
    let x0 = input - cell + vec3<f32>(unskew);

    let greater = step(x0.yzx, x0.xyz);
    let lesser = vec3<f32>(1.0) - greater;
    let i1 = min(greater.xyz, lesser.zxy);
    let i2 = max(greater.xyz, lesser.zxy);

    let x1 = x0 - i1 + vec3<f32>(G3);
    let x2 = x0 - i2 + vec3<f32>(2.0 * G3);
    let x3 = x0 - vec3<f32>(1.0) + vec3<f32>(3.0 * G3);

    return SIMPLEX_NORMALIZATION * (
        simplex_contribution_d(cell, x0)
        + simplex_contribution_d(cell + i1, x1)
        + simplex_contribution_d(cell + i2, x2)
        + simplex_contribution_d(cell + vec3<f32>(1.0), x3)
    );
}

fn sum(v: vec3<f32>) -> f32 {
    return v.x + v.y + v.z;
}

fn dot_self(v: vec3<f32>) -> f32 {
    return v.x * v.x + v.y * v.y + v.z * v.z;
}

fn fastfloor_i(v: f32) -> i32 { return i32(floor(v)); }

fn hash3(gx: i32, gy: i32, gz: i32) -> u32 {
    let x = u32(gx & 2047);
    let y = u32(gy & 2047);
    let z = u32(gz & 2047);

    let idx0 = (perm(x) + y) & 2047u;
    let idx1 = (perm(idx0) + z) & 2047u;
    return perm(idx1) % GRAD_TABLE_LEN;
}

fn get_grad_table_index(grid: vec3<f32>) -> u32 {
    return hash3(fastfloor_i(grid.x), fastfloor_i(grid.y), fastfloor_i(grid.z));
}

/* Legacy branch-heavy OpenSimplex evaluator. Kept temporarily while the
 * fixed-four-corner implementation above is evaluated.
fn contribute(
    delta: vec3<f32>,
    origin: vec3<f32>,
    grid: vec3<f32>,
) -> f32 {
    let shifted: vec3<f32> = origin - delta - SQUISH_POINT * sum(delta);
    let attn: f32 = 2.0 - dot_self(shifted);
    if attn > 0.0 {
        return (attn * attn * attn * attn) * extrapolate(grid + delta, shifted);
    }

    return f32(0.0);
}

struct ClosestPoint {
    score: vec2<f32>,
    point: vec2<i32>,
}

fn determine_closest_point(
    score: vec2<f32>,
    point: vec2<i32>,
    factor: vec2<i32>,
    ins: vec3<f32>,
) -> ClosestPoint {
    var score_mut = score;
    var point_mut = point;
    if ins.x >= ins.y && ins.z > ins.y {
        score_mut.y = ins.z;
        point_mut.y = factor.y;
    } else if ins.x < ins.y && ins.z > ins.x {
        score_mut.x = ins.z;
        point_mut.x = factor.x;
    }

    return ClosestPoint(score_mut, point_mut);
}

fn inside_tetrahedron_at_0_0_0(
    ins: vec3<f32>,
    in_sum: f32,
    origin: vec3<f32>,
    grid: vec3<f32>,
) -> f32 {
    // Determine which two of (0, 0, 1), (0, 1, 0), (1, 0, 0) are closest.
    let closest_point = determine_closest_point(
        vec2(ins.x, ins.y),
        vec2(1, 2),
        vec2(4, 4),
        ins,
    );

    // Now we determine the two lattice points not part of the tetrahedron that may contribute.
    // This depends on the closest two tetrahedral vertices, including (0, 0, 0)
    let value = determine_lattice_points_including_0_0_0(
        in_sum,
        closest_point.score,
        closest_point.point,
        origin,
        grid,
    );

    return value
        + contribute(vec3<f32>(0.0, 0.0, 0.0), origin, grid)
        + contribute(vec3<f32>(1.0, 0.0, 0.0), origin, grid)
        + contribute(vec3<f32>(0.0, 1.0, 0.0), origin, grid)
        + contribute(vec3<f32>(0.0, 0.0, 1.0), origin, grid);
}

fn determine_lattice_points_including_0_0_0(
    in_sum: f32,
    score_arg: vec2<f32>,
    point: vec2<i32>,
    origin: vec3<f32>,
    grid: vec3<f32>
) -> f32 {
    let wins = 1.0 - in_sum;

    var score = score_arg;

    if wins > score.x || wins > score.y {
        // (0, 0, 0) is one of the closest two tetrahedral vertices.
        // Our other closest vertex is the closest out of a and b.
        var closest: i32;
        if score.y > score.x {
            closest = point.y;
        } else {
            closest = point.x;
        };

        switch closest {
            case 1: {
                return contribute(vec3<f32>(1.0, -1.0, 0.0), origin, grid) + contribute(vec3<f32>(1.0, 0.0, -1.0), origin, grid);
            }
            case 2: {
                return contribute(vec3<f32>(-1.0, 1.0, 0.0), origin, grid) + contribute(vec3<f32>(0.0, 1.0, -1.0), origin, grid);
            }
            default: {
                return contribute(vec3<f32>(-1.0, 0.0, 1.0), origin, grid) + contribute(vec3<f32>(0.0, -1.0, 1.0), origin, grid); // closest == 4
            }
        }
    } else {
        // (0, 0, 0) is not one of the closest two tetrahedral vertices.
        // Our two extra vertices are determined by the closest two.
        let closest = point.x | point.y;
        switch closest {
            case 3: {
                return contribute(vec3<f32>(1.0, 1.0, 0.0), origin, grid) + contribute(vec3<f32>(1.0, 1.0, -1.0), origin, grid);
            }
            case 5: {
                return contribute(vec3<f32>(1.0, 0.0, 1.0), origin, grid) + contribute(vec3<f32>(1.0, -1.0, 1.0), origin, grid);
            }
            default: {
                return contribute(vec3<f32>(0.0, 1.0, 1.0), origin, grid) + contribute(vec3<f32>(-1.0, 1.0, 1.0), origin, grid); // closest == 6
            }
        }
    }
}

fn get_value(grid: vec3<f32>, origin: vec3<f32>, ins: vec3<f32>) -> f32 {
    // Sum those together to get a value that determines the region.
    var value: f32;

    let in_sum = sum(ins);

    if in_sum <= 1.0 {
        // Inside the tetrahedron (3-Simplex) at (0, 0, 0)
        value = inside_tetrahedron_at_0_0_0(ins, in_sum, origin, grid);
    }
    else if in_sum >= 2.0 {
        // Inside the tetrahedron (3-Simplex) at (1, 1, 1)
        value = inside_tetrahedron_at_1_1_1(ins, in_sum, origin, grid);
    }
    else {
        // Inside the octahedron (Rectified 3-Simplex) in between.
        value = inside_octahedron_in_between(ins, origin, grid);
    }

    return value / NORMALIZING_SCALAR;
}

fn inside_tetrahedron_at_1_1_1(
    ins: vec3<f32>,
    in_sum: f32,
    origin: vec3<f32>,
    grid: vec3<f32>,
) -> f32 {
    // Determine which two tetrahedral vertices are the closest, out of (1, 1, 0), (1, 0, 1), (0, 1, 1) but not (1, 1, 1).
    let closest_point = determine_closest_point(
        vec2(ins.x, ins.y),
        vec2(6, 5),
        vec2(3, 3),
        ins,
    );

    // Now we determine the two lattice points not part of the tetrahedron that may contribute.
    // This depends on the closest two tetrahedral vertices, including (1, 1, 1)
    let value = determine_lattice_points_including_1_1_1(
        in_sum,
        closest_point.score,
        closest_point.point,
        origin,
        grid,
    );

    return value
        + contribute(vec3<f32>(1.0, 1.0, 0.0), origin, grid)
        + contribute(vec3<f32>(1.0, 0.0, 1.0), origin, grid)
        + contribute(vec3<f32>(0.0, 1.0, 1.0), origin, grid)
        + contribute(vec3<f32>(1.0, 1.0, 1.0), origin, grid);
}

fn determine_lattice_points_including_1_1_1(
    in_sum: f32,
    score: vec2<f32>,
    point: vec2<i32>,
    origin: vec3<f32>,
    grid: vec3<f32>,
) -> f32 {
    let wins = 3.0 - in_sum;
    if wins < score.x || wins < score.y {
        // (1, 1, 1) is one of the closest two tetrahedral vertices.
        // Our other closest vertex is the closest out of a and b.
        var closest: i32;
        if score.y < score.x { closest = point.y; } else { closest = point.x; }

        switch closest {
            case 3: {
                return contribute(vec3<f32>(2.0, 1.0, 0.0), origin, grid) + contribute(vec3<f32>(1.0, 2.0, 0.0), origin, grid);
            }
            case 5: {
                return contribute(vec3<f32>(2.0, 0.0, 1.0), origin, grid) + contribute(vec3<f32>(1.0, 0.0, 2.0), origin, grid);
            }
            default: {
                return contribute(vec3<f32>(0.0, 2.0, 1.0), origin, grid) + contribute(vec3<f32>(0.0, 1.0, 2.0), origin, grid); // closest == 6
            }
        }
    } else {
        // (1, 1, 1) is not one of the closest two tetrahedral vertices.
        // Our two extra vertices are determined by the closest two.
        let closest = point.x & point.y;
        switch closest {
            case 1: {
                return contribute(vec3<f32>(1.0, 0.0, 0.0), origin, grid) + contribute(vec3<f32>(2.0, 0.0, 0.0), origin, grid);
            }
            case 2: {
                return contribute(vec3<f32>(0.0, 1.0, 0.0), origin, grid) + contribute(vec3<f32>(0.0, 2.0, 0.0), origin, grid);
            }
            default: {
                return contribute(vec3<f32>(0.0, 0.0, 1.0), origin, grid) + contribute(vec3<f32>(0.0, 0.0, 2.0), origin, grid); // closest == 4
            }
        }
    }
}

struct DetermineFurtherSideResult {
    is_further_side: vec2<bool>,
    point: vec2<i32>,
}

fn inside_octahedron_in_between(
    ins: vec3<f32>,
    origin: vec3<f32>,
    grid: vec3<f32>,
) -> f32 {
    let determine_further_side_result = determine_further_side(ins);
    let is_further_side = determine_further_side_result.is_further_side;
    let point = determine_further_side_result.point;

    // Where each of the two closest points are determines how the extra two vertices are calculated.
    var value: f32;

    if is_further_side.x == is_further_side.y {
        if is_further_side.x {
            // Both closest points on (1, 1, 1) side
            // One of the two extra points is (1, 1, 1)
            // Other extra point is based on the shared axis.
            let closest = point.x & point.y;

            let cont = contribute(vec3<f32>(1.0, 1.0, 1.0), origin, grid);

            switch closest {
                case 1: { value = cont + contribute(vec3<f32>(2.0, 0.0, 0.0), origin, grid); break; }
                case 2: { value = cont + contribute(vec3<f32>(0.0, 2.0, 0.0), origin, grid); break; }
                default: { value = cont + contribute(vec3<f32>(0.0, 0.0, 2.0), origin, grid); break; } // closest == 4
            }
        } else {
            // Both closest points on (0, 0, 0) side
            // One of the two extra points is (0, 0, 0)
            // Other extra point is based on the omitted axis.
            let closest = point.x | point.y;

            let cont = contribute(vec3<f32>(0.0, 0.0, 0.0), origin, grid);

            switch closest {
                case 3: { value = cont + contribute(vec3<f32>(1.0, 1.0, -1.0), origin, grid); break; }
                case 4: { value = cont + contribute(vec3<f32>(1.0, -1.0, 1.0), origin, grid); break; }
                default: { value = cont + contribute(vec3<f32>(-1.0, 1.0, 1.0), origin, grid); break; } // closest == 6
            }
        }
    } else {
        // One point on (0, 0, 0) side, one point on (1, 1, 1) side
        var c1: i32;
        var c2: i32;
        if is_further_side.x {
            c1 = point.x;
            c2 = point.y;
        } else {
            c1 = point.y;
            c2 = point.x;
        }

        // One contribution is a permutation of (1, 1, -1)
        // One contribution is a permutation of (0, 0, 2)
        var res: f32;

        switch c1 {
            case 3: { res = contribute(vec3<f32>(1.0, 1.0, -1.0), origin, grid); break; }
            case 5: { res = contribute(vec3<f32>(1.0, -1.0, 1.0), origin, grid); break; }
            default: { res = contribute(vec3<f32>(-1.0, 1.0, 1.0), origin, grid); break; } // c1 == 6
        }
        switch c2 {
            case 1: { value = res + contribute(vec3<f32>(2.0, 0.0, 0.0), origin, grid); break; }
            case 2: { value = res + contribute(vec3<f32>(0.0, 2.0, 0.0), origin, grid); break; }
            default: { value = res + contribute(vec3<f32>(0.0, 0.0, 2.0), origin, grid); break; } // c1 == 4
        }
    };

    return value
        + contribute(vec3<f32>(1.0, 0.0, 0.0), origin, grid)
        + contribute(vec3<f32>(0.0, 1.0, 0.0), origin, grid)
        + contribute(vec3<f32>(0.0, 0.0, 1.0), origin, grid)
        + contribute(vec3<f32>(1.0, 1.0, 0.0), origin, grid)
        + contribute(vec3<f32>(1.0, 0.0, 1.0), origin, grid)
        + contribute(vec3<f32>(0.0, 1.0, 1.0), origin, grid);
}

struct decide_between_points_inner_ret {
    score: f32,
    point: i32,
    is_further_side: bool}

fn decide_between_points_inner(p: f32, point_val: vec2<i32>) -> decide_between_points_inner_ret {
    if p > 1.0 {
        return decide_between_points_inner_ret(
            p - 1.0,
            point_val.x,
            true
        );
    }

    return decide_between_points_inner_ret(
        1.0 - p,
        point_val.y,
        false
    );
}

struct decide_between_points_ret {
    score: vec2<f32>,
    point: vec2<i32>,
    is_further_side: vec2<bool>}

fn decide_between_points(ins: vec3<f32>) -> decide_between_points_ret {
    // Decide between point (0, 0, 1) and (1, 1, 0) as closest
    let x = decide_between_points_inner(ins.x + ins.y, vec2(3, 4));
    // Decide between point (0, 1, 0) and (1, 0, 1) as closest
    let y = decide_between_points_inner(ins.x + ins.z, vec2(5, 2));

    return decide_between_points_ret(
        vec2(x.score, y.score),
        vec2(x.point, y.point),
        vec2(x.is_further_side, y.is_further_side),
    );
}

fn determine_further_side(ins: vec3<f32>) -> DetermineFurtherSideResult {
    let decide_result = decide_between_points(ins);
    let score = decide_result.score;
    var point = decide_result.point;
    var is_further_side = decide_result.is_further_side;

    // The closest out of the two (1, 0, 0) and (0, 1, 1) will replace
    // the furthest out of the two decided above, if closer.
    let p = ins.y + ins.z;
    if p > 1.0 {
        let score_value = p - 1.0;
        if score.x <= score.y && score.x < score_value {
            point.x = 6;
            is_further_side.x = true;
        } else if score.x > score.y && score.y < score_value {
            point.y = 6;
            is_further_side.y = true;
        }
    } else {
        let score_value = 1.0 - p;
        if score.x <= score.y && score.x < score_value {
            point.x = 1;
            is_further_side.x = false;
        } else if score.x > score.y && score.y < score_value {
            point.y = 1;
            is_further_side.y = false;
        }
    }

    return DetermineFurtherSideResult(
        is_further_side,
        point
    );
}
*/

fn perm(i: u32) -> u32 {
    return permutation_table[i / 4][i % 4];
}
