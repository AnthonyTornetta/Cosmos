// Terrain surface shape: how high the ground is in each direction.
//
// Every height here is in blocks relative to sea level, and every frequency except the continents'
// is in cycles per block, so terrain looks the same on every planet size. The surface is built from a few broad weights
// (continent, mountain belts, roughness, rivers) that each decide where one kind of detail goes.

import package::cosmos::shaders::biosphere::generation_utils::{
    noise,
    noise_d,
    terrain_seed_offset,
};

struct SurfaceShape {
    /// Distance (in blocks, measured with `lp_radius`) from the planet's center to the terrain surface in this direction.
    surface_radius: f32,
    /// Biome elevation parameter in [0, 100]. 50 is sea level, and each point is 20 blocks.
    elevation: f32,
    /// The seeded noise-domain point this direction was sampled at.
    sample_point: vec3<f32>,
}

/// How deep the continental shelf gets, just off the coast.
const SHELF_DEPTH: f32 = 20.0;
/// Extra depth of the open ocean beyond the shelf.
const ABYSS_DEPTH: f32 = 220.0;
/// Height that continental interiors rise to, before hills and mountains.
const LOWLAND_HEIGHT: f32 = 50.0;
/// Peak amplitude of hills in the roughest regions.
const HILL_HEIGHT: f32 = 60.0;
/// Peak height added by mountain belts.
const MOUNTAIN_HEIGHT: f32 = 300.0;

/// Wavelength of the continent noise, as a multiple of the sea level radius.
const CONTINENT_SCALE: f32 = 0.85;
/// How far above zero the continent noise must be for land. Higher means less land.
const LAND_THRESHOLD: f32 = 0.04;

/// Elevation-parameter points per block of height (see `SurfaceShape::elevation`).
const ELEVATION_PER_BLOCK: f32 = 0.05;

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

/// Offset applied to the sample point before anything else, so coastlines and ridges bend naturally.
fn domain_warp(p: vec3<f32>) -> vec3<f32> {
    const FREQUENCY: f32 = 1.0 / 1500.0;
    const AMOUNT: f32 = 350.0;
    return vec3(
        fbm(p * FREQUENCY + vec3(31.7, 0.0, 0.0), 3),
        fbm(p * FREQUENCY + vec3(0.0, 57.3, 0.0), 3),
        fbm(p * FREQUENCY + vec3(0.0, 0.0, 83.9), 3),
    ) * AMOUNT;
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

/// Calculates the terrain surface for a direction from the planet's center.
///
/// `surface_point` must lie on the `lp_radius(p) == sea_level` surface (a direction scaled so
/// that its `lp_radius` equals the sea level). The result only depends on direction, so it can be
/// sampled on a 2D lattice and interpolated rather than evaluated for every voxel.
fn calculate_surface(surface_point: vec3<f32>, seed: vec4<u32>, sea_level: f32) -> SurfaceShape {
    let up = normalize(surface_point);
    let p = terrain_seed_offset(seed) + surface_point;
    // Large-scale shapes (coastlines, belts, regions) are warped so they bend naturally. Local
    // detail is not: warping it smears hills into streaks.
    let q = p + domain_warp(p);

    // Continents. `continent` is 0 at the coast, positive inland and negative at sea. Their size
    // scales with the planet so every planet gets a similar number of continents; everything else
    // is in absolute blocks.
    let continent = fbm(q * (1.0 / (CONTINENT_SCALE * sea_level)), 5) - LAND_THRESHOLD;
    let inland = smoothstep(0.02, 0.3, continent);

    let ocean_floor = -SHELF_DEPTH * smoothstep(0.0, 0.05, -continent) - ABYSS_DEPTH * smoothstep(0.05, 0.3, -continent);
    // Rises quickly just inland, then levels off, so beaches stay narrow.
    let rise = 1.0 - smoothstep(0.0, 0.45, continent);
    let lowland = LOWLAND_HEIGHT * (1.0 - rise * rise);
    var h = select(lowland, ocean_floor, continent < 0.0);

    // Mountain belts: narrow bands along the zero lines of a broad noise field form connected
    // chains, and a second field decides which chains are raised at all.
    let chain = 1.0 - smoothstep(0.03, 0.22, abs(fbm(q * (1.0 / 2400.0) + vec3(-217.0, 401.0, 59.0), 3)));
    let raised = smoothstep(-0.15, 0.3, fbm(q * (1.0 / 5000.0) + vec3(611.0, -83.0, 271.0), 2));
    let belt = chain * raised * inland;
    if belt > 0.001 {
        let peaks = ridged_multifractal(p * (1.0 / 700.0), 6);
        h += belt * (0.12 + 0.88 * peaks) * MOUNTAIN_HEIGHT;
    }

    // Hills everywhere, stronger in rough regions and on land. Finest octave is about 8 blocks.
    let roughness = smoothstep(-0.45, 0.35, fbm(q * (1.0 / 1800.0) + vec3(97.0, 13.0, -340.0), 3));
    let hill_amount = HILL_HEIGHT * mix(0.12, 1.0, roughness) * mix(0.35, 1.0, smoothstep(-0.05, 0.05, continent));
    h += hill_amount * eroded_fbm(p * (1.0 / 520.0), up, 7);

    // Rivers follow zero lines of a noise field. Dividing the noise value by its gradient gives
    // the distance to the line in blocks, so channels have a real width.
    const RIVER_FREQUENCY: f32 = 1.0 / 1700.0;
    let river_noise = noise_d(q * RIVER_FREQUENCY + vec3(-421.0, 173.0, 89.0));
    let river_slope = length(tangential(river_noise.yzw, up)) * RIVER_FREQUENCY;
    let river_distance = abs(river_noise.x) / max(river_slope, 1e-6);
    let has_rivers = smoothstep(0.0, 0.3, fbm(q * (1.0 / 4000.0) + vec3(5.0, 777.0, -91.0), 2));
    let river = has_rivers * smoothstep(0.0, 0.08, continent) * (1.0 - belt);

    // A broad valley lowers the land toward the river everywhere along it...
    let valley = river * (1.0 - smoothstep(16.0, 180.0, river_distance));
    h -= valley * 0.6 * max(h, 0.0);
    // ...and where the valley floor is low enough, a water channel is cut just below sea level.
    // Uplands keep dry valleys rather than canyons cut all the way down to the sea.
    let channel = river * (1.0 - smoothstep(3.0, 12.0, river_distance)) * (1.0 - smoothstep(8.0, 30.0, h));
    h = mix(h, min(h, -3.0), channel);

    let elevation = clamp(50.0 + h * ELEVATION_PER_BLOCK, 0.0, 100.0);
    return SurfaceShape(sea_level + h, elevation, p);
}
