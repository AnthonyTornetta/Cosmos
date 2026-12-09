//! Turns terrain samples into images.

use std::{f32::consts::PI, fs::File, io::BufWriter, path::Path};

use crate::gpu::SurfaceNode;

/// Vertical exaggeration used for hillshading. 1.0 = true slopes.
const SHADE_EXAGGERATION: f32 = 1.5;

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

fn normalize(v: [f32; 3]) -> [f32; 3] {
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

/// Hillshade factor from a height gradient (blocks per block), lit from the north-west.
fn shade(gx: f32, gy: f32) -> f32 {
    let n = normalize([-gx * SHADE_EXAGGERATION, -gy * SHADE_EXAGGERATION, 1.0]);
    let light = normalize([-1.0, 1.0, 1.0]);
    let lambert = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
    (0.3 + 0.7 * lambert / light[2]).clamp(0.15, 1.5)
}

fn shaded_color(h: f32, gx: f32, gy: f32) -> [f32; 3] {
    let s = shade(gx, gy);
    let s = if h < 0.0 { 0.8 + 0.2 * s } else { s };
    height_color(h).map(|c| c * s)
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

    /// Shaded color looking straight down at the surface in direction `dir`.
    /// `step` is the angular size of one output pixel, used for the slope estimate.
    fn color(&self, dir: [f32; 3], step: f32) -> [f32; 3] {
        let n = normalize(dir);
        let reference = if n[1].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let east = normalize(cross(reference, n));
        let north = cross(n, east);
        let h = self.sample(n);
        let he = self.sample(add_scaled(n, east, step));
        let hw = self.sample(add_scaled(n, east, -step));
        let hn = self.sample(add_scaled(n, north, step));
        let hs = self.sample(add_scaled(n, north, -step));
        let dist = 2.0 * self.sea_level * step;
        shaded_color(h, (he - hw) / dist, (hn - hs) / dist)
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

/// Three orthographic views of the planet, 120 degrees apart, tilted 25 degrees.
pub fn globes(cube: &CubeHeights, size: usize) -> Image {
    let mut image = Image::new(size * 3, size);
    let pitch = 25f32.to_radians();
    let step = 2.0 / size as f32;
    for view in 0..3 {
        let yaw = (view as f32 * 120.0).to_radians();
        for y in 0..size {
            for x in 0..size {
                let sx = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
                let sy = 1.0 - 2.0 * (y as f32 + 0.5) / size as f32;
                let r2 = sx * sx + sy * sy;
                if r2 > 1.0 {
                    image.set(view * size + x, y, [10.0, 10.0, 18.0]);
                    continue;
                }
                let sz = (1.0 - r2).sqrt();
                // Tilt toward the viewer, then spin around the planet's Y axis.
                let (py, pz) = (sy * pitch.cos() + sz * pitch.sin(), -sy * pitch.sin() + sz * pitch.cos());
                let dir = [sx * yaw.cos() + pz * yaw.sin(), py, -sx * yaw.sin() + pz * yaw.cos()];
                let limb = 0.55 + 0.45 * sz;
                image.set(view * size + x, y, cube.color(dir, step).map(|c| c * limb));
            }
        }
    }
    image
}

/// A top-down close-up with hillshading and contour lines every `contour` blocks (0 = none).
pub fn patch(heights: &[f32], res: u32, blocks_per_pixel: f32, contour: f32) -> Image {
    let r = res as usize;
    let mut image = Image::new(r, r);
    let at = |x: usize, y: usize| heights[y.min(r - 1) * r + x.min(r - 1)];
    for y in 0..r {
        for x in 0..r {
            let h = at(x, y);
            let gx = (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * blocks_per_pixel);
            // Rows go down the image, so north (up) is decreasing y.
            let gy = (at(x, y.saturating_sub(1)) - at(x, y + 1)) / (2.0 * blocks_per_pixel);
            let mut color = shaded_color(h, gx, gy);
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
    Surface,
    Dirt,
    Stone(i32),
}

impl SliceCell {
    /// Approximates the grass biosphere's block layers: 1 top block, then dirt, then stone.
    pub fn from_depth(depth: i32, below_sea_level: bool) -> Self {
        match depth {
            d if d < 0 => {
                if below_sea_level {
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

    fn color(self) -> [f32; 3] {
        match self {
            Self::Air => [175.0, 210.0, 240.0],
            Self::Water => [45.0, 95.0, 185.0],
            Self::Surface => [80.0, 160.0, 60.0],
            Self::Dirt => [125.0, 88.0, 55.0],
            Self::Stone(d) => [125.0; 3].map(|c| c - (d as f32).min(80.0) * 0.6),
        }
    }
}

/// A vertical cross-section, `pixel` image pixels per voxel, with faint lines at chunk borders.
pub fn slice(cells: &[SliceCell], width: usize, height: usize, pixel: u32) -> Image {
    let p = pixel.max(1) as usize;
    let mut image = Image::new(width * p, height * p);
    for y in 0..height {
        for x in 0..width {
            let mut color = cells[y * width + x].color();
            if x % 32 == 0 || (height - 1 - y) % 32 == 0 {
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
