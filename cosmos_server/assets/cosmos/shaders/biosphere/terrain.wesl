// Terrain surface shape: how high the ground is in each direction.
//
// The planet map (see `planet_map.wesl`) gives the large-scale shape: continents, mountain ranges
// and the valleys erosion carved, lakes and rivers. This adds the detail finer than the map's
// texels (about 30 blocks): hills, crags on mountains, and river channels.
//
// Every height here is in blocks relative to sea level, and every frequency is in cycles per
// block, so terrain looks the same on every planet size.

import package::cosmos::shaders::biosphere::generation_utils::{
    noise,
    noise_d,
    terrain_seed_offset,
};

import package::cosmos::shaders::biosphere::planet_map::{
    map_height,
    map_info,
    map_point,
    nearest_river,
    RiverHit,
};

struct SurfaceShape {
    /// Distance (in blocks, measured with `lp_radius`) from the planet's center to the terrain surface in this direction.
    surface_radius: f32,
    /// Distance (measured the same way) to the surface of any water here: the sea, a lake or a river.
    water_radius: f32,
    /// Biome elevation parameter in [0, 100] (see `elevation_for_height`). 50 is sea level.
    elevation: f32,
    temperature: f32,
    humidity: f32,
    /// The rare biome patch here (see `rare_patch_at`), 0 for none.
    rare_patch: f32,
}

/// Peak amplitude of hills in the roughest regions.
const HILL_HEIGHT: f32 = 26.0;
/// Peak height of crags added on top of the map's mountains.
const CRAG_HEIGHT: f32 = 90.0;

/// Terrain stays within these bounds (see `surface_patches.wesl` and the client's quadtree).
const MAX_HEIGHT_ABOVE_SEA: f32 = 999.0;
const MAX_DEPTH_BELOW_SEA: f32 = 299.0;

/// How far a river's valley reaches beyond its banks, at most. Rivers are found through the map
/// texels around a point, which only reliably see about this far.
const MAX_VALLEY_REACH: f32 = 30.0;

/// How far below a lake's surface its rim sinks by the edge of the lake's reach on the map. Land
/// next to a lake is never lower than its surface on the map, but hills can dip this far.
const LAKE_RIM_DROP: f32 = 40.0;

/// Within this many blocks of sea level, the biome elevation parameter changes by a point per
/// block, so biomes can follow the shore. Farther up or down it's `ELEVATION_PER_BLOCK`.
///
/// Must match `biome_rules.rs`.
const SHORE_BLOCKS: f32 = 10.0;
const ELEVATION_PER_BLOCK: f32 = 0.04;
/// How far noise moves the height biomes are picked for up or down on high ground, in blocks.
const ELEVATION_WIGGLE: f32 = 30.0;

/// Beaches reach this many blocks above the sea (`BEACH_TOP` in `grass_biosphere.rs`).
const BEACH_HEIGHT: f32 = 4.0;

/// How far noise moves temperature and humidity (0 to 100) up or down, and the size of its
/// features in blocks, so biome borders aren't smooth curves.
const CLIMATE_WIGGLE: f32 = 3.0;
const CLIMATE_WIGGLE_SIZE: f32 = 400.0;

/// Rare biome patches (see `BiomeRange::rare_patch`): each kind is where its own noise field is
/// above `RARE_PATCH_THRESHOLD`, which happens in blobs a few hundred blocks across, around one per
/// `RARE_PATCH_SIZE` blocks.
const RARE_PATCH_SIZE: f32 = 1800.0;
const RARE_PATCH_THRESHOLD: f32 = 0.75;
/// How many kinds of patches there are (1 to `RARE_PATCH_KINDS`, at most 7).
const RARE_PATCH_KINDS: u32 = 4u;

/// The biome elevation parameter (0 to 100, 50 is sea level) for terrain `height` blocks above
/// sea level. Must match `elevation_for_height` in `biome_rules.rs`.
fn elevation_for_height(height: f32) -> f32 {
    let beyond = max(abs(height) - SHORE_BLOCKS, 0.0);
    let near = clamp(height, -SHORE_BLOCKS, SHORE_BLOCKS);
    return clamp(50.0 + near + sign(height) * beyond * ELEVATION_PER_BLOCK, 0.0, 100.0);
}

