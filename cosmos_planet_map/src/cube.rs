//! The planet map's cube-map layout: which texel covers which direction from the planet's center.
//!
//! Faces are numbered +X, -X, +Y, -Y, +Z, -Z, and use the same axis order as the terrain shaders
//! (`to_face_space` / `from_face_space` in `surface_lattice.wesl`). Must match `planet_map.wesl`.
//!
//! Each face's texel grid is spaced evenly in a warped coordinate `s` rather than in the face's
//! plane, which keeps texels near cube edges about the same size as texels near face centers.

/// Extra texels stored around each face, copied from neighboring faces, so a shader can always
/// read a 4x4 neighborhood without leaving the face.
pub const BORDER: usize = 2;

/// Number of cube faces.
pub const FACES: usize = 6;

/// Slope of [`warp`] at the face center. `tan(pi/4 * s)` would be pi/4.
const WARP_CENTER_SLOPE: f32 = std::f32::consts::FRAC_PI_4;

/// Maps a grid coordinate `s` in [-1, 1] to a coordinate on the cube face's plane, also in [-1, 1].
///
/// Close to `tan(pi/4 * s)` (an equal-angle cube map), but only uses multiplication and addition,
/// so every machine computes exactly the same thing. Works outside [-1, 1] too, which reaches onto
/// the face's plane extended past its edges.
pub fn warp(s: f32) -> f32 {
    s * (WARP_CENTER_SLOPE + (1.0 - WARP_CENTER_SLOPE) * s * s)
}

fn warp_slope(s: f32) -> f32 {
    WARP_CENTER_SLOPE + 3.0 * (1.0 - WARP_CENTER_SLOPE) * s * s
}

/// Inverse of [`warp`].
pub fn unwarp(u: f32) -> f32 {
    let mut s = u;
    for _ in 0..6 {
        s -= (warp(s) - u) / warp_slope(s);
    }
    s
}

/// The axis (0 = x, 1 = y, 2 = z) a face points along.
pub fn face_axis(face: usize) -> usize {
    face / 2
}

/// 1 for positive faces, -1 for negative ones.
pub fn face_sign(face: usize) -> f32 {
    if face.is_multiple_of(2) { 1.0 } else { -1.0 }
}

/// Reorders `p` into (u, v, a), where `a` is the component along `axis`.
pub fn to_face_space(p: [f32; 3], axis: usize) -> [f32; 3] {
    match axis {
        0 => [p[1], p[2], p[0]],
        1 => [p[2], p[0], p[1]],
        _ => p,
    }
}

/// Inverse of [`to_face_space`].
pub fn from_face_space(q: [f32; 3], axis: usize) -> [f32; 3] {
    match axis {
        0 => [q[2], q[0], q[1]],
        1 => [q[1], q[2], q[0]],
        _ => q,
    }
}

/// The face a direction belongs to: the axis of its largest absolute component.
///
/// Ties go to the lower axis, like `lattice_face` in the shaders.
pub fn face_of(p: [f32; 3]) -> usize {
    let a = [p[0].abs(), p[1].abs(), p[2].abs()];
    let axis = if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    };
    axis * 2 + if p[axis] >= 0.0 { 0 } else { 1 }
}

/// Grid coordinates (each in about [-1, 1]) of direction `p` on `face`.
pub fn face_grid_coords(p: [f32; 3], face: usize) -> [f32; 2] {
    let q = to_face_space(p, face_axis(face));
    let a = q[2] * face_sign(face);
    [unwarp(q[0] / a), unwarp(q[1] / a)]
}

/// The (not normalized) direction of grid coordinates `(s, t)` on `face`.
pub fn grid_direction(face: usize, s: f32, t: f32) -> [f32; 3] {
    from_face_space([warp(s), warp(t), face_sign(face)], face_axis(face))
}

