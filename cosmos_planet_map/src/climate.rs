//! Temperature and humidity across the planet.
//!
//! The planet's poles are along its local Y axis. Temperature falls with latitude and altitude.
//! Humidity comes from the sea, carried by prevailing winds (easterly trade winds near the
//! equator, westerlies at mid latitudes, easterlies again near the poles), and is lost the farther
//! the air travels over land and the more it has to climb.

use super::{
    graph::Graph,
    noise::{Noise, exp},
};

/// Temperature and humidity parameters per texel, each 0 to 100 (the biome selection scale).
pub struct Climate {
    /// Temperature parameter per texel.
    pub temperature: Vec<f32>,
    /// Humidity parameter per texel.
    pub humidity: Vec<f32>,
}

/// How far air travels over land before losing most of its moisture, in blocks.
const DRYING_DISTANCE: f32 = 5000.0;
/// How much climbing costs most of the air's moisture, in blocks.
const DRYING_CLIMB: f32 = 350.0;
/// Temperature parameter lost per block of altitude.
const LAPSE_RATE: f32 = 0.08;
/// Passes of neighbor averaging for the altitude that cools the climate. Temperature follows the
/// height of the whole region, not each valley and ridge, so biomes don't change along every valley.
const ALTITUDE_SMOOTHING: usize = 40;
/// Passes of neighbor averaging for humidity, so biomes cover broad regions.
const HUMIDITY_SMOOTHING: usize = 40;

/// Averages each texel with its neighbors, `passes` times.
fn smooth(graph: &Graph, values: &mut Vec<f32>, passes: usize) {
    let mut smoothed = values.clone();
    for _ in 0..passes {
        for (i, out) in smoothed.iter_mut().enumerate() {
            let mut sum = values[i];
            let mut count = 1.0;
            for (n, _) in graph.neighbors_of(i) {
                sum += values[n];
                count += 1.0;
            }
            *out = sum / count;
        }
        std::mem::swap(values, &mut smoothed);
    }
}

fn piecewise(x: f32, points: &[(f32, f32)]) -> f32 {
    for pair in points.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        if x <= x1 {
            let t = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
            return y0 + (y1 - y0) * t;
        }
    }
    points.last().map(|p| p.1).unwrap_or(0.0)
}

/// How far moisture reaches inland from any shore regardless of wind, in blocks.
const SHORE_REACH: f32 = 3500.0;

/// Distance from each texel to the nearest texel in `sources`, in blocks (Dijkstra over the graph).
fn distance_to(graph: &Graph, sources: &[bool]) -> Vec<f32> {
    use std::{cmp::Ordering, collections::BinaryHeap};

    #[derive(PartialEq)]
    struct Entry(f32, u32);
    impl Eq for Entry {}
    impl Ord for Entry {
        fn cmp(&self, other: &Self) -> Ordering {
            other.0.total_cmp(&self.0).then_with(|| other.1.cmp(&self.1))
        }
    }
    impl PartialOrd for Entry {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    let mut distance = vec![f32::MAX; sources.len()];
    let mut heap = BinaryHeap::new();
    for (i, _) in sources.iter().enumerate().filter(|(_, s)| **s) {
        distance[i] = 0.0;
        heap.push(Entry(0.0, i as u32));
    }
    while let Some(Entry(d, i)) = heap.pop() {
        let i = i as usize;
        if d > distance[i] {
            continue;
        }
        for (n, step) in graph.neighbors_of(i) {
            let nd = d + step;
            if nd < distance[n] {
                distance[n] = nd;
                heap.push(Entry(nd, n as u32));
            }
        }
    }
    distance
}

/// Works out the climate from the final terrain. `ocean` marks texels under the sea, and `lake`
/// texels under lakes.
pub fn simulate(graph: &Graph, height: &[f32], ocean: &[bool], lake: &[bool], seed: u64) -> Climate {
    let water: Vec<bool> = ocean.iter().zip(lake).map(|(o, l)| *o || *l).collect();
    let shore_distance = distance_to(graph, &water);
    let temperature_noise = Noise::new(seed, 50);
    let humidity_noise = Noise::new(seed, 51);

    let texel_angle = std::f32::consts::FRAC_PI_2 / graph.grid.n as f32;
    let step = texel_angle * 2.0;
    let max_steps = ((DRYING_DISTANCE * 1.5 / graph.radius) / step).ceil().max(4.0) as usize;

    let mut temperature = Vec::with_capacity(height.len());
    let mut humidity = Vec::with_capacity(height.len());
    let mut regional_altitude: Vec<f32> = height.iter().map(|h| h.max(0.0)).collect();
    smooth(graph, &mut regional_altitude, ALTITUDE_SMOOTHING);

    for (i, &d) in graph.directions.iter().enumerate() {
        // Sine of the latitude.
        let latitude = d[1].abs();
        let altitude = height[i].max(0.0);

        let t = 95.0 - 85.0 * latitude * latitude.sqrt() - LAPSE_RATE * regional_altitude[i]
            + 6.0 * temperature_noise.fbm([d[0] * 4.0, d[1] * 4.0, d[2] * 4.0], 3);
        temperature.push(t.clamp(0.0, 100.0));

        let moisture = if water[i] {
            1.0
        } else {
            // East, along the surface.
            let east_len = (d[2] * d[2] + d[0] * d[0]).sqrt();
            let east = if east_len > 1e-4 {
                [d[2] / east_len, 0.0, -d[0] / east_len]
            } else {
                [1.0, 0.0, 0.0]
            };
            // Which way the wind comes from: east in the tropics and polar regions, west in between.
            let from_west = latitude > 0.5 && latitude < 0.866;
            let upwind = if from_west { [-east[0], -east[1], -east[2]] } else { east };

            let mut position = d;
            let mut previous_height = altitude;
            let mut climb = 0.0;
            let mut travelled = 0.0;
            // Air that never reached the sea still carries some moisture from plants and soil.
            let mut source = 0.3;
            for _ in 0..max_steps {
                position = [
                    position[0] + upwind[0] * step,
                    position[1] + upwind[1] * step,
                    position[2] + upwind[2] * step,
                ];
                travelled += step * graph.radius;
                let texel = graph.grid.texel_of(position);
                // Only the sea feeds the winds; lakes are too small to leave a trail.
                if ocean[texel] {
                    source = 1.0;
                    break;
                }
                let h = height[texel].max(0.0);
                // The air blows from here toward the texel, so it climbs where the texel side is higher.
                climb += (previous_height - h).max(0.0);
                previous_height = h;
            }
            let carried = source * exp(-travelled / DRYING_DISTANCE) * exp(-climb / DRYING_CLIMB);
            let nearby = 0.8 * exp(-shore_distance[i] / SHORE_REACH);
            carried.max(nearby)
        };

        // Rising air keeps the equator wet; sinking air dries the subtropics.
        let band = piecewise(
            latitude,
            &[(0.0, 1.0), (0.2, 0.95), (0.45, 0.5), (0.6, 0.85), (0.8, 0.8), (1.0, 0.5)],
        );
        let h = 100.0 * moisture * band + 8.0 * humidity_noise.fbm([d[0] * 5.0, d[1] * 5.0, d[2] * 5.0], 3);
        humidity.push(h.clamp(0.0, 100.0));
    }

    // Smooth out streaks from marching along single lines, and small wet and dry spots.
    smooth(graph, &mut humidity, HUMIDITY_SMOOTHING);

    Climate { temperature, humidity }
}
