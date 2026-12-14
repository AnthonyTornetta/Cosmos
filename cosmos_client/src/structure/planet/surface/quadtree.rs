//! Which surface patches to draw: one quadtree per cube face, refined near the camera.
//!
//! Patches are squares of block columns on a face, in planet-local block coordinates along the
//! face's two other axes. Level 0 covers the whole face (the planet's full width); each level
//! halves the patch. A patch is `PATCH_CELLS` columns across, so its columns are as wide as voxel
//! LOD blocks of the same size, and line up with the voxel grid.

use bevy::math::Vec3;

use super::worker::PATCH_QUADS;

/// Columns per patch side.
pub const PATCH_CELLS: usize = PATCH_QUADS;

/// A patch is split once the camera is closer than this many patch widths to its center, like the
/// voxel LOD (which splits a node within about 1.2 node widths of its center). The camera is
/// always within this distance of patches it's above or next to.
pub const SPLIT_DISTANCE: f32 = 1.5;

/// Columns are never narrower than this many blocks. Closer than that, the voxel LOD (whose
/// largest blocks are 8 wide) takes over.
pub const MIN_CELL_BLOCKS: f32 = 16.0;

/// The most terrain can rise above / sink below sea level, in blocks. Used to bound patches before
/// their heights are known. Matches the limits in `surface_patches.wesl`.
pub const MAX_RELIEF: f32 = 1000.0;