/// Normalizes a vector.
pub fn normalize(p: [f32; 3]) -> [f32; 3] {
    let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    [p[0] / len, p[1] / len, p[2] / len]
}

/// A cube map with `n` x `n` texels on each face (not counting the border).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CubeGrid {
    /// Texels along each side of a face.
    pub n: usize,
}

impl CubeGrid {
    /// Texels along each side of a face, including the border.
    pub fn stride(self) -> usize {
        self.n + 2 * BORDER
    }

    /// Number of texels without borders.
    pub fn interior_len(self) -> usize {
        FACES * self.n * self.n
    }

    /// Number of texels including borders.
    pub fn bordered_len(self) -> usize {
        FACES * self.stride() * self.stride()
    }

    /// Index of an interior texel in an unbordered array.
    pub fn index(self, face: usize, i: usize, j: usize) -> usize {
        (face * self.n + j) * self.n + i
    }

    /// The inverse of [`Self::index`].
    pub fn coords(self, index: usize) -> (usize, usize, usize) {
        let i = index % self.n;
        let j = (index / self.n) % self.n;
        let face = index / (self.n * self.n);
        (face, i, j)
    }

    /// Index of a texel in a bordered array. `i` and `j` may be from `-BORDER` to `n + BORDER - 1`.
    pub fn bordered_index(self, face: usize, i: isize, j: isize) -> usize {
        let w = self.stride();
        let x = (i + BORDER as isize) as usize;
        let y = (j + BORDER as isize) as usize;
        (face * w + y) * w + x
    }

    /// Grid coordinate of texel `i`'s center.
    pub fn texel_center(self, i: isize) -> f32 {
        (i as f32 + 0.5) / self.n as f32 * 2.0 - 1.0
    }

    /// Normalized direction of the center of texel (i, j) on `face`. `i` and `j` may lie outside
    /// the face, which gives a point on the face's plane extended past its edges.
    pub fn texel_direction(self, face: usize, i: isize, j: isize) -> [f32; 3] {
        normalize(grid_direction(face, self.texel_center(i), self.texel_center(j)))
    }

    /// The interior texel whose cell contains direction `p`.
    pub fn texel_of(self, p: [f32; 3]) -> usize {
        let face = face_of(p);
        let [s, t] = face_grid_coords(p, face);
        let to_texel = |c: f32| (((c + 1.0) * 0.5 * self.n as f32) as isize).clamp(0, self.n as isize - 1) as usize;
        self.index(face, to_texel(s), to_texel(t))
    }

    /// Continuous texel coordinates of direction `p` on its face: texel `i`'s center is at `i`.
    pub fn texel_coords(self, p: [f32; 3]) -> (usize, f32, f32) {
        let face = face_of(p);
        let [s, t] = face_grid_coords(p, face);
        let to_texel = |c: f32| (c + 1.0) * 0.5 * self.n as f32 - 0.5;
        (face, to_texel(s), to_texel(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwarp_inverts_warp() {
        for k in -30..=30 {
            let s = k as f32 / 20.0;
            assert!((unwarp(warp(s)) - s).abs() < 1e-6, "{s}");
        }
        assert_eq!(warp(1.0), 1.0);
        assert_eq!(warp(-1.0), -1.0);
    }

    #[test]
    fn texel_of_finds_each_texel_center() {
        let grid = CubeGrid { n: 16 };
        for face in 0..FACES {
            for j in 0..16 {
                for i in 0..16 {
                    let d = grid.texel_direction(face, i as isize, j as isize);
                    assert_eq!(grid.texel_of(d), grid.index(face, i, j));
                }
            }
        }
    }

    #[test]
    fn texels_past_an_edge_land_on_the_neighboring_face() {
        let grid = CubeGrid { n: 16 };
        // One texel past the +X face's +u edge (u is the y axis) is on the +Y face.
        let d = grid.texel_direction(0, 16, 8);
        assert_eq!(face_of(d), 2);
    }
}
