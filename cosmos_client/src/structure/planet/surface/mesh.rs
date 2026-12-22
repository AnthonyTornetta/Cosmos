//! Turns a patch's column heights into the block faces to draw.
//!
//! Each column is a stack of cubes `cell` blocks wide, like a voxel LOD block of that size, and is
//! quantized the same way the voxel LOD is: a cell is solid if the terrain sample at its corner
//! closest to negative infinity on every axis is solid. Only the top face and the side faces that
//! are exposed to lower neighbors are emitted.

use bevy::math::Vec3;

use super::{
    quadtree::{NodeKey, PATCH_CELLS, face_point},
    worker::{PATCH_NODES, SurfaceNode},
};

/// Side faces never go more than this many cells down. Deeper drops (only at cube edges) are
/// covered from the neighboring face.
const MAX_SIDE_CELLS: u32 = 64;

/// Which block a face belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FaceBlock {
    /// Terrain at `depth` blocks below the column's top, with the biome of sample `sample`.
    Land { sample: usize, depth: u32 },
    /// The canopy of trees of a species (`TreeSpecies::from_gpu`) covering the column, with the
    /// biome of sample `sample`.
    Canopy { sample: usize, species: u32 },
    /// Water: the sea, a lake or a river.
    Water,
}

/// One block face to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnFace {
    /// Which block this face belongs to.
    pub block: FaceBlock,
    /// Planet-local center of the cube this face belongs to.
    pub center: Vec3,
    /// Unit, axis-aligned direction the face points.
    pub direction: Vec3,
}

/// Everything about a planet that affects its patches.
pub struct PatchContext<'a> {
    /// The planet's width in blocks.
    pub planet_blocks: f32,
    /// Whether the planet has water (a sea block) to fill its seas, lakes and rivers with.
    pub has_sea: bool,
    /// Planet-local boxes (min, max) drawn by the voxel LOD.
    pub voxel_coverage: &'a [(Vec3, Vec3)],
}

/// A patch's faces: every cube in it is `cell` blocks wide.
#[derive(Debug, Default)]
pub struct PatchFaces {
    /// Width of every cube in blocks.
    pub cell: f32,
    /// Faces to draw.
    pub faces: Vec<ColumnFace>,
}

#[derive(Clone, Copy, Debug)]
struct Column {
    /// This column's top is on this patch's face (otherwise it belongs to a neighboring face).
    on_face: bool,
    /// Outer edge of the top terrain cell, along the face's axis.
    land_top: f32,
    /// Outer edge of the top cell including water.
    top: f32,
    /// The voxel LOD draws this column instead.
    covered: bool,
}

fn in_coverage(p: Vec3, coverage: &[(Vec3, Vec3)]) -> bool {
    coverage.iter().any(|(min, max)| p.cmpge(*min).all() && p.cmple(*max).all())
}

/// Outer edge (along the face's axis) of the outermost solid cell for a column whose top is at
/// `height`.
///
/// Cells are sampled at their corner closest to negative infinity, like voxel blocks. On a
/// positive face that's the cell's inner edge, so the outermost solid cell reaches one cell past
/// the sample; on a negative face it's the cell's outer edge.
fn quantize(height: f32, cell: f32, positive_face: bool) -> f32 {
    ((height / cell).floor() + if positive_face { 1.0 } else { 0.0 }) * cell
}

