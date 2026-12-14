//! Texel neighborhoods on the cube map, including across face edges.

use super::cube::{CubeGrid, FACES};

/// Marks a missing neighbor.
pub const NONE: u32 = u32::MAX;

/// Offsets of the 8 neighbors of a texel.
pub const OFFSETS: [(isize, isize); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];

/// Each interior texel's direction, size and neighbors.
pub struct Graph {
    /// The cube map layout.
    pub grid: CubeGrid,
    /// The planet's sea level radius, in blocks.
    pub radius: f32,
    /// Normalized direction of each texel's center.
    pub directions: Vec<[f32; 3]>,
    /// Up to 8 neighbors per texel ([`NONE`] where missing). Texels on face edges and corners
    /// have neighbors on the adjacent faces.
    pub neighbors: Vec<[u32; 8]>,
    /// Distance to each neighbor along the sea-level sphere's chord, in blocks.
    pub distances: Vec<[f32; 8]>,
    /// Approximate area of each texel on the sea-level sphere, in square blocks.
    pub areas: Vec<f32>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Length of a vector.
pub fn length(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

impl Graph {
    /// Builds the graph for `grid` on a planet whose sea level is `radius` blocks from its center.
    pub fn new(grid: CubeGrid, radius: f32) -> Self {
        let len = grid.interior_len();
        let mut directions = Vec::with_capacity(len);
        let mut neighbors = Vec::with_capacity(len);
        let mut distances = Vec::with_capacity(len);
        let mut areas = Vec::with_capacity(len);

        for face in 0..FACES {
            for j in 0..grid.n as isize {
                for i in 0..grid.n as isize {
                    directions.push(grid.texel_direction(face, i, j));
                }
            }
        }

        for face in 0..FACES {
            for j in 0..grid.n as isize {
                for i in 0..grid.n as isize {
                    let index = grid.index(face, i as usize, j as usize);
                    let mut ns = [NONE; 8];
                    let mut ds = [0.0; 8];
                    for (k, (di, dj)) in OFFSETS.iter().enumerate() {
                        let (ni, nj) = (i + di, j + dj);
                        let n = grid.n as isize;
                        let neighbor = if (0..n).contains(&ni) && (0..n).contains(&nj) {
                            grid.index(face, ni as usize, nj as usize)
                        } else {
                            grid.texel_of(grid.texel_direction(face, ni, nj))
                        };
                        if neighbor == index || ns.contains(&(neighbor as u32)) {
                            continue;
                        }
                        ns[k] = neighbor as u32;
                        ds[k] = length(sub(directions[index], directions[neighbor])) * radius;
                    }
                    neighbors.push(ns);
                    distances.push(ds);

                    let e = grid.texel_direction(face, i + 1, j);
                    let w = grid.texel_direction(face, i - 1, j);
                    let nn = grid.texel_direction(face, i, j + 1);
                    let s = grid.texel_direction(face, i, j - 1);
                    areas.push(length(sub(e, w)) * 0.5 * length(sub(nn, s)) * 0.5 * radius * radius);
                }
            }
        }

        Self {
            grid,
            radius,
            directions,
            neighbors,
            distances,
            areas,
        }
    }

    /// The neighbors of texel `i` with the distance to each.
    pub fn neighbors_of(&self, i: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.neighbors[i]
            .iter()
            .zip(self.distances[i].iter())
            .filter(|(n, _)| **n != NONE)
            .map(|(n, d)| (*n as usize, *d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_texel_has_close_neighbors() {
        let grid = CubeGrid { n: 24 };
        let graph = Graph::new(grid, 1000.0);
        let texel = 1000.0 * std::f32::consts::FRAC_PI_2 / 24.0;
        for i in 0..grid.interior_len() {
            let count = graph.neighbors_of(i).count();
            assert!(count >= 7, "texel {i} has {count} neighbors");
            for (_, d) in graph.neighbors_of(i) {
                assert!(d < texel * 2.0, "texel {i}: neighbor {d} blocks away");
            }
        }
    }

    #[test]
    fn texel_areas_add_up_to_the_sphere() {
        let grid = CubeGrid { n: 32 };
        let graph = Graph::new(grid, 1.0);
        let total: f32 = graph.areas.iter().sum();
        let sphere = 4.0 * std::f32::consts::PI;
        assert!((total - sphere).abs() / sphere < 0.03, "{total} vs {sphere}");
    }
}
