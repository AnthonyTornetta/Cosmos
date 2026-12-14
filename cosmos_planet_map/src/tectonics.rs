//! Tectonic plates: where continents and oceans are, and where mountains get pushed up.

use super::{
    graph::Graph,
    noise::{Noise, Rng, exp, smoothstep},
};

/// Height of continental interiors before erosion, in blocks above sea level.
const LOWLAND_HEIGHT: f32 = 45.0;
/// Depth of the continental shelf just off the coast.
const SHELF_DEPTH: f32 = 20.0;
/// Extra depth of the open ocean beyond the shelf.
const ABYSS_DEPTH: f32 = 200.0;
/// Height of the tallest mountain belts before erosion.
pub const MOUNTAIN_HEIGHT: f32 = 330.0;
/// How much taller than the rest the rare massifs make a mountain belt (1 doubles it).
const MASSIF_BOOST: f32 = 2.0;

/// The result of the plate simulation, per texel.
pub struct Tectonics {
    /// Terrain height before erosion, in blocks relative to sea level.
    pub height: Vec<f32>,
    /// How strongly plates push this texel up, 0 to 1. Mountains erode where this is low and
    /// keep their height where it's high.
    pub mountain: Vec<f32>,
    /// How fast the land here is pushed up while it erodes: `mountain`, raised further in massifs.
    pub uplift: Vec<f32>,
}