/// The faces to draw for `key`, from its `PATCH_NODES` x `PATCH_NODES` column samples.
///
/// Sample (i, j) is the column at `corner + (i - 1, j - 1) * cell`, so samples 1..=32 are the
/// patch's columns and the outer ring are its neighbors.
pub fn build_patch_faces(key: NodeKey, samples: &[SurfaceNode], context: &PatchContext) -> PatchFaces {
    debug_assert_eq!(samples.len(), PATCH_NODES * PATCH_NODES);

    let cell = key.cell_size(context.planet_blocks);
    let [u0, v0] = key.corner(context.planet_blocks);
    let positive = key.face % 2 == 0;
    let uv_of = |i: usize, j: usize| [u0 + (i as f32 - 1.0) * cell, v0 + (j as f32 - 1.0) * cell];

    let columns: Vec<Column> = (0..PATCH_NODES * PATCH_NODES)
        .map(|idx| {
            let (i, j) = (idx % PATCH_NODES, idx / PATCH_NODES);
            let uv = uv_of(i, j);
            let height = samples[idx].surface_radius;
            let water_height = samples[idx].water_radius;
            let wet = context.has_sea && water_height > height;
            // Where the surface turns onto the next face: along the cube edge's diagonal.
            let edge = uv[0].abs().max(uv[1].abs());
            // The column is this face's if its top (water or land) is. Near cube edges the sea floor
            // can turn onto the next face before the sea's surface does.
            let on_face = if wet {
                water_height >= edge
            } else {
                height > 0.0 && height >= edge
            };
            // Ground that never reaches this face is somewhere past the edge's diagonal.
            let mut land_top = if height > 0.0 {
                quantize(height, cell, positive)
            } else {
                quantize(edge, cell, positive) - cell
            };

            let mut top = land_top;
            if wet {
                let water_top = quantize(water_height, cell, positive);
                // Water shallower than a cell would round to the ground's cell, and the ground
                // under it would show. From afar shallow water looks like water, so it takes the
                // top cell and the ground starts a cell lower.
                if water_top <= land_top {
                    land_top -= cell;
                }
                top = top.max(water_top);
            }
            let center_uv = [uv[0] + cell / 2.0, uv[1] + cell / 2.0];
            let covered = in_coverage(face_point(key.face, center_uv, top - cell / 2.0), context.voxel_coverage);
            Column {
                on_face,
                land_top,
                top,
                covered,
            }
        })
        .collect();
    let column = |i: usize, j: usize| columns[j * PATCH_NODES + i];

    // Unit vectors for outward and the four sideways directions on this face.
    let up = face_point(key.face, [0.0, 0.0], 1.0);
    let along_u = face_point(key.face, [1.0, 0.0], 0.0);
    let along_v = face_point(key.face, [0.0, 1.0], 0.0);

    let mut faces = Vec::new();
    for j in 1..=PATCH_CELLS {
        for i in 1..=PATCH_CELLS {
            let col = column(i, j);
            if !col.on_face {
                continue;
            }
            let uv = uv_of(i, j);
            let center_uv = [uv[0] + cell / 2.0, uv[1] + cell / 2.0];
            // Cube k counts down from the top: it spans `top - (k + 1) * cell .. top - k * cell`.
            let cube_center = |k: u32| face_point(key.face, center_uv, col.top - (k as f32 + 0.5) * cell);

            if col.covered {
                continue;
            }

            let sample = j * PATCH_NODES + i;
            let block_of = |k: u32| {
                let cube_top = col.top - k as f32 * cell;
                if cube_top > col.land_top {
                    FaceBlock::Water
                } else if k == 0 && samples[sample].trees > 0.0 {
                    FaceBlock::Canopy {
                        sample,
                        species: samples[sample].trees as u32,
                    }
                } else {
                    FaceBlock::Land {
                        sample,
                        depth: (col.land_top - cube_top) as u32,
                    }
                }
            };

            faces.push(ColumnFace {
                block: block_of(0),
                center: cube_center(0),
                direction: up,
            });

            for (di, dj, direction) in [(1, 0, along_u), (-1i32, 0, -along_u), (0, 1, along_v), (0, -1i32, -along_v)] {
                let (ni, nj) = ((i as i32 + di) as usize, (j as i32 + dj) as usize);
                let neighbor = column(ni, nj);
                let mut neighbor_top = if neighbor.on_face {
                    neighbor.top
                } else {
                    // The neighbor belongs to another face: the terrain there continues around the
                    // cube edge, so drop the wall down to the edge's diagonal.
                    let n_uv = uv_of(ni, nj);
                    n_uv[0].abs().max(n_uv[1].abs()) - cell
                };
                let at_patch_edge = ni == 0 || nj == 0 || ni == PATCH_NODES - 1 || nj == PATCH_NODES - 1;
                if at_patch_edge {
                    // A neighboring patch may use bigger cells; go one cell deeper to cover the seam.
                    neighbor_top -= cell;
                }
                if neighbor.covered {
                    // The voxel LOD's smaller blocks there can sit up to a cell lower than this
                    // column's quantized estimate; go deeper so no gap shows between them.
                    neighbor_top -= 2.0 * cell;
                }

                let mut k = 0;
                while k < MAX_SIDE_CELLS && col.top - (k as f32 + 1.0) * cell >= neighbor_top - 0.01 {
                    faces.push(ColumnFace {
                        block: block_of(k),
                        center: cube_center(k),
                        direction,
                    });
                    k += 1;
                }
            }
        }
    }

    PatchFaces { cell, faces }
}

