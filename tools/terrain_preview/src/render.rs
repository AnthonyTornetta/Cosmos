//! Turns terrain samples into images.

use std::{f32::consts::PI, fs::File, io::BufWriter, path::Path};

use crate::gpu::SurfaceNode;

pub struct Image {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: vec![0; width * height * 3],
        }
    }

    pub fn set(&mut self, x: usize, y: usize, color: [f32; 3]) {
        let i = (y * self.width + x) * 3;
        for (k, c) in color.iter().enumerate() {
            self.rgb[i + k] = c.clamp(0.0, 255.0) as u8;
        }
    }

    pub fn save(&self, path: &Path) {
        let file = BufWriter::new(File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&self.rgb).unwrap();
    }
}

/// Mirrors `lp_radius` in `generation_utils.wesl` (exact power, not the shader's approximation).
pub fn lp_radius(p: [f32; 3]) -> f32 {
    let a = p.map(f32::abs);
    let m = a[0].max(a[1]).max(a[2]);
    if m == 0.0 {
        return 0.0;
    }
    let n = a.map(|x| (x / m).powi(10));
    m * (n[0] + n[1] + n[2]).powf(0.1)
}

fn to_face_space(p: [f32; 3], axis: usize) -> [f32; 3] {
    match axis {
        0 => [p[1], p[2], p[0]],
        1 => [p[2], p[0], p[1]],
        _ => p,
    }
}

pub fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|x| x / l)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add_scaled(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Color for a height in blocks above (positive) or below (negative) sea level.
pub fn height_color(h: f32) -> [f32; 3] {
    if h < 0.0 {
        return lerp3([70.0, 130.0, 200.0], [12.0, 30.0, 85.0], -h / 400.0);
    }
    const STOPS: [(f32, [f32; 3]); 7] = [
        (0.0, [205.0, 190.0, 135.0]),
        (4.0, [96.0, 150.0, 70.0]),
        (40.0, [70.0, 125.0, 50.0]),
        (120.0, [150.0, 145.0, 85.0]),
        (250.0, [130.0, 105.0, 80.0]),
        (450.0, [135.0, 135.0, 135.0]),
        (700.0, [245.0, 245.0, 250.0]),
    ];
    for pair in STOPS.windows(2) {
        let (h0, c0) = pair[0];
        let (h1, c1) = pair[1];
        if h < h1 {
            return lerp3(c0, c1, (h - h0) / (h1 - h0));
        }
    }
    STOPS[STOPS.len() - 1].1
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|x| x * s)
}

/// Mirrors `from_face_space` in `surface_lattice.wesl`. Faces are +X, -X, +Y, -Y, +Z, -Z.
pub fn face_direction(face: u32, c: [f32; 2]) -> [f32; 3] {
    let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
    match face / 2 {
        0 => [sign, c[0], c[1]],
        1 => [c[1], sign, c[0]],
        _ => [c[0], c[1], sign],
    }
}

/// "Up" as the game sees it at `p`: gravity and player alignment use the planet face, i.e. the
/// axis of `p`'s largest component (`Planet::planet_face_relative`), not the curved surface.
/// So near cube edges, the rounded surface is a real slope for a player.
pub fn face_up(p: [f32; 3]) -> [f32; 3] {
    let a = p.map(f32::abs);
    let axis = if a[0] >= a[1] && a[0] >= a[2] {
        0
    } else if a[1] >= a[2] {
        1
    } else {
        2
    };
    let mut up = [0.0; 3];
    up[axis] = p[axis].signum();
    up
}

/// Outward normal of the smooth rounded-cube surface (no terrain) through `p`: the gradient of `lp_radius`.
pub fn base_up(p: [f32; 3]) -> [f32; 3] {
    let m = p.map(f32::abs).into_iter().fold(0.0, f32::max);
    normalize(p.map(|x| x.signum() * (x.abs() / m).powi(9)))
}

/// Which direction counts as "up" when shading slopes.
#[derive(Clone, Copy)]
pub enum Up {
    /// The smooth rounded-cube surface: shading shows terrain relief only.
    Surface,
    /// The planet face axis, which is "up" for gravity and players in-game. Near cube edges, the
    /// planet's own curvature shows as slopes, and shading flips where the face changes.
    Face,
}

