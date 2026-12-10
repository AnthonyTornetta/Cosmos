//! Water on the planet map: drainage, erosion, lakes and rivers.

use std::{cmp::Ordering, collections::BinaryHeap};

use super::{
    graph::{Graph, NONE, length},
    noise::{Rng, mix64},
};

/// How water drains across the map.
pub struct Flow {
    /// The height water would rest at: terrain height, raised to the spill level in depressions.
    pub filled: Vec<f32>,
    /// The texel each texel drains into ([`NONE`] for outlets).
    pub receiver: Vec<u32>,
    /// Every texel, ordered so each comes after the texel it drains into.
    pub order: Vec<u32>,
    /// Area draining through each texel (including itself), in square blocks.
    pub drainage: Vec<f32>,
}

#[derive(PartialEq)]
struct Entry {
    height: f32,
    index: u32,
}

impl Eq for Entry {}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reversed: BinaryHeap is a max-heap and the lowest entry must come out first. Ties are
        // broken by index so the result never depends on anything but the input.
        other.height.total_cmp(&self.height).then_with(|| other.index.cmp(&self.index))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Works out where water flows over `height`, draining into `outlets` (the sea).
///
/// Depressions are filled to their spill point (priority flood), so all water reaches an outlet.
/// Inside a filled depression, water follows the path the flood took.
pub fn route(graph: &Graph, height: &[f32], outlets: &[bool]) -> Flow {
    let len = height.len();
    let mut filled = vec![0.0; len];
    let mut parent = vec![NONE; len];
    let mut queued = vec![false; len];
    let mut order = Vec::with_capacity(len);
    let mut heap = BinaryHeap::with_capacity(len / 4);

    for (i, _) in outlets.iter().enumerate().filter(|(_, o)| **o) {
        heap.push(Entry {
            height: height[i],
            index: i as u32,
        });
        queued[i] = true;
    }
    if heap.is_empty() {
        // No sea: everything drains to the lowest point.
        let lowest = (0..len).min_by(|a, b| height[*a].total_cmp(&height[*b])).unwrap_or(0);
        heap.push(Entry {
            height: height[lowest],
            index: lowest as u32,
        });
        queued[lowest] = true;
    }

    while let Some(Entry { height: level, index }) = heap.pop() {
        let i = index as usize;
        filled[i] = level;
        order.push(index);
        for (n, _) in graph.neighbors_of(i) {
            if queued[n] {
                continue;
            }
            queued[n] = true;
            parent[n] = index;
            heap.push(Entry {
                height: height[n].max(level),
                index: n as u32,
            });
        }
    }

    // Steepest descent where there is a slope, otherwise the flood's path. Both always point at
    // a texel that came earlier in `order`, so drainage never loops.
    let mut receiver = parent;
    for i in 0..len {
        if receiver[i] == NONE {
            continue;
        }
        let mut best_slope = 0.0;
        for (n, d) in graph.neighbors_of(i) {
            let slope = (filled[i] - filled[n]) / d;
            if slope > best_slope {
                best_slope = slope;
                receiver[i] = n as u32;
            }
        }
    }

    let mut drainage = graph.areas.clone();
    for &i in order.iter().rev() {
        let r = receiver[i as usize];
        if r != NONE {
            drainage[r as usize] += drainage[i as usize];
        }
    }

    Flow {
        filled,
        receiver,
        order,
        drainage,
    }
}

/// How erosion runs.
pub struct ErosionSettings {
    /// Number of erosion steps.
    pub iterations: u32,
    /// Stream power erosion rate.
    pub erodibility: f32,
    /// How much hillslopes smooth out each iteration, 0 to 1.
    pub diffusion: f32,
    /// Uplift per iteration at full `mountain`.
    pub uplift: f32,
}

