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
        let end_level = if is_water[r] {
            flow.filled[r]
        } else {
            flow.filled[r].min(flow.filled[i])
        };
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
    smooth_rivers(&segments, graph.radius)
}

/// Pieces each river segment is split into when smoothing.
pub const RIVER_PIECES: usize = 4;

/// Point at `t` of the uniform cubic B-spline piece between `p1` and `p2`, with `p0` before and
/// `p3` after. Smoother than a curve through the points: it passes near them, not through them.
fn bspline(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], t: f32) -> [f32; 3] {
    let u = 1.0 - t;
    let t2 = t * t;
    let t3 = t2 * t;
    let w = [u * u * u, 3.0 * t3 - 6.0 * t2 + 4.0, -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0, t3];
    std::array::from_fn(|k| (w[0] * p0[k] + w[1] * p1[k] + w[2] * p2[k] + w[3] * p3[k]) / 6.0)
}

/// Turns each straight river segment into [`RIVER_PIECES`] pieces along a smooth curve.
///
/// Rivers on the map run between texels, turning by up to 45 degrees at each one. Valleys and
/// banks shaped by the distance to those corners get creases, so rivers follow a cubic B-spline
/// along each river (from its source, along the widest branch at each confluence, to its mouth)
/// instead. Sources and mouths stay where they were, and tributaries get one more short piece
/// joining them onto the river they flow into. Widths and depths change gradually too.
///
/// A segment's `downstream` and `upstream` are its neighboring pieces after smoothing.
fn smooth_rivers(segments: &[RiverSegment], radius: f32) -> Vec<RiverSegment> {
    let on_sphere = |p: [f32; 3]| {
        let len = length(p);
        [p[0] / len * radius, p[1] / len * radius, p[2] / len * radius]
    };
    let mirror = |a: [f32; 3], b: [f32; 3]| [2.0 * a[0] - b[0], 2.0 * a[1] - b[1], 2.0 * a[2] - b[2]];
    let pieces = RIVER_PIECES as u32;

    // The curve's control points for segment `k`: the main river's points before and after it.
    let controls = |k: usize| {
        let segment = &segments[k];
        let p1 = segment.start;
        let p2 = segment.end;
        let p0 = if segment.upstream != NONE {
            segments[segment.upstream as usize].start
        } else {
            mirror(p1, p2)
        };
        let p3 = if segment.downstream != NONE {
            segments[segment.downstream as usize].end
        } else {
            mirror(p2, p1)
        };
        (p0, p1, p2, p3)
    };

    let mut smoothed = Vec::with_capacity(segments.len() * (RIVER_PIECES + 1));
    let mut joins = Vec::new();
    for (k, segment) in segments.iter().enumerate() {
        let (p0, p1, p2, p3) = controls(k);
        let up = (segment.upstream != NONE).then(|| &segments[segment.upstream as usize]);
        let down = (segment.downstream != NONE).then(|| &segments[segment.downstream as usize]);
        // A tributary: it flows into a segment whose main branch is another one.
        let tributary = down.is_some_and(|d| d.upstream != k as u32);

        // Width and depth at each end: the average of the two segments meeting there.
        let start_size = up.map(|u| ((u.width + segment.width) * 0.5, (u.depth + segment.depth) * 0.5));
        let end_size = down
            .filter(|_| !tributary)
            .map(|d| ((d.width + segment.width) * 0.5, (d.depth + segment.depth) * 0.5));
        let (start_width, start_depth) = start_size.unwrap_or((segment.width, segment.depth));
        let (end_width, end_depth) = end_size.unwrap_or((segment.width, segment.depth));

        let first = (k * RIVER_PIECES) as u32;
        for piece in 0..RIVER_PIECES {
            let t0 = piece as f32 / RIVER_PIECES as f32;
            let t1 = (piece + 1) as f32 / RIVER_PIECES as f32;
            let mid = (t0 + t1) * 0.5;
            let index = first + piece as u32;
            let last = piece + 1 == RIVER_PIECES;
            smoothed.push(RiverSegment {
                start: on_sphere(bspline(p0, p1, p2, p3, t0)),
                start_level: segment.start_level + (segment.end_level - segment.start_level) * t0,
                end: on_sphere(bspline(p0, p1, p2, p3, t1)),
                end_level: segment.start_level + (segment.end_level - segment.start_level) * t1,
                // At its middle. Shaders blend toward the next piece's width along each piece.
                width: start_width + (end_width - start_width) * mid,
                depth: start_depth + (end_depth - start_depth) * mid,
                downstream: if !last {
                    index + 1
                } else if segment.downstream != NONE && !tributary {
                    segment.downstream * pieces
                } else {
                    // Tributaries are joined up below.
                    NONE
                },
                upstream: if piece > 0 {
                    index - 1
                } else if segment.upstream != NONE {
                    segment.upstream * pieces + pieces - 1
                } else {
                    NONE
                },
            });
        }
        if tributary {
            joins.push(k);
        }
    }

    // Join each tributary's end onto the curve of the river it flows into.
    for k in joins {
        let segment = &segments[k];
        let next = segment.downstream as usize;
        let (n0, n1, n2, n3) = controls(next);
        let last_piece = k * RIVER_PIECES + RIVER_PIECES - 1;
        let join = smoothed.len() as u32;
        let from = smoothed[last_piece];
        smoothed[last_piece].downstream = join;
        smoothed.push(RiverSegment {
            start: from.end,
            start_level: from.end_level,
            end: on_sphere(bspline(n0, n1, n2, n3, 0.0)),
            end_level: segments[next].start_level.min(from.end_level),
            width: from.width,
            depth: from.depth,
            downstream: (next * RIVER_PIECES) as u32,
            upstream: last_piece as u32,
        });
    }
    smoothed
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
