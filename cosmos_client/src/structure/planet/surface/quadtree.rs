//! Which surface patches to draw: one quadtree per cube face, refined near the camera.
//!
//! Patches are addressed in face coordinates (each in [-1, 1], like a cube map), which is also how
//! the terrain shaders parameterize directions. Level 0 is a whole face; each level halves the
//! patch size.

use bevy::math::Vec3;
use cosmos_core::structure::planet::Planet;

/// A patch is split once the camera is closer than this many patch widths to it. With 32 quads
/// per patch, each quad then covers at most about 1/64 of the distance to it.
pub const SPLIT_DISTANCE: f32 = 2.0;

/// Patches are never smaller than about this many blocks across. Closer than this, the voxel LOD
/// takes over.
pub const MIN_PATCH_BLOCKS: f32 = 384.0;

/// The largest height difference terrain can have from sea level, in blocks. Used to bound patches
/// before their heights are known.
pub const MAX_RELIEF: f32 = 400.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
/// One patch: `x`, `y` index the patch among the `2^level` x `2^level` patches of `face`.
pub struct NodeKey {
    /// +X, -X, +Y, -Y, +Z, -Z
    pub face: u8,
    /// 0 = the whole face
    pub level: u8,
    /// Patch column, along the face's first coordinate.
    pub x: u32,
    /// Patch row, along the face's second coordinate.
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

    /// Width of this patch in face coordinates.
    pub fn span(self) -> f32 {
        2.0 / (1u32 << self.level) as f32
    }

    /// Face coordinates of this patch's corner with the smallest coordinates.
    pub fn corner(self) -> [f32; 2] {
        let span = self.span();
        [-1.0 + self.x as f32 * span, -1.0 + self.y as f32 * span]
    }

    /// Face coordinates of this patch's center.
    pub fn center(self) -> [f32; 2] {
        let [u, v] = self.corner();
        let half = self.span() / 2.0;
        [u + half, v + half]
    }

    /// Roughly how many blocks across this patch is at sea level.
    pub fn width_blocks(self, sea_level: f32) -> f32 {
        self.span() * sea_level
    }

    /// A sphere (planet-local center, radius) that contains this patch's terrain at any height.
    pub fn bounds(self, sea_level: f32) -> (Vec3, f32) {
        let center = surface_point(self.face, self.center(), sea_level);
        let [u, v] = self.corner();
        let span = self.span();
        let radius = [[u, v], [u + span, v], [u, v + span], [u + span, v + span]]
            .into_iter()
            .map(|c| surface_point(self.face, c, sea_level).distance(center))
            .fold(0.0, f32::max);
        (center, radius + MAX_RELIEF)
    }
}

/// Direction for face coordinates `c` on `face`. Mirrors `from_face_space` in `surface_lattice.wesl`.
pub fn face_direction(face: u8, c: [f32; 2]) -> Vec3 {
    let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
    match face / 2 {
        0 => Vec3::new(sign, c[0], c[1]),
        1 => Vec3::new(c[1], sign, c[0]),
        _ => Vec3::new(c[0], c[1], sign),
    }
}

/// Planet-local point at `radius` (measured like terrain, with `Planet::surface_distance`) in the direction of `c` on `face`.
pub fn surface_point(face: u8, c: [f32; 2], radius: f32) -> Vec3 {
    let dir = face_direction(face, c);
    dir * (radius / Planet::surface_distance(dir))
}

