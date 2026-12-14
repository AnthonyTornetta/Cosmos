//! `map` command: renders the planet map (the CPU-generated coarse cube map) without the GPU.

use std::{f32::consts::PI, path::Path, time::Instant};

use crate::{
    planet_map::{MapSettings, PlanetMapData, flags, generate},
    render::{Image, height_color},
};

/// Direction for a pixel of an equirectangular image, with the poles along Y like the game.
fn equirect_direction(x: usize, y: usize, width: usize, height: usize) -> [f32; 3] {
    let lon = (x as f32 + 0.5) / width as f32 * 2.0 * PI - PI;
    let lat = PI / 2.0 - (y as f32 + 0.5) / height as f32 * PI;
    [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()]
}

fn direction_pixel(d: [f32; 3], width: usize, height: usize) -> (usize, usize) {
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let lat = (d[1] / len).clamp(-1.0, 1.0).asin();
    let lon = d[2].atan2(d[0]);
    let x = ((lon + PI) / (2.0 * PI) * width as f32) as usize;
    let y = ((PI / 2.0 - lat) / PI * height as f32) as usize;
    (x.min(width - 1), y.min(height - 1))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Simple hill shading from the map's height, lit from the north-west.
fn shade(map: &PlanetMapData, d: [f32; 3], pixel_angle: f32) -> f32 {
    let east_len = (d[2] * d[2] + d[0] * d[0]).sqrt().max(1e-4);
    let east = [-d[2] / east_len, 0.0, d[0] / east_len];
    let north = {
        let n = [-d[0] * d[1], 1.0 - d[1] * d[1], -d[2] * d[1]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-4);
        [n[0] / l, n[1] / l, n[2] / l]
    };
    let step = pixel_angle;
    let at = |v: [f32; 3], s: f32| map.height_at([d[0] + v[0] * s, d[1] + v[1] * s, d[2] + v[2] * s]).max(0.0);
    let dx = (at(east, step) - at(east, -step)) / (2.0 * step * map.sea_level);
    let dy = (at(north, step) - at(north, -step)) / (2.0 * step * map.sea_level);
    // Exaggerate slopes so the shading reads at planet scale.
    let (dx, dy) = (dx * 8.0, dy * 8.0);
    let normal_len = (dx * dx + dy * dy + 1.0).sqrt();
    let light = [-0.6, 0.6, 0.53];
    ((-dx * light[0] - dy * light[1] + light[2]) / normal_len).clamp(0.0, 1.0)
}

pub fn map_command(seed: u64, sea_level: f32, max_height: f32, width: usize, out_dir: &Path, name: &str) {
    let start = Instant::now();
    let map = generate(&MapSettings { seed, sea_level, max_height });
    let n = map.grid.n;
    println!(
        "map: {n}x{n} per face ({:.1} blocks/texel), {} river segments, generated in {:.2}s",
        sea_level * PI / 2.0 / n as f32,
        map.rivers.len(),
        start.elapsed().as_secs_f32()
    );

    let mut land = 0usize;
    let mut lake = 0usize;
    let mut highest = f32::MIN;
    let mut deepest = f32::MAX;
    for face in 0..6 {
        for j in 0..n as isize {
            for i in 0..n as isize {
                let t = map.texel(face, i, j);
                if t.flags & flags::OCEAN == 0 {
                    land += 1;
                }
                if t.flags & flags::LAKE != 0 {
                    lake += 1;
                }
                highest = highest.max(t.height);
                deepest = deepest.min(t.height);
            }
        }
    }
    let total = (6 * n * n) as f32;
    println!(
        "land {:.0}% | lakes {:.2}% | height {deepest:.0} to {highest:.0} blocks",
        100.0 * land as f32 / total,
        100.0 * lake as f32 / total
    );

    // Where the widest river is, and the widest river in the uplands, for `patch` and `slice`.
    let upland = map
        .rivers
        .iter()
        .filter(|r| r.start_level > 30.0)
        .max_by(|a, b| a.width.total_cmp(&b.width));
    for river in map.rivers.iter().max_by(|a, b| a.width.total_cmp(&b.width)).into_iter().chain(upland) {
        let p = river.start;
        let face = crate::planet_map::cube::face_of(p);
        let q = crate::planet_map::cube::to_face_space(p, face / 2);
        let a = q[2].abs();
        let faces = ["+x", "-x", "+y", "-y", "+z", "-z"];
        println!(
            "river ({:.0} blocks wide, water at {:.0}): --face={} --u={:.4} --v={:.4}",
            river.width,
            river.start_level,
            faces[face],
            q[0] / a,
            q[1] / a
        );
    }

    // The deepest lake.
    let mut deepest_lake: Option<(f32, usize, isize, isize)> = None;
    for face in 0..6 {
        for j in 0..n as isize {
            for i in 0..n as isize {
                let t = map.texel(face, i, j);
                let depth = t.water - t.height;
                if t.flags & flags::LAKE != 0 && deepest_lake.is_none_or(|d| depth > d.0) {
                    deepest_lake = Some((depth, face, i, j));
                }
            }
        }
    }
    if let Some((depth, face, i, j)) = deepest_lake {
        let d = map.grid.texel_direction(face, i, j);
        let q = crate::planet_map::cube::to_face_space(d, face / 2);
        let faces = ["+x", "-x", "+y", "-y", "+z", "-z"];
        println!(
            "deepest lake ({depth:.0} blocks, surface at {:.0}): --face={} --u={:.4} --v={:.4}",
            map.texel(face, i, j).water,
            faces[face],
            q[0] / q[2].abs(),
            q[1] / q[2].abs()
        );
    }

    let height = width / 2;
    let pixel_angle = PI / height as f32;
    let mut terrain = Image::new(width, height);
    let mut temperature = Image::new(width, height);
    let mut humidity = Image::new(width, height);
    let mut mountains = Image::new(width, height);
    let mut biomes = Image::new(width, height);

    for y in 0..height {
        for x in 0..width {
            let d = equirect_direction(x, y, width, height);
            let texel = map.texel_at(d);
            let h = map.height_at(d);

            let mut color = if texel.flags & flags::LAKE != 0 {
                [60.0, 120.0, 190.0]
            } else {
                height_color(h)
            };
            if h > 0.0 && texel.flags & flags::LAKE == 0 {
                color = color.map(|c| c * (0.45 + 0.75 * shade(&map, d, pixel_angle)));
            }
            terrain.set(x, y, color);

            let t = texel.temperature as f32 / 100.0;
            temperature.set(x, y, mix([40.0, 70.0, 220.0], [230.0, 60.0, 30.0], t));
            let w = texel.humidity as f32 / 100.0;
            let base = if texel.flags & flags::OCEAN != 0 { [30.0, 30.0, 60.0] } else { mix([215.0, 180.0, 110.0], [30.0, 140.0, 60.0], w) };
            humidity.set(x, y, base);
            let params = [50.0 + h * 0.05, texel.humidity as f32, texel.temperature as f32];
            biomes.set(x, y, grass_biome_color(params));
            let m = texel.mountain as f32 / 255.0;
            mountains.set(x, y, mix(height_color(h).map(|c| c * 0.4), [255.0, 80.0, 40.0], m));
        }
    }

    // Rivers, drawn along each segment.
    for segment in &map.rivers {
        let steps = 8;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let p = mix(segment.start, segment.end, t);
            let (x, y) = direction_pixel(p, width, height);
            let shade = (0.4 + segment.width / 40.0).min(1.0);
            terrain.set(x, y, mix([60.0, 120.0, 200.0], [20.0, 60.0, 200.0], shade));
        }
    }

    for (image, kind) in [(&terrain, "terrain"), (&temperature, "temperature"), (&humidity, "humidity"), (&mountains, "mountains"), (&biomes, "grass_biomes")] {
        let path = out_dir.join(format!("{name}_map_{kind}.png"));
        image.save(&path);
        println!("wrote {}", path.display());
    }
}