impl Up {
    pub fn parse(s: &str) -> Self {
        match s {
            "surface" => Self::Surface,
            "face" => Self::Face,
            _ => panic!("--up must be `surface` or `face`, got `{s}`"),
        }
    }

    fn at(self, p: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Surface => base_up(p),
            Self::Face => face_up(p),
        }
    }
}

/// Hillshade factor for a surface normal, lit from 45 degrees above the horizon relative to `up`.
/// Flat ground (normal == up) gets 1.0.
fn shade(normal: [f32; 3], up: [f32; 3]) -> f32 {
    const LIGHT: [f32; 3] = [-0.55, 0.7, 0.45];
    let mut horizontal = sub(LIGHT, scale(up, dot(LIGHT, up)));
    if length(horizontal) < 1e-3 {
        horizontal = sub([1.0, 0.0, 0.0], scale(up, up[0]));
    }
    let light = normalize(add_scaled(up, normalize(horizontal), 1.0));
    let lambert = dot(normal, light).max(0.0);
    (0.3 + 0.7 * lambert / dot(up, light)).clamp(0.15, 1.5)
}

fn shaded_color(h: f32, normal: [f32; 3], up: [f32; 3]) -> [f32; 3] {
    let s = shade(normal, up);
    let s = if h < 0.0 { 0.8 + 0.2 * s } else { s };
    height_color(h).map(|c| c * s)
}

/// Unit normal of the surface through four neighbors, pointing away from the planet.
fn normal_from(east: [f32; 3], west: [f32; 3], north: [f32; 3], south: [f32; 3], outward: [f32; 3]) -> [f32; 3] {
    let n = normalize(cross(sub(east, west), sub(north, south)));
    if dot(n, outward) < 0.0 { scale(n, -1.0) } else { n }
}

pub fn print_height_stats(heights: &[f32]) {
    let mut sorted = heights.to_vec();
    sorted.sort_by(f32::total_cmp);
    let pct = |p: f32| sorted[((sorted.len() - 1) as f32 * p) as usize];
    let land = heights.iter().filter(|h| **h >= 0.0).count() as f32 / heights.len() as f32;
    println!(
        "Height vs sea level (blocks): min {:.0}, 1% {:.0}, median {:.0}, 99% {:.0}, max {:.0} | land {:.1}%",
        pct(0.0),
        pct(0.01),
        pct(0.5),
        pct(0.99),
        pct(1.0),
        land * 100.0
    );
}

/// Surface heights for all six faces, sampled on a regular grid of face coordinates.
pub struct CubeHeights {
    faces: Vec<Vec<f32>>,
    res: u32,
    sea_level: f32,
}

impl CubeHeights {
    pub fn new(nodes: Vec<Vec<SurfaceNode>>, res: u32, sea_level: f32) -> Self {
        let faces = nodes
            .into_iter()
            .map(|face| face.iter().map(|n| n.surface_radius - sea_level).collect())
            .collect();
        Self { faces, res, sea_level }
    }

    pub fn print_stats(&self) {
        print_height_stats(&self.faces.concat());
    }