struct Plate {
    center: [f32; 3],
    continental: bool,
    /// The plate rotates around this axis; its length is the speed.
    spin: [f32; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    scale(a, 1.0 / dot(a, a).sqrt())
}

/// A bump that is 1 at `x = center` and falls off over `width`.
fn bump(x: f32, center: f32, width: f32) -> f32 {
    let t = (x - center) / width;
    exp(-t * t)
}

/// Lays out plates and works out the terrain they create.
pub fn simulate(graph: &Graph, seed: u64) -> Tectonics {
    let mut rng = Rng::new(seed, 1);

    let plate_count = rng.range_usize(9, 15);
    // About 40% of plates carry continents, but always at least two and at least two oceans.
    let continental_count = ((plate_count as f32 * 0.4) as usize).clamp(2, plate_count - 2);
    let mut plates: Vec<Plate> = (0..plate_count)
        .map(|k| Plate {
            center: rng.unit_vector(),
            continental: k < continental_count,
            spin: scale(rng.unit_vector(), rng.range(0.4, 1.0)),
        })
        .collect();
    // Plates were made continental in creation order, so shuffle which ones are.
    for k in (1..plates.len()).rev() {
        let other = rng.range_usize(0, k + 1);
        let swap = plates[k].continental;
        plates[k].continental = plates[other].continental;
        plates[other].continental = swap;
    }

    let warp = [Noise::new(seed, 10), Noise::new(seed, 11), Noise::new(seed, 12)];
    let continent_noise = Noise::new(seed, 13);
    let detail_noise = Noise::new(seed, 14);
    let belt_noise = Noise::new(seed, 15);
    let massif_noise = Noise::new(seed, 16);

    // Width of plate-boundary features (mountain belts, trenches, rifts) in radians: roughly 600
    // blocks on big planets, but a larger share of small planets so they still get ranges.
    let width = (700.0 / graph.radius).clamp(0.07, 0.3);

    let len = graph.directions.len();
    let mut height = Vec::with_capacity(len);
    let mut mountain = Vec::with_capacity(len);
    let mut uplift_rate = Vec::with_capacity(len);

    for &direction in &graph.directions {
        // Plate edges follow warped directions so they wiggle instead of being straight Voronoi edges.
        let w1 = [
            warp[0].fbm(scale(direction, 2.0), 3),
            warp[1].fbm(scale(direction, 2.0), 3),
            warp[2].fbm(scale(direction, 2.0), 3),
        ];
        let w2 = [
            warp[0].fbm(scale(direction, 9.0), 2),
            warp[1].fbm(scale(direction, 9.0), 2),
            warp[2].fbm(scale(direction, 9.0), 2),
        ];
        let d = normalize(add(direction, add(scale(w1, 0.22), scale(w2, 0.04))));

        // The plate this texel is on, and the closest boundary to another plate.
        let mut own = 0;
        for (k, plate) in plates.iter().enumerate() {
            if dot(d, plate.center) > dot(d, plates[own].center) {
                own = k;
            }
        }
        let mut boundary = f32::MAX;
        let mut other = own;
        for (k, plate) in plates.iter().enumerate() {
            if k == own {
                continue;
            }
            let between = sub(plates[own].center, plate.center);
            let distance = dot(d, between) / dot(between, between).sqrt();
            if distance < boundary {
                boundary = distance;
                other = k;
            }
        }
        let a = &plates[own];
        let b = &plates[other];

        // How fast the plates move toward each other across the boundary (negative: apart).
        // The direction along the surface toward the other plate's center.
        let toward_other = {
            let t = sub(b.center, scale(d, dot(d, b.center)));
            let len = dot(t, t).sqrt();
            if len > 1e-6 { scale(t, 1.0 / len) } else { [0.0; 3] }
        };
        let relative_velocity = sub(cross(a.spin, d), cross(b.spin, d));
        let convergence = dot(relative_velocity, toward_other);

        // Continents: the plate's type, blended with its neighbor's near the boundary so
        // coastlines don't trace plate edges, and broken up by noise into bays and islands.
        let own_type = if a.continental { 1.0 } else { -1.0 };
        let other_type = if b.continental { 1.0 } else { -1.0 };
        let blend = smoothstep(0.0, 0.25, boundary);
        let mut continent = (own_type * blend + 0.5 * (own_type + other_type) * (1.0 - blend)) * 0.55
            + continent_noise.fbm(scale(direction, 2.5), 5) * 0.75
            - 0.1;

        // Plate boundary features.
        let mut uplift = 0.0;
        let mut extra = 0.0;
        let squeeze = smoothstep(0.05, 0.6, convergence);
        let pull = smoothstep(0.05, 0.6, -convergence);
        match (a.continental, b.continental) {
            (true, true) => {
                // Colliding continents raise a wide belt on both sides.
                uplift += squeeze * bump(boundary, 0.0, width);
                continent += squeeze * bump(boundary, 0.0, width * 1.5) * 0.5;
                // Splitting continents open a rift valley.
                extra -= pull * 60.0 * bump(boundary, 0.0, width * 0.3);
            }
            (true, false) => {
                // Ocean diving under a continent: a coastal range just inland.
                uplift += squeeze * bump(boundary, width * 0.5, width * 0.6);
                continent += squeeze * bump(boundary, width * 0.4, width) * 0.6;
            }
            (false, true) => {
                // ...and an ocean trench offshore.
                extra -= squeeze * 120.0 * bump(boundary, 0.0, width * 0.25);
            }
            (false, false) => {
                // Colliding oceans make a volcanic island arc on one of them.
                if own < other {
                    uplift += squeeze * 0.75 * bump(boundary, width * 0.3, width * 0.25);
                    continent += squeeze * 0.9 * bump(boundary, width * 0.3, width * 0.25);
                }
                // Mid-ocean ridges where they split.
                extra += pull * 50.0 * bump(boundary, 0.0, width * 0.4);
            }
        }

        // Belts vary in strength along their length, so ranges have high and low stretches.
        let belt = 0.55 + 0.45 * belt_noise.fbm(scale(direction, 6.0), 3);
        let uplift = (uplift * belt).clamp(0.0, 1.0);

        let base = if continent >= 0.0 {
            LOWLAND_HEIGHT * smoothstep(0.0, 0.35, continent) + 2.0
        } else {
            -SHELF_DEPTH * smoothstep(0.0, 0.06, -continent) - ABYSS_DEPTH * smoothstep(0.06, 0.45, -continent)
        };
        // Broad rolling relief across continents, which erosion turns into drainage basins.
        let rolling = detail_noise.fbm(scale(direction, 12.0), 4) * 35.0 * smoothstep(0.0, 0.2, continent);

        let land = smoothstep(-0.05, 0.05, continent);
        // A few stretches of the belts rise into massifs, much taller than other ranges. The noise
        // only gets this high in a small part of the planet, so most belts never reach one.
        let massif = smoothstep(0.25, 0.6, massif_noise.fbm(scale(direction, 3.0), 3));
        let boost = 1.0 + MASSIF_BOOST * massif;
        let h = base + rolling + extra + uplift * MOUNTAIN_HEIGHT * boost * land;
        height.push(h);
        mountain.push(uplift * land);
        uplift_rate.push(uplift * land * boost);
    }

    Tectonics {
        height,
        mountain,
        uplift: uplift_rate,
    }
}
