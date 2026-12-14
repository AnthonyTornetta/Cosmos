// Per-chunk 2D lattice of terrain surface samples.
//
// The terrain surface only depends on direction from the planet's center, so instead of evaluating
// the (expensive) surface function for every voxel, the first compute pass evaluates it on a lattice
// of directions covering each chunk, and the second pass bilinearly interpolates that lattice for
// each voxel.
//
// Directions are parameterized like a cube map: a direction belongs to the face of its largest
// absolute component, and its coordinates on that face are the other two components divided by
// that largest one (so each lies in [-1, 1]). Lattice nodes sit at integer multiples of a spacing
// that only depends on the chunk's scale, the sea level, and a power-of-two level, so neighboring
// chunks that use the same level share node positions exactly.

import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    lp_radius,
};

/// Number of lattice nodes along each side of one face of a chunk's lattice.
///
/// Must match `SURFACE_LATTICE_SIZE` in `cosmos_core/src/structure/planet/generation/terrain_generation.rs`.
const LATTICE_SIZE: u32 = 72;
const N_FACES: u32 = 6;
const LATTICE_NODES_PER_CHUNK: u32 = N_FACES * LATTICE_SIZE * LATTICE_SIZE;
/// Lattice nodes for every chunk in a dispatch (32 chunks; must match `N_CHUNKS`). Tree anchors
/// (see `trees.wesl`) are stored in `columns` after these.
const SURFACE_LATTICE_NODES: u32 = 32u * LATTICE_NODES_PER_CHUNK;

const CHUNK_DIMENSIONS_F32: f32 = 32.0;
/// Each level doubles the node spacing. Coarser levels are only used when a chunk covers too many
/// directions for the finest level (chunks far below the surface, or chunks containing the center).
const MAX_LATTICE_LEVEL: u32 = 24;

struct SurfaceNode {
    /// `lp_radius` of the terrain surface in this direction.
    surface_radius: f32,
    temperature: f32,
    humidity: f32,
    elevation: f32,
    /// `lp_radius` of the surface of any water (sea, lake or river) in this direction.
    water_radius: f32,
    /// Only used by surface patches: the species of the tree canopy covering the column (see
    /// `trees.wesl`), or 0 for none.
    trees: f32,
    /// The rare biome patch this direction is in (see `rare_patch_at` in `terrain.wesl`), 0 for none.
    rare_patch: f32,
}

@group(0) @binding(5) var<storage, read_write> columns: array<SurfaceNode>;

struct FaceFootprint {
    valid: bool,
    /// Global lattice index of this footprint's first node.
    origin: vec2<i32>,
    /// Number of nodes used along each axis (at most `LATTICE_SIZE`).
    size: vec2<u32>,
    /// Distance between nodes in face coordinates.
    spacing: f32,
}

/// Reorders `p` into (u, v, a), where `a` is the component along `axis`.
fn to_face_space(p: vec3<f32>, axis: u32) -> vec3<f32> {
    switch axis {
        case 0u: {
            return vec3(p.y, p.z, p.x);
        }
        case 1u: {
            return vec3(p.z, p.x, p.y);
        }
        default: {
            return p;
        }
    }
}

/// Inverse of `to_face_space`.
fn from_face_space(q: vec3<f32>, axis: u32) -> vec3<f32> {
    switch axis {
        case 0u: {
            return vec3(q.z, q.x, q.y);
        }
        case 1u: {
            return vec3(q.y, q.z, q.x);
        }
        default: {
            return q;
        }
    }
}

/// The height `h` along the face axis where `lp_radius(u, v, h) == radius`, or 0 if this
/// column never reaches that radius.
fn height_at_radius(u: f32, v: f32, radius: f32) -> f32 {
    let ru = abs(u) / radius;
    let rv = abs(v) / radius;
    let ru2 = ru * ru;
    let rv2 = rv * rv;
    let ru10 = ru2 * ru2 * ru2 * ru2 * ru2;
    let rv10 = rv2 * rv2 * rv2 * rv2 * rv2;
    let rest = 1.0 - ru10 - rv10;
    if rest <= 0.0 {
        return 0.0;
    }
    // Same exp2/log2 form as lp_radius (pow() has crashed RADV's compiler).
    return radius * exp2(log2(rest) * 0.1);
}

/// Faces are numbered +X, -X, +Y, -Y, +Z, -Z.
fn face_axis(face: u32) -> u32 {
    return face / 2u;
}

fn face_sign(face: u32) -> f32 {
    return select(-1.0, 1.0, face % 2u == 0u);
}

/// The lattice face a point is sampled from: the axis of its largest absolute component.
fn lattice_face(p: vec3<f32>) -> u32 {
    let a = abs(p);
    var axis = 2u;
    if a.x >= a.y && a.x >= a.z {
        axis = 0u;
    } else if a.y >= a.z {
        axis = 1u;
    }

    let q = to_face_space(p, axis);
    return axis * 2u + select(1u, 0u, q.z >= 0.0);
}

/// Cube-map coordinates of `p` on `face`.
fn face_coords(p: vec3<f32>, face: u32) -> vec2<f32> {
    let q = to_face_space(p, face_axis(face));
    let a = q.z * face_sign(face);
    if a <= 0.0 {
        return vec2(0.0);
    }
    return q.xy / a;
}