    /// Height above sea level in the direction `dir` (bilinear within a face).
    fn sample(&self, dir: [f32; 3]) -> f32 {
        let a = dir.map(f32::abs);
        let axis = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        let q = to_face_space(dir, axis);
        let face = axis * 2 + if q[2] >= 0.0 { 0 } else { 1 };
        let res = self.res as f32;
        let px = ((q[0] / q[2].abs() + 1.0) * 0.5 * res - 0.5).clamp(0.0, res - 1.0);
        let py = ((q[1] / q[2].abs() + 1.0) * 0.5 * res - 0.5).clamp(0.0, res - 1.0);
        let (x0, y0) = (px.floor() as usize, py.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.res as usize - 1), (y0 + 1).min(self.res as usize - 1));
        let (tx, ty) = (px - x0 as f32, py - y0 as f32);
        let f = &self.faces[face];
        let r = self.res as usize;
        let top = f[y0 * r + x0] * (1.0 - tx) + f[y0 * r + x1] * tx;
        let bottom = f[y1 * r + x0] * (1.0 - tx) + f[y1 * r + x1] * tx;
        top * (1.0 - ty) + bottom * ty
    }

    /// Where the terrain surface actually is in direction `dir`: on the rounded cube
    /// (`lp_radius == sea_level + height`), not on a sphere.
    fn surface_point(&self, dir: [f32; 3]) -> [f32; 3] {
        let h = self.sample(dir);
        scale(dir, (self.sea_level + h) / lp_radius(dir))
    }

    /// Shaded color of the terrain in direction `dir`, with slopes measured on the real 3D
    /// surface. `step` is the angular size of one output pixel.
    fn color(&self, dir: [f32; 3], step: f32) -> [f32; 3] {
        let n = normalize(dir);
        let reference = if n[1].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let east = normalize(cross(reference, n));
        let north = cross(n, east);
        let point = self.surface_point(n);
        let normal = normal_from(
            self.surface_point(add_scaled(n, east, step)),
            self.surface_point(add_scaled(n, east, -step)),
            self.surface_point(add_scaled(n, north, step)),
            self.surface_point(add_scaled(n, north, -step)),
            point,
        );
        // The map shades relief against the smooth surface. Face axes would leave seams at every
        // face boundary, where the game's "up" switches (use `patch --up=face` to see that).
        shaded_color(self.sample(n), normal, Up::Surface.at(point))
    }

    /// The highest point's height above sea level.
    fn max_height(&self) -> f32 {
        self.faces.iter().flatten().copied().fold(f32::MIN, f32::max)
    }
}

/// Equirectangular world map (longitude across, latitude down).
pub fn equirect(cube: &CubeHeights, width: usize) -> Image {
    let height = width / 2;
    let mut image = Image::new(width, height);
    let step = PI / height as f32;
    for y in 0..height {
        let lat = PI / 2.0 - (y as f32 + 0.5) / height as f32 * PI;
        for x in 0..width {
            let lon = (x as f32 + 0.5) / width as f32 * 2.0 * PI - PI;
            let dir = [lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos()];
            image.set(x, y, cube.color(dir, step));
        }
    }
    image
}

/// Camera directions (from the planet's center toward the camera) for the three views:
/// straight at the +Z face, at the +X/+Z edge, and at the +X+Y+Z corner.
pub const VIEWS: [[f32; 3]; 3] = [[0.0, 0.0, 1.0], [0.70710677, 0.0, 0.70710677], [0.57735026, 0.57735026, 0.57735026]];

/// Result of tracing the planet from the three `VIEWS`.
pub struct CubeViews {
    pub image: Image,
    /// For each view, the largest distance (in blocks) of a silhouette pixel from the image center.
    pub silhouette_radius: [f32; 3],
}