/// Carves river valleys into the land with stream power erosion (implicit, Braun & Willett 2013),
/// plus a little hillslope smoothing. The sea is never eroded.
pub fn erode(graph: &Graph, height: &mut [f32], mountain: &[f32], outlets: &[bool], settings: &ErosionSettings) {
    let mut smoothed = height.to_vec();
    for _ in 0..settings.iterations {
        let flow = route(graph, height, outlets);

        for &i in &flow.order {
            let i = i as usize;
            let r = flow.receiver[i];
            if outlets[i] || r == NONE {
                continue;
            }
            let r = r as usize;
            let distance = graph.neighbors_of(i).find(|(n, _)| *n == r).map(|(_, d)| d).unwrap_or(graph.radius);
            let f = settings.erodibility * flow.drainage[i].sqrt() / distance;
            let raised = height[i] + settings.uplift * mountain[i];
            // Land never erodes below sea level: the coast stays where the plates put it.
            height[i] = ((raised + f * height[r]) / (1.0 + f)).max(0.5);
        }

        for i in 0..height.len() {
            if outlets[i] {
                smoothed[i] = height[i];
                continue;
            }
            let mut sum = 0.0;
            let mut count = 0.0;
            for (n, _) in graph.neighbors_of(i) {
                sum += height[n];
                count += 1.0;
            }
            let average = sum / count;
            smoothed[i] = (height[i] + settings.diffusion * (average - height[i])).max(0.5);
        }
        height.copy_from_slice(&smoothed);
    }
}

/// Fills in lakes (depressions below their spill level) that cover fewer than `min_texels`
/// texels or are never deeper than `min_depth` blocks, turning them into flat land.
pub fn fill_small_lakes(graph: &Graph, height: &mut [f32], flow: &Flow, outlets: &[bool], min_texels: usize, min_depth: f32) {
    let len = height.len();
    let flooded: Vec<bool> = (0..len).map(|i| !outlets[i] && flow.filled[i] - height[i] > 0.01).collect();
    let mut visited = vec![false; len];
    let mut lake = Vec::new();
    let mut stack = Vec::new();

    for start in 0..len {
        if visited[start] || !flooded[start] {
            continue;
        }
        // One lake: connected flooded texels at the same water level.
        let level = flow.filled[start];
        lake.clear();
        stack.clear();
        stack.push(start);
        visited[start] = true;
        let mut deepest: f32 = 0.0;
        while let Some(i) = stack.pop() {
            lake.push(i);
            deepest = deepest.max(level - height[i]);
            for (n, _) in graph.neighbors_of(i) {
                if !visited[n] && flooded[n] && flow.filled[n] == level {
                    visited[n] = true;
                    stack.push(n);
                }
            }
        }
        if lake.len() < min_texels || deepest < min_depth {
            for &i in &lake {
                height[i] = level;
            }
        }
    }
}

/// A straight piece of river.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverSegment {
    /// Upstream end, on the sea-level sphere, in blocks from the planet's center.
    pub start: [f32; 3],
    /// Water surface at `start`, in blocks above sea level.
    pub start_level: f32,
    /// Downstream end.
    pub end: [f32; 3],
    /// Water surface at `end`.
    pub end_level: f32,
    /// Width of the water, in blocks.
    pub width: f32,
    /// Depth of the channel below the water surface, in blocks.
    pub depth: f32,
    /// The segment this one flows into, or [`NONE`].
    pub downstream: u32,
    /// The widest segment flowing into this one, or [`NONE`].
    pub upstream: u32,
}

/// Area that must drain through a texel for it to carry a river, in square blocks.
const RIVER_DRAINAGE: f32 = 400_000.0;

/// A point near texel `i`'s center, moved by a fixed random amount so rivers don't follow the
/// texel grid in straight lines.
fn river_point(graph: &Graph, seed: u64, i: usize) -> [f32; 3] {
    let d = graph.directions[i];
    let mut rng = Rng::new(seed ^ mix64(i as u64), 40);
    let jitter = graph.radius.recip() * graph.distances[i].iter().copied().fold(0.0, f32::max) * 0.3;
    let p = [
        d[0] + rng.range(-jitter, jitter),
        d[1] + rng.range(-jitter, jitter),
        d[2] + rng.range(-jitter, jitter),
    ];
    let len = length(p);
    [p[0] / len * graph.radius, p[1] / len * graph.radius, p[2] / len * graph.radius]
}