/// The deepest level a planet's quadtree goes to.
pub fn max_level(sea_level: f32) -> u8 {
    let mut level = 0;
    // Each level halves the width of a whole face (2 * sea_level).
    while 2.0 * sea_level / (1u32 << (level + 1)) as f32 >= MIN_PATCH_BLOCKS && level < 20 {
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

fn should_split(key: NodeKey, camera: Vec3, sea_level: f32, max_level: u8) -> bool {
    if key.level >= max_level {
        return false;
    }
    let (center, radius) = key.bounds(sea_level);
    camera.distance(center) - radius < SPLIT_DISTANCE * key.width_blocks(sea_level)
}

/// Picks which patches to draw for a camera at planet-local position `camera`.
///
/// A patch is only replaced by its four children once all of them are ready, so there are never
/// holes while finer patches are being generated.
pub fn select(camera: Vec3, sea_level: f32, max_level: u8, is_ready: impl Fn(NodeKey) -> bool) -> Selection {
    let mut selection = Selection::default();

    fn visit(key: NodeKey, camera: Vec3, sea_level: f32, max_level: u8, is_ready: &impl Fn(NodeKey) -> bool, selection: &mut Selection) {
        if !is_ready(key) {
            selection.wanted.push(key);
            return;
        }

        if !should_split(key, camera, sea_level, max_level) {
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
            visit(child, camera, sea_level, max_level, is_ready, selection);
        }
    }

    for face in 0..6 {
        visit(NodeKey::root(face), camera, sea_level, max_level, &is_ready, &mut selection);
    }

    // Coarse patches first (they fill holes), then the closest.
    selection.wanted.sort_by(|a, b| {
        a.level.cmp(&b.level).then_with(|| {
            camera
                .distance(a.bounds(sea_level).0)
                .total_cmp(&camera.distance(b.bounds(sea_level).0))
        })
    });
    selection
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const SEA: f32 = 3072.0;

    /// Area of face coordinates covered by visible patches, per face.
    fn covered_area(selection: &Selection) -> [f32; 6] {
        let mut area = [0.0; 6];
        for key in &selection.visible {
            area[key.face as usize] += key.span() * key.span();
        }
        area
    }

    #[test]
    fn children_tile_their_parent() {
        let parent = NodeKey {
            face: 3,
            level: 2,
            x: 1,
            y: 3,
        };
        let [pu, pv] = parent.corner();
        let span = parent.span();
        let corners: HashSet<_> = parent
            .children()
            .iter()
            .map(|c| c.corner().map(|x| (x * 1000.0).round() as i32))
            .collect();
        let expected: HashSet<_> = [
            [pu, pv],
            [pu + span / 2.0, pv],
            [pu, pv + span / 2.0],
            [pu + span / 2.0, pv + span / 2.0],
        ]
        .iter()
        .map(|c| c.map(|x| (x * 1000.0).round() as i32))
        .collect();
        assert_eq!(corners, expected);
        assert!(parent.children().iter().all(|c| (c.span() - span / 2.0).abs() < 1e-6));
    }

    #[test]
    fn face_directions_match_the_shader_layout() {
        // +X face, (u, v) -> (1, u, v); +Y -> (v, 1, u); -Z -> (u, v, -1)
        assert_eq!(face_direction(0, [0.25, 0.5]), Vec3::new(1.0, 0.25, 0.5));
        assert_eq!(face_direction(2, [0.25, 0.5]), Vec3::new(0.5, 1.0, 0.25));
        assert_eq!(face_direction(5, [0.25, 0.5]), Vec3::new(0.25, 0.5, -1.0));
    }

    #[test]
    fn surface_points_are_at_the_requested_radius() {
        for face in 0..6 {
            for c in [[0.0, 0.0], [0.9, -0.7], [1.0, 1.0]] {
                let p = surface_point(face, c, SEA);
                assert!((Planet::surface_distance(p) - SEA).abs() < 0.01, "{p:?}");
            }
        }
    }

    #[test]
    fn far_camera_draws_six_roots() {
        let selection = select(Vec3::new(0.0, 0.0, 100.0 * SEA), SEA, max_level(SEA), |_| true);
        assert_eq!(selection.visible.len(), 6);
        assert!(selection.wanted.is_empty());
    }

    #[test]
    fn close_camera_refines_near_it_and_covers_every_face_once() {
        let camera = surface_point(2, [0.3, -0.2], SEA + 100.0);
        let max = max_level(SEA);
        let selection = select(camera, SEA, max, |_| true);

        for area in covered_area(&selection) {
            assert!((area - 4.0).abs() < 1e-4, "each face must be covered exactly once, got {area}");
        }

        // The patch under the camera is the finest level; patches on the far side are coarse.
        let under = selection
            .visible
            .iter()
            .find(|k| {
                let [u, v] = k.corner();
                k.face == 2 && (u..u + k.span()).contains(&0.3) && (v..v + k.span()).contains(&-0.2)
            })
            .unwrap();
        assert_eq!(under.level, max);
        // The opposite face is far away, so it stays coarse.
        assert!(selection.visible.iter().filter(|k| k.face == 3).all(|k| k.level <= 2));
        println!("{} patches visible near the surface (max level {max})", selection.visible.len());
        assert!(selection.visible.len() < 400);
    }

    #[test]
    fn unready_children_keep_the_parent_visible() {
        let camera = surface_point(2, [0.0, 0.0], SEA + 100.0);
        // Only the roots are ready.
        let selection = select(camera, SEA, max_level(SEA), |k| k.level == 0);
        assert_eq!(selection.visible.len(), 6);
        for area in covered_area(&selection) {
            assert!((area - 4.0).abs() < 1e-4);
        }
        // Near the surface every root wants to split, and asks for all four of its children.
        assert_eq!(selection.wanted.len(), 24);
        assert!(selection.wanted.iter().all(|k| k.level == 1));
        // Children of the face under the camera come first among equals.
        assert_eq!(selection.wanted[0].face, 2);
    }

    #[test]
    fn nothing_ready_requests_the_roots_first() {
        let selection = select(Vec3::new(0.0, 0.0, 10.0 * SEA), SEA, max_level(SEA), |_| false);
        assert!(selection.visible.is_empty());
        assert_eq!(selection.wanted.len(), 6);
        assert!(selection.wanted.iter().all(|k| k.level == 0));
    }

    #[test]
    fn finest_patches_are_close_to_the_minimum_size() {
        for sea in [1536.0, 3072.0, 6144.0] {
            let max = max_level(sea);
            let finest = NodeKey {
                face: 0,
                level: max,
                x: 0,
                y: 0,
            }
            .width_blocks(sea);
            assert!(
                (MIN_PATCH_BLOCKS..2.0 * MIN_PATCH_BLOCKS).contains(&finest),
                "sea {sea}: finest {finest}"
            );
        }
    }
}