/// Orthographic views of the planet's real shape, ray traced against the rounded-cube surface
/// with terrain (and water at sea level), lit by a fixed sun.
///
/// `exaggeration` scales terrain height (1.0 = true scale).
pub fn cube_views(cube: &CubeHeights, size: usize, exaggeration: f32) -> CubeViews {
    // lp_radius <= |p| <= 3^(1/2 - 1/10) * lp_radius, so this sphere contains every surface point.
    let bound = (cube.sea_level + cube.max_height().max(0.0) * exaggeration) * 3f32.powf(0.4) * 1.03;
    let pixel_blocks = 2.0 * bound / size as f32;
    // How much the surface function can change per block along a ray: 1 for lp_radius, plus terrain slope.
    let lipschitz = 1.0 + 4.0 * exaggeration;

    // Negative inside the planet, positive outside. Water fills everything below sea level.
    let field = |p: [f32; 3]| lp_radius(p) - (cube.sea_level + cube.sample(p).max(0.0) * exaggeration);

    let mut image = Image::new(size * VIEWS.len(), size);
    let mut silhouette_radius = [0.0f32; 3];
    for (view, back) in VIEWS.iter().enumerate() {
        let back = normalize(*back);
        let world_up = if back[1].abs() > 0.9 { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
        let right = normalize(cross(world_up, back));
        let up = cross(back, right);
        let sun = normalize(add_scaled(add_scaled(scale(right, -0.5), up, 0.6), back, 0.65));

        let rows: Vec<Vec<Option<[f32; 3]>>> = std::thread::scope(|scope| {
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
            let handles: Vec<_> = (0..threads)
                .map(|t| {
                    scope.spawn(move || {
                        (t..size)
                            .step_by(threads)
                            .map(|y| {
                                let row = (0..size)
                                    .map(|x| {
                                        let sx = (x as f32 + 0.5) * pixel_blocks - bound;
                                        let sy = bound - (y as f32 + 0.5) * pixel_blocks;
                                        trace(&field, cube, [right, up, back, sun], sx, sy, bound, pixel_blocks, lipschitz)
                                    })
                                    .collect::<Vec<_>>();
                                (y, row)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            let mut rows = vec![Vec::new(); size];
            for h in handles {
                for (y, row) in h.join().unwrap() {
                    rows[y] = row;
                }
            }
            rows
        });

        for (y, row) in rows.iter().enumerate() {
            for (x, hit) in row.iter().enumerate() {
                match hit {
                    Some(color) => {
                        image.set(view * size + x, y, *color);
                        let sx = (x as f32 + 0.5) * pixel_blocks - bound;
                        let sy = bound - (y as f32 + 0.5) * pixel_blocks;
                        silhouette_radius[view] = silhouette_radius[view].max((sx * sx + sy * sy).sqrt());
                    }
                    None => image.set(view * size + x, y, [10.0, 10.0, 18.0]),
                }
            }
        }
    }
    CubeViews { image, silhouette_radius }
}

/// Traces one orthographic ray. Returns the lit color, or `None` if it misses the planet.
#[allow(clippy::too_many_arguments)]
fn trace(
    field: &impl Fn([f32; 3]) -> f32,
    cube: &CubeHeights,
    [right, up, back, sun]: [[f32; 3]; 4],
    sx: f32,
    sy: f32,
    bound: f32,
    pixel_blocks: f32,
    lipschitz: f32,
) -> Option<[f32; 3]> {
    let origin = add_scaled(add_scaled(scale(back, bound * 2.0), right, sx), up, sy);
    let dir = scale(back, -1.0);
    // Enter and leave the bounding sphere.
    let b = dot(origin, dir);
    let c = dot(origin, origin) - bound * bound;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let (mut t, t_exit) = (-b - disc.sqrt(), -b + disc.sqrt());

    let hit_epsilon = pixel_blocks * 0.05;
    let mut hit = None;
    for _ in 0..2000 {
        let p = add_scaled(origin, dir, t);
        let f = field(p);
        if f < hit_epsilon {
            hit = Some(p);
            break;
        }
        t += (f / lipschitz).max(pixel_blocks * 0.02);
        if t > t_exit {
            return None;
        }
    }
    let p = hit?;

    // Normal from the gradient of the surface function (central differences about one pixel wide).
    let e = pixel_blocks * 0.5;
    let gradient = [
        field(add_scaled(p, [1.0, 0.0, 0.0], e)) - field(add_scaled(p, [1.0, 0.0, 0.0], -e)),
        field(add_scaled(p, [0.0, 1.0, 0.0], e)) - field(add_scaled(p, [0.0, 1.0, 0.0], -e)),
        field(add_scaled(p, [0.0, 0.0, 1.0], e)) - field(add_scaled(p, [0.0, 0.0, 1.0], -e)),
    ];
    let normal = normalize(gradient);
    let diffuse = dot(normal, sun).max(0.0);
    let base = height_color(cube.sample(p));
    Some(base.map(|c| c * (0.15 + 0.85 * diffuse)))
}

/// A top-down close-up of part of one face, with contour lines every `contour` blocks (0 = none).
///
/// Pixel (x, y) is face coordinate `corner + (x, y + 0.5) / res * span`. Slopes are measured on
/// the real 3D surface relative to `up`. `colors`, if given, replace the height colors on land.
#[allow(clippy::too_many_arguments)]
pub fn patch(
    heights: &[f32],
    water: &[f32],
    res: u32,
    face: u32,
    corner: [f32; 2],
    span: f32,
    sea_level: f32,
    contour: f32,
    up: Up,
    colors: Option<&[[f32; 3]]>,
) -> Image {
    let r = res as usize;
    let mut image = Image::new(r, r);
    let at = |x: usize, y: usize| heights[y.min(r - 1) * r + x.min(r - 1)];
    let point = |x: usize, y: usize| {
        let (x, y) = (x.min(r - 1), y.min(r - 1));
        let c = [
            corner[0] + (x as f32 + 0.5) / r as f32 * span,
            corner[1] + (y as f32 + 0.5) / r as f32 * span,
        ];
        let dir = face_direction(face, c);
        scale(dir, (sea_level + at(x, y)) / lp_radius(dir))
    };
    for y in 0..r {
        for x in 0..r {
            let h = at(x, y);
            let p = point(x, y);
            let normal = normal_from(
                point(x + 1, y),
                point(x.saturating_sub(1), y),
                point(x, y + 1),
                point(x, y.saturating_sub(1)),
                p,
            );
            let mut color = match colors {
                // Land only: the sea keeps its depth colors.
                Some(colors) if h >= 0.0 => colors[y * r + x].map(|c| c * shade(normal, up.at(p))),
                _ => shaded_color(h, normal, up.at(p)),
            };
            let w = water[y * r + x];
            if h >= 0.0 && w > h {
                // Lakes and rivers above sea level.
                color = [55.0, 115.0, 205.0];
            }
            if contour > 0.0 && h >= 0.0 {
                let band = (h / contour).floor();
                if (at(x + 1, y) / contour).floor() != band || (at(x, y + 1) / contour).floor() != band {
                    color = color.map(|c| c * 0.7);
                }
            }
            image.set(x, y, color);
        }
    }
    image
}

#[derive(Clone, Copy)]
pub enum SliceCell {
    Air,
    Water,
    Trunk,
    Leaves,
    Surface,
    Dirt,
    Stone(i32),
}

impl SliceCell {
    /// Approximates the grass biosphere's block layers: 1 top block, then dirt, then stone.
    ///
    /// `data` is `TerrainData::data`, which marks water and trees in air blocks.
    pub fn from_voxel(depth: i32, data: u32) -> Self {
        match depth {
            d if d < 0 => {
                if data & 0x0200_0000 != 0 {
                    if data & 0x0400_0000 != 0 { Self::Leaves } else { Self::Trunk }
                } else if data & 0x0100_0000 != 0 {
                    Self::Water
                } else {
                    Self::Air
                }
            }
            0 => Self::Surface,
            1..=4 => Self::Dirt,
            d => Self::Stone(d),
        }
    }

    pub fn color(self) -> [f32; 3] {
        match self {
            Self::Air => [175.0, 210.0, 240.0],
            Self::Water => [45.0, 95.0, 185.0],
            Self::Trunk => [95.0, 60.0, 35.0],
            Self::Leaves => [40.0, 110.0, 45.0],
            Self::Surface => [80.0, 160.0, 60.0],
            Self::Dirt => [125.0, 88.0, 55.0],
            Self::Stone(d) => [125.0; 3].map(|c| c - (d as f32).min(80.0) * 0.6),
        }
    }
}

/// A cross-section, `pixel` image pixels per voxel, with faint lines where neighboring voxels
/// come from different chunks.
pub fn slice(cells: &[SliceCell], chunk_of: &[usize], width: usize, height: usize, pixel: u32) -> Image {
    let p = pixel.max(1) as usize;
    let mut image = Image::new(width * p, height * p);
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let mut color = cells[i].color();
            let border = (x > 0 && chunk_of[i - 1] != chunk_of[i]) || (y > 0 && chunk_of[i - width] != chunk_of[i]);
            if border {
                color = color.map(|c| c * 0.82);
            }
            for dy in 0..p {
                for dx in 0..p {
                    image.set(x * p + dx, y * p + dy, color);
                }
            }
        }
    }
    image
}