#[cfg(test)]
mod tests {
    use super::{super::quadtree::height_at_radius, *};
    use cosmos_core::structure::planet::Planet;

    const BLOCKS: f32 = 8192.0;
    const SEA: f32 = 3072.0;

    fn context(coverage: &[(Vec3, Vec3)]) -> PatchContext<'_> {
        PatchContext {
            planet_blocks: BLOCKS,
            has_sea: true,
            voxel_coverage: coverage,
        }
    }

    /// Samples whose columns all reach `radius` (like flat terrain at that radius).
    fn flat(key: NodeKey, radius: f32) -> Vec<SurfaceNode> {
        let cell = key.cell_size(BLOCKS);
        let [u0, v0] = key.corner(BLOCKS);
        (0..PATCH_NODES * PATCH_NODES)
            .map(|idx| {
                let uv = [
                    u0 + ((idx % PATCH_NODES) as f32 - 1.0) * cell,
                    v0 + ((idx / PATCH_NODES) as f32 - 1.0) * cell,
                ];
                SurfaceNode {
                    surface_radius: height_at_radius(uv, radius),
                    temperature: 50.0,
                    humidity: 50.0,
                    elevation: 50.0,
                    water_radius: height_at_radius(uv, SEA),
                    trees: 0.0,
                    rare_patch: 0.0,
                }
            })
            .collect()
    }

    /// A patch near the middle of a face, at the finest level.
    fn middle_patch(face: u8) -> NodeKey {
        let level = 4;
        NodeKey {
            face,
            level,
            x: 1 << (level - 1),
            y: 1 << (level - 1),
        }
    }

    #[test]
    fn quantizing_matches_voxel_sampling() {
        // A cell [m * s, (m + 1) * s) is solid if its sample at m * s is inside the terrain.
        // Positive face, terrain top at 100.5 with 16-block cells: cells starting at 0..=96 are
        // solid, so the top is at 112.
        assert_eq!(quantize(100.5, 16.0, true), 112.0);
        // Negative face: world cells [-112, -96) sample at -112, which is 112 > 100.5 out: air.
        // [-96, -80) samples at -96: solid, so the outer edge is 96.
        assert_eq!(quantize(100.5, 16.0, false), 96.0);
    }

    #[test]
    fn flat_land_draws_one_top_face_per_column_and_few_sides() {
        for face in 0..6 {
            let key = middle_patch(face);
            let result = build_patch_faces(key, &flat(key, SEA + 40.0), &context(&[]));
            let up = face_point(face, [0.0, 0.0], 1.0);
            let tops = result.faces.iter().filter(|f| f.direction == up).count();
            assert_eq!(tops, PATCH_CELLS * PATCH_CELLS, "face {face}");
            // Near a face's middle the planet barely curves, so only a few steps show sides (plus
            // the one-cell skirt around the patch edge).
            let sides = result.faces.len() - tops;
            assert!(
                sides <= 4 * PATCH_CELLS + PATCH_CELLS * PATCH_CELLS / 4,
                "face {face}: {sides} sides"
            );
        }
    }

    #[test]
    fn top_faces_sit_on_the_terrain() {
        for face in 0..6 {
            let key = middle_patch(face);
            let result = build_patch_faces(key, &flat(key, SEA + 40.0), &context(&[]));
            let up = face_point(face, [0.0, 0.0], 1.0);
            for f in result.faces.iter().filter(|f| f.direction == up) {
                // The top cube's sample corner is inside the terrain and the next cube's is not, so
                // the outer face is within one cell of the terrain.
                let outer = f.center + up * (result.cell / 2.0);
                let r = Planet::surface_distance(outer);
                assert!(
                    (SEA + 40.0 - result.cell - 0.5..SEA + 40.0 + result.cell + 0.5).contains(&r),
                    "face {face}: {r}"
                );
                assert!(matches!(f.block, FaceBlock::Land { depth: 0, .. }));
            }
        }
    }

    #[test]
    fn underwater_columns_show_water() {
        let key = middle_patch(2);
        let result = build_patch_faces(key, &flat(key, SEA - 50.0), &context(&[]));
        let up = face_point(2, [0.0, 0.0], 1.0);
        assert!(
            result
                .faces
                .iter()
                .filter(|f| f.direction == up)
                .all(|f| f.block == FaceBlock::Water)
        );
    }

    #[test]
    fn shallow_water_shows_as_water_even_in_big_cells() {
        // Coarse patches have cells far deeper than a shore's water. Columns all over the face,
        // where sea level and the sea floor fall in the same cell, still show water on top.
        let up = face_point(2, [0.0, 0.0], 1.0);
        let mut checked = 0;
        for level in 1..=3 {
            for x in 0..1 << level {
                for y in 0..1 << level {
                    let key = NodeKey { face: 2, level, x, y };
                    let result = build_patch_faces(key, &flat(key, SEA - 3.0), &context(&[]));
                    // Patches past the cube edge have nothing on this face.
                    for f in result.faces.iter().filter(|f| f.direction == up) {
                        assert_eq!(f.block, FaceBlock::Water, "level {level} ({x}, {y})");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 1000);
    }

    #[test]
    fn a_raised_column_shows_sides_down_to_its_neighbors() {
        let key = middle_patch(4);
        let mut samples = flat(key, SEA + 40.0);
        let cell = key.cell_size(BLOCKS);
        let idx = 10 * PATCH_NODES + 10;
        samples[idx].surface_radius += 3.0 * cell;
        let result = build_patch_faces(key, &samples, &context(&[]));
        let raised: Vec<_> = result
            .faces
            .iter()
            .filter(|f| matches!(f.block, FaceBlock::Land { sample, .. } if sample == idx))
            .collect();
        let up = face_point(4, [0.0, 0.0], 1.0);
        assert_eq!(raised.iter().filter(|f| f.direction == up).count(), 1);
        // Three exposed cubes on each of four sides.
        assert_eq!(raised.iter().filter(|f| f.direction != up).count(), 12);
        // Side cubes below the top are deeper blocks.
        assert!(
            raised
                .iter()
                .any(|f| matches!(f.block, FaceBlock::Land { depth, .. } if depth == 2 * cell as u32))
        );
    }

    #[test]
    fn columns_inside_voxel_coverage_are_left_to_the_voxels() {
        let key = middle_patch(0);
        let everywhere = [(Vec3::splat(-1e6), Vec3::splat(1e6))];
        let result = build_patch_faces(key, &flat(key, SEA + 10.0), &context(&everywhere));
        assert!(result.faces.is_empty());
    }

    #[test]
    fn columns_past_the_cube_edge_belong_to_the_neighboring_face() {
        // The patch in the corner of the +Y face extends past where the planet's surface turns
        // onto other faces; those columns must not be drawn from this face.
        let key = NodeKey {
            face: 2,
            level: 2,
            x: 3,
            y: 3,
        };
        let result = build_patch_faces(key, &flat(key, SEA), &context(&[]));
        let up = face_point(2, [0.0, 0.0], 1.0);
        let tops = result.faces.iter().filter(|f| f.direction == up).count();
        assert!(tops > 0 && tops < PATCH_CELLS * PATCH_CELLS, "{tops} tops");
        for f in result.faces.iter().filter(|f| f.direction == up) {
            // Every drawn column is where +Y is the largest component.
            assert!(f.center.y >= f.center.x.abs() - result.cell && f.center.y >= f.center.z.abs() - result.cell);
        }
    }

    #[test]
    fn the_sea_reaches_the_cube_edge_over_deep_ocean() {
        // Near a cube edge, the deep sea floor turns onto the next face before the sea's surface
        // does. The sea must still be drawn up to where its own surface turns, or there's a gap.
        let key = NodeKey {
            face: 2,
            level: 2,
            x: 3,
            y: 3,
        };
        let up = face_point(2, [0.0, 0.0], 1.0);
        let tops = |floor: f32| {
            build_patch_faces(key, &flat(key, floor), &context(&[]))
                .faces
                .iter()
                .filter(|f| f.direction == up)
                .count()
        };
        let at_sea_level = tops(SEA);
        assert!(at_sea_level > 0);
        assert_eq!(tops(SEA - 250.0), at_sea_level);
    }

    #[test]
    fn every_face_direction_is_axis_aligned() {
        for face in 0..6 {
            let key = NodeKey {
                face,
                level: 3,
                x: 6,
                y: 1,
            };
            let result = build_patch_faces(key, &flat(key, SEA + 5.0), &context(&[]));
            for f in &result.faces {
                assert_eq!(f.direction.abs().max_element(), 1.0);
                assert_eq!(f.direction.length(), 1.0);
            }
        }
    }
}