/// The most terrain can rise above sea level on this planet, in blocks: [`MAX_RELIEF`], or less
/// on planets whose edge is closer to the sea than that.
fn max_relief(planet_blocks: f32, sea_level: f32) -> f32 {
    MAX_RELIEF.min(planet_blocks / 2.0 - sea_level).max(0.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
/// One patch: `x`, `y` index the patch among the `2^level` x `2^level` patches of `face`.
pub struct NodeKey {
    /// +X, -X, +Y, -Y, +Z, -Z
    pub face: u8,
    /// 0 = the whole face
    pub level: u8,
    /// Patch column, along the face's first other axis.
    pub x: u32,
    /// Patch row, along the face's second other axis.
    pub y: u32,
}

impl NodeKey {
    /// The patch covering all of `face`.
    pub fn root(face: u8) -> Self {
        Self {
            face,
            level: 0,
            x: 0,
            y: 0,
        }
    }

    /// The four patches that make up this one, one level down.
    pub fn children(self) -> [Self; 4] {
        let (x, y, level) = (self.x * 2, self.y * 2, self.level + 1);
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| Self {
            face: self.face,
            level,
            x: x + dx,
            y: y + dy,
        })
    }

    /// The patch one level up that contains this one.
    pub fn parent(self) -> Option<Self> {
        (self.level > 0).then(|| Self {
            face: self.face,
            level: self.level - 1,
            x: self.x / 2,
            y: self.y / 2,
        })
    }

    /// Width of this patch in blocks, on a planet `planet_blocks` wide.
    pub fn width(self, planet_blocks: f32) -> f32 {
        planet_blocks / (1u32 << self.level) as f32
    }

    /// Width of one column in blocks.
    pub fn cell_size(self, planet_blocks: f32) -> f32 {
        self.width(planet_blocks) / PATCH_CELLS as f32
    }

    /// Planet-local block coordinates (along the face's two other axes) of this patch's corner with
    /// the smallest coordinates.
    pub fn corner(self, planet_blocks: f32) -> [f32; 2] {
        let width = self.width(planet_blocks);
        [
            -planet_blocks / 2.0 + self.x as f32 * width,
            -planet_blocks / 2.0 + self.y as f32 * width,
        ]
    }

    /// Whether no column in this patch can have its top on this face: the planet's surface has
    /// already turned onto a neighboring face everywhere in it (only near the face's corners).
    pub fn off_face(self, planet_blocks: f32, sea_level: f32) -> bool {
        let [u, v] = self.corner(planet_blocks);
        let width = self.width(planet_blocks);
        // The column closest to the face's center reaches highest relative to its distance from it.
        let closest = [0.0f32.clamp(u, u + width), 0.0f32.clamp(v, v + width)];
        height_at_radius(closest, sea_level + max_relief(planet_blocks, sea_level)) < closest[0].abs().max(closest[1].abs())
    }

    /// A sphere (planet-local center, radius) that contains this patch's terrain.
    pub fn bounds(self, planet_blocks: f32, sea_level: f32) -> (Vec3, f32) {
        let [u, v] = self.corner(planet_blocks);
        let width = self.width(planet_blocks);
        let center = column_point(self.face, [u + width / 2.0, v + width / 2.0], sea_level);
        let radius = [[u, v], [u + width, v], [u, v + width], [u + width, v + width]]
            .into_iter()
            .map(|c| column_point(self.face, c, sea_level).distance(center))
            .fold(0.0, f32::max);
        (center, radius + MAX_RELIEF)
    }
}

/// Converts face-space (`uv` along the face's other axes, `a` outward along its axis) to
/// planet-local coordinates. Mirrors `from_face_space` in `surface_lattice.wesl`.
pub fn face_point(face: u8, uv: [f32; 2], a: f32) -> Vec3 {
    let a = if face % 2 == 0 { a } else { -a };
    match face / 2 {
        0 => Vec3::new(a, uv[0], uv[1]),
        1 => Vec3::new(uv[1], a, uv[0]),
        _ => Vec3::new(uv[0], uv[1], a),
    }
}

/// The height along the face axis where the column at `uv` reaches `lp_radius == radius`, or 0 if
/// it never does. Mirrors `height_at_radius` in `surface_patches.wesl`.
pub fn height_at_radius(uv: [f32; 2], radius: f32) -> f32 {
    let rest = 1.0 - (uv[0].abs() / radius).powi(10) - (uv[1].abs() / radius).powi(10);
    if rest <= 0.0 { 0.0 } else { radius * rest.powf(0.1) }
}

/// Where the column at `uv` reaches `radius` (or the face's edge, for columns that don't).
fn column_point(face: u8, uv: [f32; 2], radius: f32) -> Vec3 {
    let height = height_at_radius(uv, radius).max(uv[0].abs().max(uv[1].abs()));
    face_point(face, uv, height)
}

/// The deepest level a planet's quadtree goes to.
pub fn max_level(planet_blocks: f32) -> u8 {
    let mut level = 0;
    while planet_blocks / (1u32 << (level + 1)) as f32 / PATCH_CELLS as f32 >= MIN_CELL_BLOCKS && level < 20 {
        level += 1;
    }
    level
}

#[derive(Default, Debug)]
/// The result of [`select`].
pub struct Selection {
    /// Patches to draw. Together they cover every face exactly once (once every patch is ready).
    pub visible: Vec<NodeKey>,
    /// Patches that should be generated, most important first.
    pub wanted: Vec<NodeKey>,
}

/// Picks which patches to draw for a camera at planet-local position `camera`.
///
/// A patch is only replaced by its four children once all of them are ready, so there are never
/// holes while finer patches are being generated.
pub fn select(camera: Vec3, planet_blocks: f32, sea_level: f32, max_level: u8, is_ready: impl Fn(NodeKey) -> bool) -> Selection {
    let mut selection = Selection::default();

    let should_split = |key: NodeKey| {
        if key.level >= max_level {
            return false;
        }
        let (center, _) = key.bounds(planet_blocks, sea_level);
        camera.distance(center) < SPLIT_DISTANCE * key.width(planet_blocks)
    };

    // Patches with nothing on this face are never drawn, so they count as ready.
    let is_ready = |key: NodeKey| key.off_face(planet_blocks, sea_level) || is_ready(key);

    fn visit(
        key: NodeKey,
        planet_blocks: f32,
        sea_level: f32,
        should_split: &impl Fn(NodeKey) -> bool,
        is_ready: &impl Fn(NodeKey) -> bool,
        selection: &mut Selection,
    ) {
        if key.off_face(planet_blocks, sea_level) {
            return;
        }
        if !is_ready(key) {
            selection.wanted.push(key);
            return;
        }

        if !should_split(key) {
            selection.visible.push(key);
            return;
        }

        let children = key.children();
        let missing: Vec<NodeKey> = children.into_iter().filter(|c| !is_ready(*c)).collect();
        if !missing.is_empty() {
            selection.wanted.extend(missing);
            selection.visible.push(key);
            return;
        }

        for child in children {
            visit(child, planet_blocks, sea_level, should_split, is_ready, selection);
        }
    }

    for face in 0..6 {
        visit(
            NodeKey::root(face),
            planet_blocks,
            sea_level,
            &should_split,
            &is_ready,
            &mut selection,
        );
    }

    // Coarse patches first (they fill holes), then the closest.
    let distance = |k: &NodeKey| camera.distance(k.bounds(planet_blocks, sea_level).0);
    selection
        .wanted
        .sort_by(|a, b| a.level.cmp(&b.level).then_with(|| distance(a).total_cmp(&distance(b))));
    selection
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmos_core::structure::planet::Planet;
    use std::collections::HashSet;

    const BLOCKS: f32 = 8192.0;
    const SEA: f32 = 3072.0;

    /// Asserts every column whose top can be on its face (sampled every 64 blocks) is in exactly
    /// one visible patch.
    fn assert_covers_each_face_once(selection: &Selection) {
        for face in 0..6u8 {
            for i in 0..128 {
                for j in 0..128 {
                    let uv = [-BLOCKS / 2.0 + (i as f32 + 0.5) * 64.0, -BLOCKS / 2.0 + (j as f32 + 0.5) * 64.0];
                    if height_at_radius(uv, SEA - MAX_RELIEF) < uv[0].abs().max(uv[1].abs()) {
                        // Near the face's corners; whether it's on this face depends on the terrain.
                        continue;
                    }
                    let containing = selection
                        .visible
                        .iter()
                        .filter(|k| {
                            let [u, v] = k.corner(BLOCKS);
                            let w = k.width(BLOCKS);
                            k.face == face && (u..u + w).contains(&uv[0]) && (v..v + w).contains(&uv[1])
                        })
                        .count();
                    assert_eq!(containing, 1, "face {face} column {uv:?}");
                }
            }
        }
    }

    #[test]
    fn children_tile_their_parent() {
        let parent = NodeKey {
            face: 3,
            level: 2,
            x: 1,
            y: 3,
        };
        let [pu, pv] = parent.corner(BLOCKS);
        let half = parent.width(BLOCKS) / 2.0;
        let corners: HashSet<_> = parent.children().iter().map(|c| c.corner(BLOCKS).map(|x| x as i32)).collect();
        let expected: HashSet<_> = [[pu, pv], [pu + half, pv], [pu, pv + half], [pu + half, pv + half]]
            .iter()
            .map(|c| c.map(|x| x as i32))
            .collect();
        assert_eq!(corners, expected);
        assert!(parent.children().iter().all(|c| c.parent() == Some(parent)));
    }

    #[test]
    fn columns_line_up_with_the_voxel_grid() {
        // Every column edge must fall on a multiple of the column size (planet-local coordinates
        // are block coordinates minus half the planet's width, which is a multiple of every size).
        for level in 0..=max_level(BLOCKS) {
            let key = NodeKey {
                face: 1,
                level,
                x: (1 << level) - 1,
                y: 0,
            };
            let cell = key.cell_size(BLOCKS);
            assert_eq!(cell.fract(), 0.0);
            for c in key.corner(BLOCKS) {
                assert_eq!((c / cell).fract(), 0.0, "level {level}: corner {c} not on the {cell}-block grid");
            }
        }
    }

    #[test]
    fn face_points_match_the_shader_layout() {
        // +X face: (u, v, a) -> (a, u, v); -Y: (v, -a, u); +Z: (u, v, a)
        assert_eq!(face_point(0, [1.0, 2.0], 3.0), Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(face_point(3, [1.0, 2.0], 3.0), Vec3::new(2.0, -3.0, 1.0));
        assert_eq!(face_point(4, [1.0, 2.0], 3.0), Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn column_heights_reach_the_requested_radius() {
        for face in 0..6 {
            for uv in [[0.0, 0.0], [1500.0, -700.0], [2500.0, 2000.0]] {
                let h = height_at_radius(uv, SEA);
                assert!(h > 0.0);
                assert!((Planet::surface_distance(face_point(face, uv, h)) - SEA).abs() < 0.05);
            }
        }
        assert_eq!(height_at_radius([4000.0, 0.0], SEA), 0.0);
    }

    #[test]
    fn far_camera_draws_six_roots() {
        let selection = select(Vec3::new(0.0, 0.0, 100.0 * SEA), BLOCKS, SEA, max_level(BLOCKS), |_| true);
        assert_eq!(selection.visible.len(), 6);
        assert!(selection.wanted.is_empty());
    }

    #[test]
    fn close_camera_refines_near_it_and_covers_every_face_once() {
        let camera = face_point(2, [900.0, -600.0], SEA + 100.0);
        let max = max_level(BLOCKS);
        let selection = select(camera, BLOCKS, SEA, max, |_| true);

        assert_covers_each_face_once(&selection);

        let under = selection
            .visible
            .iter()
            .find(|k| {
                let [u, v] = k.corner(BLOCKS);
                let w = k.width(BLOCKS);
                k.face == 2 && (u..u + w).contains(&900.0) && (v..v + w).contains(&-600.0)
            })
            .unwrap();
        assert_eq!(under.level, max);
        assert_eq!(under.cell_size(BLOCKS), MIN_CELL_BLOCKS);
        println!("{} patches visible near the surface (max level {max})", selection.visible.len());
        assert!(selection.visible.len() < 150);
    }

    #[test]
    fn unready_children_keep_the_parent_visible() {
        let camera = face_point(2, [0.0, 0.0], SEA + 100.0);
        let selection = select(camera, BLOCKS, SEA, max_level(BLOCKS), |k| k.level == 0);
        assert_eq!(selection.visible.len(), 6);
        assert_covers_each_face_once(&selection);
        assert!(!selection.wanted.is_empty());
        assert!(selection.wanted.iter().all(|k| k.level == 1));
        assert_eq!(selection.wanted[0].face, 2);
    }

    #[test]
    fn nothing_ready_requests_the_roots_first() {
        let selection = select(Vec3::new(0.0, 0.0, 10.0 * SEA), BLOCKS, SEA, max_level(BLOCKS), |_| false);
        assert!(selection.visible.is_empty());
        assert_eq!(selection.wanted.len(), 6);
        assert!(selection.wanted.iter().all(|k| k.level == 0));
    }

    #[test]
    fn terrain_never_reaches_past_the_planet_edge() {
        assert_eq!(max_relief(BLOCKS, SEA), MAX_RELIEF);
        // A 128-chunk planet only has 512 blocks between the sea and its edge.
        assert_eq!(max_relief(4096.0, 1536.0), 512.0);
    }

    #[test]
    fn patches_past_the_surface_edge_are_off_face_but_the_middle_is_not() {
        // The whole face's square reaches past where the surface turns onto other faces.
        assert!(!NodeKey::root(0).off_face(BLOCKS, SEA));
        // The corner patch at level 5 (256 blocks, from -4096) is entirely past the edge, even for
        // the tallest terrain.
        assert!(
            NodeKey {
                face: 0,
                level: 5,
                x: 0,
                y: 0
            }
            .off_face(BLOCKS, SEA)
        );
        assert!(
            !NodeKey {
                face: 0,
                level: 3,
                x: 3,
                y: 4
            }
            .off_face(BLOCKS, SEA)
        );
    }

    #[test]
    fn finest_columns_are_the_minimum_size_on_every_planet_size() {
        for blocks in [4096.0, 8192.0, 16384.0] {
            let finest = NodeKey {
                face: 0,
                level: max_level(blocks),
                x: 0,
                y: 0,
            };
            assert_eq!(finest.cell_size(blocks), MIN_CELL_BLOCKS, "planet {blocks}");
        }
    }
}