/// The color of the grass biosphere's biome (`grass_biosphere.rs`) for `params`: (elevation,
/// humidity, temperature), picked the way `BiosphereBiomesRegistry` does.
pub fn grass_biome_color(params: [f32; 3]) -> [f32; 3] {
    // The grass biosphere's biomes (`grass_biosphere.rs`): ideal (elevation, humidity, temperature),
    // the (min, max) of each that they generate in, and color.
    const ANY: [f32; 2] = [0.0, 101.0];
    const LOWLANDS: [f32; 2] = [0.0, 61.0];
    let grass_biomes = [
        ([49.0, 55.0, 55.0], [LOWLANDS, ANY, ANY], [40.0, 80.0, 170.0]),
        ([50.0, 55.0, 55.0], [LOWLANDS, ANY, ANY], [70.0, 150.0, 60.0]),
        ([50.0, 15.0, 85.0], [LOWLANDS, ANY, ANY], [225.0, 200.0, 120.0]),
        ([61.0, 50.0, 60.0], [[61.0, 101.0], ANY, ANY], [130.0, 130.0, 130.0]),
        ([65.0, 50.0, 0.0], [[65.0, 101.0], ANY, [0.0, 30.0]], [245.0, 245.0, 250.0]),
    ];

    // Biome lookups use whole points.
    let params = params.map(|p| p.clamp(0.0, 100.0).floor());
    let d = |p: [f32; 3]| (0..3).map(|k| (p[k] - params[k]).powi(2)).sum::<f32>();
    let in_range = |r: &[[f32; 2]; 3]| (0..3).all(|k| params[k] >= r[k][0] && params[k] < r[k][1]);
    grass_biomes
        .iter()
        .filter(|b| in_range(&b.1))
        .min_by(|a, b| d(a.0).total_cmp(&d(b.0)))
        .or_else(|| grass_biomes.iter().min_by(|a, b| d(a.0).total_cmp(&d(b.0))))
        .unwrap()
        .2
}