/// Picks out rivers: every land texel that drains a large enough area, joined to the texel it
/// drains into. Rivers end where they reach the sea or a lake.
pub fn rivers(graph: &Graph, flow: &Flow, is_water: &[bool], seed: u64) -> Vec<RiverSegment> {
    let mut segments: Vec<RiverSegment> = Vec::new();
    // The segment starting at each texel (each texel drains one way, so there's at most one).
    let mut starting_at = vec![NONE; flow.filled.len()];
    let mut ends = Vec::new();
    for &i in &flow.order {
        let i = i as usize;
        let r = flow.receiver[i];
        if r == NONE || is_water[i] || flow.drainage[i] < RIVER_DRAINAGE {
            continue;
        }
        let r = r as usize;
        let strength = (flow.drainage[i] / RIVER_DRAINAGE).sqrt();
        let width = (3.0 + 2.5 * strength).min(28.0);
        let end_level = if is_water[r] { flow.filled[r] } else { flow.filled[r].min(flow.filled[i]) };
        starting_at[i] = segments.len() as u32;
        ends.push(r);
        segments.push(RiverSegment {
            start: river_point(graph, seed, i),
            start_level: flow.filled[i],
            end: river_point(graph, seed, r),
            end_level: end_level.max(0.0),
            width,
            depth: (1.5 + width * 0.15).min(5.0),
            downstream: NONE,
            upstream: NONE,
        });
    }

    for k in 0..segments.len() {
        let next = starting_at[ends[k]];
        if next == NONE {
            continue;
        }
        segments[k].downstream = next;
        let next = next as usize;
        let current = segments[next].upstream;
        if current == NONE || segments[current as usize].width < segments[k].width {
            segments[next].upstream = k as u32;
        }
    }
    segments
}

fn distance_to_segment(p: [f32; 3], segment: &RiverSegment) -> f32 {
    let ab = [
        segment.end[0] - segment.start[0],
        segment.end[1] - segment.start[1],
        segment.end[2] - segment.start[2],
    ];
    let ap = [p[0] - segment.start[0], p[1] - segment.start[1], p[2] - segment.start[2]];
    let ab2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if ab2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / ab2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length([ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t])
}

/// Two segments are part of the same stretch of river if they share an end.
fn adjacent(a: &RiverSegment, b: &RiverSegment) -> bool {
    a.start == b.start || a.start == b.end || a.end == b.start || a.end == b.end
}

/// For each texel, the two river segments closest to its center, among segments within a few
/// texels ([`NONE`] where there are fewer). The second is never next to the first along the same
/// river, so where two rivers come close (like at a confluence), both are recorded.
///
/// Shaders look at the segments recorded in the texels around a point to find the nearest river
/// without searching every segment.
pub fn nearest_segments(graph: &Graph, segments: &[RiverSegment]) -> Vec<[u32; 2]> {
    const REACH: usize = 3;
    let len = graph.directions.len();
    let mut nearest = vec![[NONE; 2]; len];
    let mut best = vec![[f32::MAX; 2]; len];
    let mut seen = vec![u32::MAX; len];
    let mut frontier = Vec::new();
    let mut next = Vec::new();

    for (k, segment) in segments.iter().enumerate() {
        let a = graph.grid.texel_of(segment.start);
        let b = graph.grid.texel_of(segment.end);
        frontier.clear();
        for t in [a, b] {
            if seen[t] != k as u32 {
                seen[t] = k as u32;
                frontier.push(t);
            }
        }
        for depth in 0..=REACH {
            next.clear();
            for &t in &frontier {
                let center = graph.directions[t];
                let p = [center[0] * graph.radius, center[1] * graph.radius, center[2] * graph.radius];
                let d = distance_to_segment(p, segment);
                let [n1, n2] = nearest[t];
                let [b1, b2] = best[t];
                let next_to_first = n1 != NONE && adjacent(segment, &segments[n1 as usize]);
                if d < b1 {
                    if next_to_first {
                        // Replaces its neighbor as the closest; the other river stays second.
                        nearest[t] = [k as u32, n2];
                        best[t] = [d, b2];
                    } else {
                        nearest[t] = [k as u32, n1];
                        best[t] = [d, b1];
                    }
                } else if d < b2 && !next_to_first {
                    nearest[t] = [n1, k as u32];
                    best[t] = [b1, d];
                }
                if depth < REACH {
                    for (n, _) in graph.neighbors_of(t) {
                        if seen[n] != k as u32 {
                            seen[n] = k as u32;
                            next.push(n);
                        }
                    }
                }
            }
            std::mem::swap(&mut frontier, &mut next);
        }
    }
    nearest
}
