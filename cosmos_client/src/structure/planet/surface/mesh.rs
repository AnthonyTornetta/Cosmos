//! Builds the triangle mesh for one surface patch from its GPU samples.

use bevy::math::Vec3;
use cosmos_core::structure::planet::Planet;

use super::{
    quadtree::{NodeKey, face_direction},
    worker::{PATCH_NODES, PATCH_QUADS, SurfaceNode},
};

/// Inside regions drawn by the voxel LOD, patch vertices are lowered by this many blocks so the
/// voxels win where both overlap.
pub const VOXEL_OVERLAP_SINK: f32 = 3.0;

/// A patch's mesh, ready to be turned into a Bevy mesh.
#[derive(Debug, Default)]
pub struct PatchMesh {
    /// Planet-local position the vertex positions are relative to (keeps f32 precision).
    pub origin: Vec3,
    /// Vertex positions, relative to `origin`.
    pub positions: Vec<[f32; 3]>,
    /// Unit vertex normals.
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA vertex colors.
    pub colors: Vec<[f32; 4]>,
    /// Triangle list, counter-clockwise seen from outside the planet.
    pub indices: Vec<u32>,
}

/// Everything about a planet that affects its patch meshes.
pub struct PatchContext<'a> {
    /// Sea level radius in blocks (as `Planet::surface_distance` measures).
    pub sea_level: f32,
    /// Whether the planet has a sea that fills everything below sea level.
    pub has_sea: bool,
    /// Planet-local boxes (min, max) drawn by the voxel LOD.
    pub voxel_coverage: &'a [(Vec3, Vec3)],
    /// Color for a sample. `steepness` is 0 for flat ground and 1 for a vertical cliff, relative to
    /// the planet's smooth surface.
    pub color: &'a (dyn Fn(&SurfaceNode, f32) -> [f32; 4] + Sync),
    /// Color of the sea's surface.
    pub sea_color: [f32; 4],
}

fn in_coverage(p: Vec3, coverage: &[(Vec3, Vec3)]) -> bool {
    coverage.iter().any(|(min, max)| p.cmpge(*min).all() && p.cmple(*max).all())
}

/// Moves `p` toward the planet's center until its `surface_distance` is `blocks` smaller.
fn lower(p: Vec3, blocks: f32) -> Vec3 {
    let r = Planet::surface_distance(p);
    p * ((r - blocks) / r)
}

/// Outward normal of the smooth rounded-cube surface (no terrain) through `p`.
fn base_normal(p: Vec3) -> Vec3 {
    let m = p.abs().max_element();
    let n = p / m;
    Vec3::new(
        n.x.signum() * n.x.abs().powi(9),
        n.y.signum() * n.y.abs().powi(9),
        n.z.signum() * n.z.abs().powi(9),
    )
    .normalize()
}

