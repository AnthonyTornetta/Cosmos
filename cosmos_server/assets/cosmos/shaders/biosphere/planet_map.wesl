// Reads the planet map: a coarse cube map of the planet's whole surface, made once per planet on
// the CPU (`cosmos_core/src/structure/planet/generation/planet_map`).
//
// The map's layout must match `generator/cube.rs`, and its buffers `planet_map/gpu.rs`.

import package::cosmos::shaders::biosphere::surface_lattice::{
    face_coords,
    lattice_face,
};

struct MapTexel {
    /// Terrain height, in blocks above sea level.
    height: f32,
    /// Lake surface in blocks above sea level, or 0.
    water: f32,
    /// temperature | humidity << 8 | mountain << 16 | flags << 24
    packed: u32,
    /// The two nearest river segments (from different stretches of river), or `NO_RIVER`.
    river_a: u32,
    river_b: u32,
}

struct RiverSegment {
    /// xyz: upstream end, on the sea-level sphere. w: water level there.
    start: vec4<f32>,
    /// xyz: downstream end. w: water level there.
    end: vec4<f32>,
    /// x: width, y: depth, z: the downstream segment, w: the main upstream segment (both
    /// bit-cast `u32`s, `NO_RIVER` if none).
    size: vec4<f32>,
}

@group(0) @binding(6) var<storage, read> map_texels: array<MapTexel>;
@group(0) @binding(7) var<storage, read> map_rivers: array<RiverSegment>;

const NO_RIVER: u32 = 0xffffffffu;
/// Texels stored around each face, copied from its neighbors.
const BORDER: i32 = 2;
const WARP_CENTER_SLOPE: f32 = 0.7853982;

/// References the map buffers without changing anything. See `touch_noise_tables`.
fn touch_planet_map() -> u32 {
    return map_texels[0].packed + u32(map_rivers[0].size.x);
}

fn warp(s: f32) -> f32 {
    return s * (WARP_CENTER_SLOPE + (1.0 - WARP_CENTER_SLOPE) * s * s);
}

/// Inverse of `warp`: face plane coordinate -> grid coordinate.
fn unwarp(u: f32) -> f32 {
    var s = u;
    for (var i = 0; i < 6; i++) {
        let slope = WARP_CENTER_SLOPE + 3.0 * (1.0 - WARP_CENTER_SLOPE) * s * s;
        s -= (warp(s) - u) / slope;
    }
    return s;
}

/// Where a direction falls on the map.
struct MapPoint {
    face: u32,
    /// Continuous texel coordinates on the face: texel i's center is at i.
    texel: vec2<f32>,
}

/// `map` is `GenerationParams::map`: x = first texel, y = texels per face side, z = first river segment.
fn map_point(map: vec4<u32>, direction: vec3<f32>) -> MapPoint {
    let face = lattice_face(direction);
    let c = face_coords(direction, face);
    let s = vec2(unwarp(c.x), unwarp(c.y));
    return MapPoint(face, (s + 1.0) * 0.5 * f32(map.y) - 0.5);
}

fn map_texel(map: vec4<u32>, face: u32, i: vec2<i32>) -> MapTexel {
    let w = i32(map.y) + 2 * BORDER;
    let c = clamp(i + BORDER, vec2(0), vec2(w - 1));
    return map_texels[map.x + u32((i32(face) * w + c.y) * w + c.x)];
}

fn bspline_weights(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    let u = 1.0 - t;
    return vec4(
        u * u * u,
        3.0 * t3 - 6.0 * t2 + 4.0,
        -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0,
        t3,
    ) * (1.0 / 6.0);
}

/// Terrain height (blocks above sea level), smoothly interpolated with a cubic B-spline.
fn map_height(map: vec4<u32>, point: MapPoint) -> f32 {
    let base = floor(point.texel);
    let t = point.texel - base;
    let origin = vec2<i32>(base) - 1;
    let wx = bspline_weights(t.x);
    let wy = bspline_weights(t.y);

    var sum = 0.0;
    for (var j = 0; j < 4; j++) {
        var row = 0.0;
        for (var i = 0; i < 4; i++) {
            row += wx[i] * map_texel(map, point.face, origin + vec2(i, j)).height;
        }
        sum += wy[j] * row;
    }
    return sum;
}

struct MapInfo {
    temperature: f32,
    humidity: f32,
    /// 0 to 1.
    mountain: f32,
    /// Lake surface nearby (blocks above sea level), or 0.
    water: f32,
}

fn unpack_info(packed: u32) -> vec3<f32> {
    return vec3(f32(packed & 0xffu), f32((packed >> 8u) & 0xffu), f32((packed >> 16u) & 0xffu) / 255.0);
}

/// Climate and mountainness (bilinear), and the highest lake surface among the nearest texels.
fn map_info(map: vec4<u32>, point: MapPoint) -> MapInfo {
    let base = floor(point.texel);
    let t = point.texel - base;
    let i = vec2<i32>(base);
    let a = map_texel(map, point.face, i);
    let b = map_texel(map, point.face, i + vec2(1, 0));
    let c = map_texel(map, point.face, i + vec2(0, 1));
    let d = map_texel(map, point.face, i + vec2(1, 1));
    let info = mix(
        mix(unpack_info(a.packed), unpack_info(b.packed), t.x),
        mix(unpack_info(c.packed), unpack_info(d.packed), t.x),
        t.y,
    );
    let water = max(max(a.water, b.water), max(c.water, d.water));
    return MapInfo(info.x, info.y, info.z, water);
}

struct RiverHit {
    /// Distance to the river's center line in blocks (very large if there's no river nearby).
    distance: f32,
    /// Water surface at the closest point, blocks above sea level.
    level: f32,
    width: f32,
    depth: f32,
}

/// The nearest river to `position` (a point on the sea-level sphere, in blocks), among the
/// segments the texels around it point to.
fn nearest_river(map: vec4<u32>, point: MapPoint, position: vec3<f32>) -> RiverHit {
    var hit = RiverHit(1e9, 0.0, 0.0, 0.0);
    let center = vec2<i32>(floor(point.texel + 0.5));
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let texel = map_texel(map, point.face, center + vec2(i, j));
            hit = closer_river_stretch(hit, texel.river_a, position);
            hit = closer_river_stretch(hit, texel.river_b, position);
        }
    }
    return hit;
}

/// `hit`, or segment `index` or the segments just up and downstream of it if closer.
///
/// A texel only records the segment closest to its center, but a point in between texels can be
/// closer to the next segment along the same river.
fn closer_river_stretch(hit: RiverHit, index: u32, position: vec3<f32>) -> RiverHit {
    if index == NO_RIVER {
        return hit;
    }
    let size = map_rivers[index].size;
    var result = closer_river(hit, index, position);
    result = closer_river(result, bitcast<u32>(size.z), position);
    result = closer_river(result, bitcast<u32>(size.w), position);
    return result;
}

/// `hit`, or segment `index` if it's closer to `position`.
fn closer_river(hit: RiverHit, index: u32, position: vec3<f32>) -> RiverHit {
    if index == NO_RIVER {
        return hit;
    }
    let segment = map_rivers[index];
    let ab = segment.end.xyz - segment.start.xyz;
    let ap = position - segment.start.xyz;
    let t = clamp(dot(ap, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    let distance = length(ap - ab * t);
    if distance < hit.distance {
        return RiverHit(distance, mix(segment.start.w, segment.end.w, t), segment.size.x, segment.size.y);
    }
    return hit;
}