/// The kind of rare biome patch at `p` (seeded, see `calculate_surface`), or 0 outside patches.
fn rare_patch_at(p: vec3<f32>) -> f32 {
    let q = p * (1.0 / RARE_PATCH_SIZE);
    for (var kind = 1u; kind <= RARE_PATCH_KINDS; kind++) {
        // Each kind's field is the same noise far away, so they're unrelated.
        let o = vec3(1731.7, -913.3, 2711.9) * f32(kind) + vec3(0.0, 377.7 * f32(kind * kind), 0.0);
        if noise(q.x + o.x, q.y + o.y, q.z + o.z) >= RARE_PATCH_THRESHOLD {
            return f32(kind);
        }
    }
    return 0.0;
}

/// Plain fractal noise in about [-1, 1].
fn fbm(p: vec3<f32>, octaves: i32) -> f32 {
    var sum = 0.0;
    var amplitude = 1.0;
    var norm = 0.0;
    var frequency = 1.0;
    for (var i = 0; i < octaves; i++) {
        let q = p * frequency;
        sum += amplitude * noise(q.x, q.y, q.z);
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return sum / norm;
}

/// Removes the component of `v` along `up`, leaving the part along the planet's surface.
fn tangential(v: vec3<f32>, up: vec3<f32>) -> vec3<f32> {
    return v - up * dot(v, up);
}

/// Fractal noise whose finer octaves fade out on steep slopes of the coarser ones.
///
/// Smooth slopes and sharper ridges, which reads like weathered terrain. Only the gradient along
/// the surface counts as slope. Returns about [-1, 1].
fn eroded_fbm(p: vec3<f32>, up: vec3<f32>, octaves: i32) -> f32 {
    const SLOPE_DAMPING: f32 = 0.7;

    var sum = 0.0;
    var amplitude = 1.0;
    var norm = 0.0;
    var frequency = 1.0;
    var slope = vec3(0.0);
    for (var i = 0; i < octaves; i++) {
        let n = noise_d(p * frequency);
        slope += tangential(n.yzw, up) * amplitude;
        sum += amplitude * n.x / (1.0 + SLOPE_DAMPING * dot(slope, slope));
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return sum / norm;
}

/// Ridged multifractal noise: sharp crests, with detail concentrated near the crests. Returns about [0, 1].
fn ridged_multifractal(p: vec3<f32>, octaves: i32) -> f32 {
    var sum = 0.0;
    var amplitude = 1.0;
    var norm = 0.0;
    var frequency = 1.0;
    var weight = 1.0;
    for (var i = 0; i < octaves; i++) {
        let q = p * frequency;
        var signal = 1.0 - abs(noise(q.x, q.y, q.z));
        signal = signal * signal * weight;
        weight = clamp(signal * 1.5, 0.0, 1.0);
        sum += signal * amplitude;
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return sum / norm;
}

/// How strongly a river's valley pulls the land at its distance toward its banks: 1 at the water's
/// edge, 0 beyond the valley.
fn valley_pull(river: RiverHit) -> f32 {
    let half_width = river.width * 0.5;
    let valley = min(half_width + 4.0 + river.width * 1.5, half_width + MAX_VALLEY_REACH);
    return 1.0 - smoothstep(half_width, valley, river.distance);
}

/// Calculates the terrain surface for a direction from the planet's center.
///
/// `surface_point` must lie on the `lp_radius(p) == sea_level` surface (a direction scaled so
/// that its `lp_radius` equals the sea level). The result only depends on direction, so it can be
/// sampled on a 2D lattice and interpolated rather than evaluated for every voxel. `map` is
/// `GenerationParams::map`.
///
/// `cell` is the size of the blocks the result is drawn with (1 for real chunks, more for LODs).
/// Rivers narrower or shallower than a cell would only show up in some cells, as dashes, so they
/// get at least a cell and a half wide and over a cell deep.
fn calculate_surface(surface_point: vec3<f32>, seed: vec4<u32>, sea_level: f32, map: vec4<u32>, cell: f32) -> SurfaceShape {
    let up = normalize(surface_point);
    let p = terrain_seed_offset(seed) + surface_point;

    let point = map_point(map, up);
    let info = map_info(map, point);
    var h = map_height(map, point);

    // Hills everywhere, stronger in rough regions and on land. Finest octave is about 8 blocks.
    let land = smoothstep(-6.0, 6.0, h);
    let roughness = smoothstep(-0.45, 0.35, fbm(p * (1.0 / 1800.0) + vec3(97.0, 13.0, -340.0), 3));
    let hills = HILL_HEIGHT * mix(0.15, 1.0, roughness) * mix(0.3, 1.0, land) * eroded_fbm(p * (1.0 / 300.0), up, 6);
    h += hills;

    // Crags and ridges on the map's mountains. They scale with `mountain`, which fades smoothly to
    // exactly 0, so they never start with a step.
    if info.mountain > 0.0 {
        h += info.mountain * land * CRAG_HEIGHT * (ridged_multifractal(p * (1.0 / 380.0), 5) - 0.3);
    }

    // Lakes fill where the map's lake cover is over half. Just outside that, the ground is raised
    // to a rim a block above the water, so the water never ends in a wall where the cover drops
    // off. The rim sinks away from the lake, back into the land around it.
    // Lakes fill where the map's lake cover is over a threshold (wiggled by noise so shores
    // aren't straight). Below it, the ground is raised to a rim a block above the water, so the
    // water never ends in a wall where the cover drops off. The rim sinks back into the land
    // around it toward the edge of the lake's reach on the map.
    var water = 0.0;
    if info.lake > 0.0 {
        let threshold = 0.3 + 0.15 * noise(p.x * (1.0 / 40.0) - 71.0, p.y * (1.0 / 40.0), p.z * (1.0 / 40.0));
        if info.lake >= threshold {
            water = info.lake_level;
        } else {
            h = max(h, info.lake_level + 1.0 - LAKE_RIM_DROP * (1.0 - info.lake / threshold));
        }
    }

    // Rivers: a channel below the water surface, with banks a block above it, in a valley that
    // pulls the land around it toward the river. Banks wiggle a little so rivers aren't straight.
    let wiggle = vec3(
        noise(p.x * (1.0 / 40.0), p.y * (1.0 / 40.0), p.z * (1.0 / 40.0)),
        noise(p.x * (1.0 / 40.0) + 31.0, p.y * (1.0 / 40.0), p.z * (1.0 / 40.0)),
        noise(p.x * (1.0 / 40.0), p.y * (1.0 / 40.0) + 57.0, p.z * (1.0 / 40.0)),
    ) * 6.0;
    var river = nearest_river(map, point, up * sea_level + tangential(wiggle, up));
    if cell > 1.0 && river.width > 0.0 {
        // Capped so the river is still found reliably (see `nearest_river`).
        river.width = max(river.width, 1.5 * min(cell, 32.0));
        river.depth = max(river.depth, cell + 1.0);
    }
    let pull = valley_pull(river);
    if pull > 0.0 {
        h = mix(h, river.level + 1.0, pull);
        let half_width = river.width * 0.5;
        let channel = 1.0 - smoothstep(half_width - 1.5, half_width + 0.5, river.distance);
        h = mix(h, river.level - river.depth, channel);
        if river.distance < half_width + 0.5 {
            water = max(water, river.level);
        }
    }

    h = clamp(h, -MAX_DEPTH_BELOW_SEA, MAX_HEIGHT_ABOVE_SEA);
    // Up high, biomes are picked by whole elevation points (25 blocks each), so the treeline and
    // snowline would follow contour lines. Noise makes them ragged. It fades in well above the
    // shore, so the beaches stay put.
    let q = p * (1.0 / 60.0);
    let ragged = ELEVATION_WIGGLE * smoothstep(60.0, 140.0, h) * noise(q.x - 211.0, q.y + 47.0, q.z + 389.0);
    // Biomes follow the land's shape without its small hills, so a hill doesn't poke out of a swamp
    // or into the next biome up. Right by the shore they follow the ground itself, for beaches.
    let biome_height = h - hills * smoothstep(BEACH_HEIGHT, BEACH_HEIGHT + 16.0, h);
    let elevation = elevation_for_height(biome_height + ragged);
    // The climate is smooth across the map's texels, so biome borders would be smooth curves.
    // Noise makes them interlock.
    let c = p * (1.0 / CLIMATE_WIGGLE_SIZE);
    let temperature = info.temperature + CLIMATE_WIGGLE * noise(c.x + 91.0, c.y - 403.0, c.z + 17.0);
    let humidity = info.humidity + CLIMATE_WIGGLE * noise(c.x - 233.0, c.y + 59.0, c.z - 811.0);
    return SurfaceShape(sea_level + h, sea_level + water, elevation, temperature, humidity, rare_patch_at(p));
}