fn interval_abs_min(lo: f32, hi: f32) -> f32 {
    if lo <= 0.0 && hi >= 0.0 {
        return 0.0;
    }
    return min(abs(lo), abs(hi));
}

/// Works out which lattice nodes of `face` a chunk needs.
///
/// Both compute passes call this with the same inputs, so they always agree on the layout. The
/// chunk's bounds are padded by two voxels: the voxel pass samples the voxel above each voxel,
/// and the surface's slope one voxel to either side of that.
fn face_footprint(param: GenerationParams, face: u32) -> FaceFootprint {
    var result = FaceFootprint(false, vec2(0), vec2(0u), 1.0);

    let scale = param.scale.x;
    let lo_world = param.chunk_coords.xyz - vec3(2.0 * scale);
    let hi_world = param.chunk_coords.xyz + vec3((CHUNK_DIMENSIONS_F32 + 1.0) * scale);

    let axis = face_axis(face);
    let sign = face_sign(face);
    let lo_q = to_face_space(lo_world, axis);
    let hi_q = to_face_space(hi_world, axis);

    // Distance along this face's outward normal.
    let a_lo = min(lo_q.z * sign, hi_q.z * sign);
    let a_hi = max(lo_q.z * sign, hi_q.z * sign);
    if a_hi <= 0.0 {
        return result;
    }

    // A face only owns points whose outward component is the largest (ties included).
    if a_hi < max(interval_abs_min(lo_q.x, hi_q.x), interval_abs_min(lo_q.y, hi_q.y)) {
        return result;
    }

    var c_min = vec2(-1.0);
    var c_max = vec2(1.0);
    if a_lo > 0.0 {
        c_min = max(c_min, min(lo_q.xy / a_lo, lo_q.xy / a_hi));
        c_max = min(c_max, max(hi_q.xy / a_lo, hi_q.xy / a_hi));
    }
    if any(c_min > c_max) {
        return result;
    }

    // At level 0, neighboring nodes are about one voxel apart at sea level.
    var spacing = scale / param.sea_level.x;
    for (var level = 0u; level < MAX_LATTICE_LEVEL; level++) {
        let first = floor(c_min / spacing);
        let last = floor(c_max / spacing);
        // +2: one for the inclusive range, one for the far side of the last cell.
        let size = last - first + 2.0;
        if size.x <= f32(LATTICE_SIZE) && size.y <= f32(LATTICE_SIZE) {
            result.valid = true;
            result.origin = vec2<i32>(first);
            result.size = vec2<u32>(size);
            result.spacing = spacing;
            return result;
        }
        spacing *= 2.0;
    }

    return result;
}

fn lattice_index(chunk: u32, face: u32, node: vec2<u32>) -> u32 {
    return ((chunk * N_FACES + face) * LATTICE_SIZE + node.y) * LATTICE_SIZE + node.x;
}

/// The point on the sea-level surface (`lp_radius == sea_level`) in the direction of a lattice node.
fn lattice_node_surface_point(param: GenerationParams, face: u32, footprint: FaceFootprint, node: vec2<u32>) -> vec3<f32> {
    let c = vec2<f32>(footprint.origin + vec2<i32>(node)) * footprint.spacing;
    let direction = from_face_space(vec3(c, face_sign(face)), face_axis(face));
    return direction * (param.sea_level.x / lp_radius(direction));
}

fn mix_nodes(a: SurfaceNode, b: SurfaceNode, t: f32) -> SurfaceNode {
    return SurfaceNode(
        mix(a.surface_radius, b.surface_radius, t),
        mix(a.temperature, b.temperature, t),
        mix(a.humidity, b.humidity, t),
        mix(a.elevation, b.elevation, t),
        mix(a.water_radius, b.water_radius, t),
        0.0,
        // A kind of patch, so not blended: the nearer node's.
        select(a.rare_patch, b.rare_patch, t >= 0.5),
    );
}

/// Bilinearly interpolates the surface lattice of `chunk` in the direction of `p`.
///
/// `p` must be within the chunk's bounds (padded by two voxels), relative to the planet's center.
fn sample_surface(param: GenerationParams, chunk: u32, p: vec3<f32>) -> SurfaceNode {
    let face = lattice_face(p);
    let footprint = face_footprint(param, face);
    if !footprint.valid {
        // Unreachable for points inside the chunk. Treat as air rather than reading another chunk's data.
        return SurfaceNode(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    }

    let f = face_coords(p, face) / footprint.spacing - vec2<f32>(footprint.origin);
    let max_cell = max(vec2<f32>(footprint.size) - 2.0, vec2(0.0));
    let cell = clamp(floor(f), vec2(0.0), max_cell);
    let t = clamp(f - cell, vec2(0.0), vec2(1.0));
    let i = vec2<u32>(cell);

    let n00 = columns[lattice_index(chunk, face, i)];
    let n10 = columns[lattice_index(chunk, face, i + vec2(1u, 0u))];
    let n01 = columns[lattice_index(chunk, face, i + vec2(0u, 1u))];
    let n11 = columns[lattice_index(chunk, face, i + vec2(1u, 1u))];

    return mix_nodes(mix_nodes(n00, n10, t.x), mix_nodes(n01, n11, t.x), t.y);
}