/// Builds the mesh for `key` from its `PATCH_NODES` x `PATCH_NODES` samples.
///
/// Sample (i, j) is at face coordinates `corner + (i - 1, j - 1) * spacing`, so samples 1..=33
/// are the vertices and the outer ring is only used for normals.
pub fn build_patch_mesh(key: NodeKey, samples: &[SurfaceNode], context: &PatchContext) -> PatchMesh {
    debug_assert_eq!(samples.len(), PATCH_NODES * PATCH_NODES);

    let [u0, v0] = key.corner();
    let spacing = key.span() / PATCH_QUADS as f32;
    let sample = |i: usize, j: usize| &samples[j * PATCH_NODES + i];

    // Where each sample's surface is, before any lowering for voxel overlap.
    let points: Vec<Vec3> = (0..PATCH_NODES * PATCH_NODES)
        .map(|idx| {
            let (i, j) = (idx % PATCH_NODES, idx / PATCH_NODES);
            let dir = face_direction(key.face, [u0 + (i as f32 - 1.0) * spacing, v0 + (j as f32 - 1.0) * spacing]);
            let mut radius = samples[idx].surface_radius;
            if context.has_sea {
                radius = radius.max(context.sea_level);
            }
            dir * (radius / Planet::surface_distance(dir))
        })
        .collect();
    let point = |i: usize, j: usize| points[j * PATCH_NODES + i];

    let vertices_per_side = PATCH_QUADS + 1;
    let origin = point(PATCH_NODES / 2, PATCH_NODES / 2);

    let mut mesh = PatchMesh {
        origin,
        ..Default::default()
    };

    let mut covered = Vec::with_capacity(vertices_per_side * vertices_per_side);
    for j in 1..=vertices_per_side {
        for i in 1..=vertices_per_side {
            let p = point(i, j);
            let is_covered = in_coverage(p, context.voxel_coverage);
            covered.push(is_covered);

            let normal = (point(i + 1, j) - point(i - 1, j))
                .cross(point(i, j + 1) - point(i, j - 1))
                .normalize_or_zero();
            let normal = if normal.dot(p) < 0.0 { -normal } else { normal };
            let steepness = 1.0 - normal.dot(base_normal(p)).clamp(0.0, 1.0);

            let s = sample(i, j);
            let underwater = context.has_sea && s.surface_radius < context.sea_level;
            let color = if underwater {
                context.sea_color
            } else {
                (context.color)(s, steepness)
            };

            let lowered = if is_covered { lower(p, VOXEL_OVERLAP_SINK) } else { p };
            mesh.positions.push((lowered - origin).to_array());
            mesh.normals.push(normal.to_array());
            mesh.colors.push(color);
        }
    }

    // Winding: the grid's (i, j) axes are right- or left-handed depending on the face.
    let du = point(2, 1) - point(1, 1);
    let dv = point(1, 2) - point(1, 1);
    let flip = du.cross(dv).dot(point(1, 1)) < 0.0;

    let vertex = |i: usize, j: usize| (j * vertices_per_side + i) as u32;
    let push_quad = |indices: &mut Vec<u32>, a: u32, b: u32, c: u32, d: u32| {
        // a = (i, j), b = (i + 1, j), c = (i, j + 1), d = (i + 1, j + 1)
        if flip {
            indices.extend([a, c, b, b, c, d]);
        } else {
            indices.extend([a, b, c, b, d, c]);
        }
    };

    for j in 0..PATCH_QUADS {
        for i in 0..PATCH_QUADS {
            let corners = [vertex(i, j), vertex(i + 1, j), vertex(i, j + 1), vertex(i + 1, j + 1)];
            // Skip quads entirely inside the voxel LOD's area; keep the ones that only touch it so
            // the patch overlaps the voxels instead of leaving gaps.
            if corners.iter().all(|v| covered[*v as usize]) {
                continue;
            }
            push_quad(&mut mesh.indices, corners[0], corners[1], corners[2], corners[3]);
        }
    }

    // Skirts: a strip hanging down from each edge, hiding cracks against neighbors of a different level.
    let skirt_depth = (key.width_blocks(context.sea_level) / 16.0).max(4.0);
    let edges: [Vec<(usize, usize)>; 4] = [
        (0..vertices_per_side).map(|i| (i, 0)).collect(),
        (0..vertices_per_side).map(|i| (i, PATCH_QUADS)).collect(),
        (0..vertices_per_side).map(|j| (0, j)).collect(),
        (0..vertices_per_side).map(|j| (PATCH_QUADS, j)).collect(),
    ];
    for edge in edges {
        let first_skirt = mesh.positions.len() as u32;
        for &(i, j) in &edge {
            let v = vertex(i, j) as usize;
            let p = Vec3::from(mesh.positions[v]) + origin;
            mesh.positions.push((lower(p, skirt_depth) - origin).to_array());
            mesh.normals.push(mesh.normals[v]);
            mesh.colors.push(mesh.colors[v]);
        }
        for k in 0..edge.len() - 1 {
            let (a, b) = (vertex(edge[k].0, edge[k].1), vertex(edge[k + 1].0, edge[k + 1].1));
            if covered[a as usize] && covered[b as usize] {
                continue;
            }
            let (sa, sb) = (first_skirt + k as u32, first_skirt + k as u32 + 1);
            // Both windings: skirts are seen from either side depending on the edge.
            mesh.indices.extend([a, sa, b, b, sa, sb, a, b, sa, b, sb, sa]);
        }
    }

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEA: f32 = 3072.0;

    fn flat_samples(height: f32) -> Vec<SurfaceNode> {
        vec![
            SurfaceNode {
                surface_radius: SEA + height,
                temperature: 50.0,
                humidity: 50.0,
                elevation: 50.0,
            };
            PATCH_NODES * PATCH_NODES
        ]
    }

    fn context(coverage: &[(Vec3, Vec3)]) -> PatchContext<'_> {
        PatchContext {
            sea_level: SEA,
            has_sea: true,
            voxel_coverage: coverage,
            color: &|_, _| [0.0, 1.0, 0.0, 1.0],
            sea_color: [0.0, 0.0, 1.0, 1.0],
        }
    }

    fn world(mesh: &PatchMesh, v: usize) -> Vec3 {
        Vec3::from(mesh.positions[v]) + mesh.origin
    }

    #[test]
    fn grid_vertices_sit_on_the_terrain_surface() {
        for face in 0..6 {
            let key = NodeKey {
                face,
                level: 2,
                x: 3,
                y: 1,
            };
            let mesh = build_patch_mesh(key, &flat_samples(50.0), &context(&[]));
            let grid = (PATCH_QUADS + 1) * (PATCH_QUADS + 1);
            for v in 0..grid {
                let r = Planet::surface_distance(world(&mesh, v));
                assert!((r - (SEA + 50.0)).abs() < 0.05, "face {face}: vertex {v} at {r}");
            }
        }
    }

    #[test]
    fn triangles_face_away_from_the_planet_on_every_face() {
        for face in 0..6 {
            let key = NodeKey {
                face,
                level: 1,
                x: 0,
                y: 1,
            };
            let mesh = build_patch_mesh(key, &flat_samples(10.0), &context(&[]));
            let grid_triangles = PATCH_QUADS * PATCH_QUADS * 2;
            for t in mesh.indices.chunks(3).take(grid_triangles) {
                let [a, b, c] = [0, 1, 2].map(|k| world(&mesh, t[k] as usize));
                let normal = (b - a).cross(c - a);
                assert!(normal.dot(a) > 0.0, "face {face}: triangle {t:?} faces inward");
            }
        }
    }

    #[test]
    fn normals_point_outward_and_flat_ground_is_not_steep() {
        let key = NodeKey {
            face: 4,
            level: 3,
            x: 4,
            y: 4,
        };
        let mesh = build_patch_mesh(key, &flat_samples(20.0), &context(&[]));
        for (v, n) in mesh.normals.iter().enumerate().take((PATCH_QUADS + 1) * (PATCH_QUADS + 1)) {
            let n = Vec3::from(*n);
            let p = world(&mesh, v);
            assert!(n.dot(base_normal(p)) > 0.999, "vertex {v}: normal {n:?}");
        }
    }

    #[test]
    fn underwater_samples_are_flattened_to_sea_level_and_colored_as_sea() {
        let key = NodeKey {
            face: 0,
            level: 2,
            x: 1,
            y: 2,
        };
        let mesh = build_patch_mesh(key, &flat_samples(-120.0), &context(&[]));
        let r = Planet::surface_distance(world(&mesh, 0));
        assert!((r - SEA).abs() < 0.05);
        assert_eq!(mesh.colors[0], [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn quads_inside_voxel_coverage_are_dropped_and_overlapping_ones_lowered() {
        let key = NodeKey {
            face: 2,
            level: 0,
            x: 0,
            y: 0,
        };
        let full = build_patch_mesh(key, &flat_samples(0.0), &context(&[]));
        let everywhere = [(Vec3::splat(-1e6), Vec3::splat(1e6))];
        let hidden = build_patch_mesh(key, &flat_samples(0.0), &context(&everywhere));
        assert_eq!(
            full.indices.len() / 3 - hidden.indices.len() / 3,
            PATCH_QUADS * PATCH_QUADS * 2 + 4 * PATCH_QUADS * 4
        );
        assert!(hidden.indices.is_empty());
        let r = Planet::surface_distance(world(&hidden, 0));
        assert!((r - (SEA - VOXEL_OVERLAP_SINK)).abs() < 0.05);
    }
}
