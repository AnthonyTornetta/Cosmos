//! Terrain preview: runs the real biosphere generation shaders on the GPU and renders PNGs.
//!
//! The shaders are compiled straight from `cosmos_server/assets/cosmos/shaders/biosphere`, so a
//! preview always reflects the current shader code. See `README.md` for usage.

mod biomes;
mod gpu;
mod map;
mod render;
mod shaders;

/// The game's planet map generator.
use cosmos_planet_map as planet_map;

use std::{collections::HashMap, path::PathBuf, time::Instant};

use gpu::{GenerationParams, Gpu, SurfaceNode};
use render::face_direction;

/// Every biosphere currently uses this sea level (see `register_biosphere` calls on the server).
const DEFAULT_SEA_LEVEL_PERCENT: f32 = 0.75;
const CHUNK: i64 = 32;

struct Args {
    command: String,
    opts: HashMap<String, String>,
}

impl Args {
    fn parse() -> Self {
        let mut args = std::env::args().skip(1);
        let command = args.next().unwrap_or_else(|| "help".into());
        let mut opts = HashMap::new();
        for arg in args {
            let Some((k, v)) = arg.trim_start_matches("--").split_once('=') else {
                panic!("Options look like --key=value, got `{arg}`");
            };
            opts.insert(k.to_owned(), v.to_owned());
        }
        Self { command, opts }
    }

    fn get<T: std::str::FromStr>(&self, key: &str, default: T) -> T {
        self.opts
            .get(key)
            .map(|v| v.parse().unwrap_or_else(|_| panic!("Invalid value for --{key}: {v}")))
            .unwrap_or(default)
    }

    fn str(&self, key: &str, default: &str) -> String {
        self.opts.get(key).cloned().unwrap_or_else(|| default.to_owned())
    }
}

/// A planet as the server would set it up.
struct Planet {
    biosphere_id: u32,
    biosphere: String,
    chunks: i64,
    seed: u64,
    sea_level: f32,
    /// Texels per face side of the planet's map (0 until it's generated).
    map_n: u32,
}

impl Planet {
    fn from_args(args: &Args, biospheres: &[String]) -> Self {
        let biosphere = args.str("biosphere", "grass");
        let biosphere_id = biospheres
            .iter()
            .position(|b| *b == biosphere)
            .unwrap_or_else(|| panic!("Unknown biosphere `{biosphere}`. Known: {biospheres:?}")) as u32;
        let chunks: i64 = args.get("chunks", 256);
        let percent: f32 = args.get("sea-level-percent", DEFAULT_SEA_LEVEL_PERCENT);
        // Same as `Biosphere::sea_level` on the server.
        let sea_level = (percent * ((chunks * CHUNK) / 2) as f32).floor();
        Self {
            biosphere_id,
            biosphere,
            chunks,
            seed: args.get("seed", 1),
            sea_level,
            map_n: 0,
        }
    }

    fn params(&self, chunk_coords: [f32; 3], scale: f32) -> GenerationParams {
        GenerationParams {
            chunk_coords: [chunk_coords[0], chunk_coords[1], chunk_coords[2], 0.0],
            terrain_seed: [self.seed as u32, (self.seed >> 32) as u32, 0, 0],
            sea_level: [self.sea_level; 4],
            scale: [scale; 4],
            biosphere_id: [self.biosphere_id; 4],
            map: [0, self.map_n, 0, 0],
        }
    }

    fn half_blocks(&self) -> f32 {
        (self.chunks * CHUNK / 2) as f32
    }

    fn name(&self) -> String {
        format!("{}_{}c_seed{}", self.biosphere, self.chunks, self.seed)
    }
}

/// Faces are numbered +X, -X, +Y, -Y, +Z, -Z, as in `surface_lattice.wesl`.
fn parse_face(s: &str) -> u32 {
    match s.to_ascii_lowercase().as_str() {
        "+x" | "x" => 0,
        "-x" => 1,
        "+y" | "y" => 2,
        "-y" => 3,
        "+z" | "z" => 4,
        "-z" => 5,
        _ => panic!("Unknown face `{s}` (use +x, -x, +y, -y, +z, -z)"),
    }
}

fn main() {
    let args = Args::parse();
    let out_dir = PathBuf::from(args.str("out", concat!(env!("CARGO_MANIFEST_DIR"), "/out")));
    std::fs::create_dir_all(&out_dir).unwrap();

    if args.command == "help" {
        println!("{}", include_str!("../README.md"));
        return;
    }

    if args.command == "map" {
        // CPU only: no shaders or GPU needed.
        let chunks: i64 = args.get("chunks", 256);
        let percent: f32 = args.get("sea-level-percent", DEFAULT_SEA_LEVEL_PERCENT);
        let sea_level = (percent * ((chunks * CHUNK) / 2) as f32).floor();
        let seed = args.get("seed", 1u64);
        println!("planet {chunks} chunks | sea level {sea_level} | seed {seed}");
        let max_height = ((chunks * CHUNK) / 2) as f32 - sea_level;
        map::map_command(seed, sea_level, max_height, args.get("width", 1600), &out_dir, &format!("{chunks}c_seed{seed}"));
        return;
    }

    let compiled = shaders::compile(&out_dir, Some(args.get::<u32>("species", 0)).filter(|s| *s > 0));
    let planet = Planet::from_args(&args, &compiled.biospheres);
    let map_start = Instant::now();
    let map = planet_map::generate(&planet_map::MapSettings {
        seed: planet.seed,
        sea_level: planet.sea_level,
        max_height: planet.half_blocks() - planet.sea_level,
    });
    println!("planet map generated in {:.2}s", map_start.elapsed().as_secs_f32());
    let gpu = Gpu::new(&compiled, args.get("seed", 1u64), &map);
    let planet = Planet { map_n: map.grid.n as u32, ..planet };
    println!(
        "{} | planet {} chunks ({} blocks) | sea level {} | seed {} | GPU {}",
        planet.biosphere,
        planet.chunks,
        planet.chunks * CHUNK,
        planet.sea_level,
        planet.seed,
        gpu.adapter_name
    );

    match args.command.as_str() {
        "planet" => planet_command(&args, &gpu, &planet, &out_dir),
        "patch" => patch_command(&args, &gpu, &planet, &out_dir),
        "slice" => slice_command(&args, &gpu, &planet, &out_dir),
        "top" => top_command(&args, &gpu, &planet, &out_dir),
        "patch-check" => patch_check_command(&gpu, &planet),
        other => panic!("Unknown command `{other}`. Run with `help` for usage."),
    }
}

/// Whole-planet views: an equirectangular map and three ray-traced views of the rounded-cube planet.
fn planet_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let res: u32 = args.get("res", 512);
    let start = Instant::now();
    let faces: Vec<Vec<SurfaceNode>> = (0..6)
        .map(|face| gpu.preview_surface(planet.params([0.0; 3], 1.0), face, [-1.0, -1.0], 2.0, res))
        .collect();
    println!(
        "Sampled 6 x {res}^2 surface directions in {:.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );

    // Where the highest point is, as arguments for `patch` and `slice`.
    let (face, idx, highest) = faces
        .iter()
        .enumerate()
        .flat_map(|(f, nodes)| nodes.iter().enumerate().map(move |(i, n)| (f, i, n.surface_radius)))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .unwrap();
    let to_c = |i: usize| (i as f32 + 0.5) / res as f32 * 2.0 - 1.0;
    println!(
        "Highest point: {:.0} blocks above sea level at --face={} --u={:.3} --v={:.3}",
        highest - planet.sea_level,
        ["+x", "-x", "+y", "-y", "+z", "-z"][face],
        to_c(idx % res as usize),
        to_c(idx / res as usize)
    );

    let cube = render::CubeHeights::new(faces, res, planet.sea_level);
    cube.print_stats();

    let map = render::equirect(&cube, args.get("width", 2048));
    let map_path = out_dir.join(format!("{}_map.png", planet.name()));
    map.save(&map_path);

    let start = Instant::now();
    let views = render::cube_views(&cube, args.get("view-size", 640), args.get("exaggerate", 1.0));
    let views_path = out_dir.join(format!("{}_views.png", planet.name()));
    views.image.save(&views_path);
    println!(
        "Traced face / edge / corner views in {:.1} s. Silhouette radius / sea level: {:.3} / {:.3} / {:.3}",
        start.elapsed().as_secs_f64(),
        views.silhouette_radius[0] / planet.sea_level,
        views.silhouette_radius[1] / planet.sea_level,
        views.silhouette_radius[2] / planet.sea_level,
    );

    println!("Wrote {}\nWrote {}", map_path.display(), views_path.display());
}

/// A close-up of part of one face, rendered at (up to) block resolution.
/// Reports places where the terrain (or water) surface jumps between neighboring pixels while
/// the slope on both sides is gentle: seams rather than steep slopes.
fn print_steps(heights: &[f32], water: &[f32], res: usize, span_blocks: f32) {
    let top: Vec<f32> = heights.iter().zip(water).map(|(h, w)| h.max(*w)).collect();
    let mut steps = Vec::new();
    for (name, field) in [("terrain", heights), ("surface incl. water", &top[..])] {
        let mut count = 0;
        for y in 0..res {
            for x in 1..res.saturating_sub(2) {
                for (a, b, c, d) in [
                    (y * res + x - 1, y * res + x, y * res + x + 1, y * res + x + 2),
                    ((x - 1) * res + y, x * res + y, (x + 1) * res + y, (x + 2) * res + y),
                ] {
                    // Shores are meant to step (banks sit above the water), so only compare
                    // water with water and land with land.
                    let wet = |i: usize| water[i] > heights[i];
                    if [b, c, d].iter().any(|i| wet(*i) != wet(a)) {
                        continue;
                    }
                    let before = (field[b] - field[a]).abs();
                    let jump = (field[c] - field[b]).abs();
                    let after = (field[d] - field[c]).abs();
                    if jump > 0.25 && jump > 4.0 * before.max(after) {
                        count += 1;
                        if steps.len() < 8 {
                            steps.push((name, x, y, jump));
                        }
                    }
                }
            }
        }
        println!(
            "steps in the {name}: {count} (pixels are {:.2} blocks)",
            span_blocks / res as f32
        );
    }
    for (name, x, y, jump) in steps {
        println!("  {name}: {jump:.2} blocks near pixel ({x}, {y})");
    }
}

fn patch_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let face = parse_face(&args.str("face", "+y"));
    let cu: f32 = args.get("u", 0.0);
    let cv: f32 = args.get("v", 0.0);
    let span_blocks: f32 = args.get("span", 2048.0);
    let res: u32 = args.get("res", 1024);

    // Near a face's center, one unit of face coordinates covers about `sea_level` blocks.
    let span_c = span_blocks / planet.sea_level;
    let start = Instant::now();
    let nodes = gpu.preview_surface(
        planet.params([0.0; 3], 1.0),
        face,
        [cu - span_c / 2.0, cv - span_c / 2.0],
        span_c,
        res,
    );
    println!(
        "Sampled {res}^2 surface directions in {:.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );

    let heights: Vec<f32> = nodes.iter().map(|n| n.surface_radius - planet.sea_level).collect();
    let water: Vec<f32> = nodes.iter().map(|n| n.water_radius - planet.sea_level).collect();
    render::print_height_stats(&heights);
    print_steps(&heights, &water, res as usize, span_blocks);
    let patches = args.get("patches", 0) != 0;
    let biome_colors = (args.get("biomes", 0) != 0 || patches).then(|| {
        nodes
            .iter()
            .map(|n| {
                if patches && n.rare_patch > 0.0 && n.surface_radius > planet.sea_level {
                    biomes::patch_color(n.rare_patch as u8)
                } else {
                    biomes::grass_color([n.elevation, n.humidity, n.temperature], n.rare_patch as u8)
                }
            })
            .collect::<Vec<_>>()
    });
    if biome_colors.is_some() {
        // How far biomes run before changing, along rows of land.
        let index = |n: &SurfaceNode| biomes::grass_index([n.elevation, n.humidity, n.temperature], n.rare_patch as u8);
        let (mut pairs, mut changes) = (0usize, 0usize);
        let mut transitions: HashMap<(usize, usize), usize> = HashMap::new();
        for row in nodes.chunks(res as usize) {
            for pair in row.windows(2) {
                if pair.iter().all(|n| n.surface_radius > planet.sea_level) {
                    pairs += 1;
                    let (a, b) = (index(&pair[0]), index(&pair[1]));
                    if a != b {
                        changes += 1;
                        *transitions.entry((a.min(b), a.max(b))).or_insert(0usize) += 1;
                    }
                }
            }
        }
        let mut common: Vec<_> = transitions.into_iter().collect();
        common.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let names = biomes::GRASS_NAMES;
        let top: Vec<String> = common
            .iter()
            .take(6)
            .map(|((a, b), count)| format!("{}/{} {:.0}%", names[*a], names[*b], 100.0 * *count as f32 / changes.max(1) as f32))
            .collect();
        println!("most common changes: {}", top.join(", "));
        let pixel = span_blocks / res as f32;
        println!(
            "biomes run {:.0} blocks on average before changing ({changes} changes in {pairs} steps of {pixel:.1} blocks)",
            pairs as f32 * pixel / changes.max(1) as f32
        );
    }
    let land = nodes.iter().filter(|n| n.surface_radius > planet.sea_level).count().max(1);
    for kind in 1..=7u8 {
        let count = nodes.iter().filter(|n| n.surface_radius > planet.sea_level && n.rare_patch as u8 == kind).count();
        if count > 0 {
            println!("rare patch {kind}: {:.1}% of land", 100.0 * count as f32 / land as f32);
        }
    }
    let image = render::patch(
        &heights,
        &water,
        res,
        face,
        [cu - span_c / 2.0, cv - span_c / 2.0],
        span_c,
        planet.sea_level,
        args.get("contour", 16.0),
        render::Up::parse(&args.str("up", "surface")),
        biome_colors.as_deref(),
    );
    let path = out_dir.join(format!(
        "{}_patch_face{}_u{cu}_v{cv}_{}blocks{}.png",
        planet.name(),
        args.str("face", "+y").replace('+', "p").replace('-', "n"),
        span_blocks,
        if patches {
            "_patches"
        } else if biome_colors.is_some() {
            "_biomes"
        } else {
            ""
        }
    ));
    image.save(&path);
    println!("Wrote {}", path.display());
}

/// A cross-section through real voxel chunks, generated with the game's two-pass pipeline.
///
/// The slice follows the planet's radial lines: each image column is one direction from the
/// planet's center, and rows go up along it. So "up" in the image is always away from the planet,
/// even near cube edges, and narrow peaks can't cut through the slice at an angle.
fn slice_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let face = parse_face(&args.str("face", "+y"));
    let cu: f32 = args.get("u", 0.0);
    let cv: f32 = args.get("v", 0.0);
    let width: usize = args.get("width", 512);
    let height: usize = args.get("height", 256);
    let scale: f32 = args.get("scale", 1.0);
    let pixel: u32 = args.get("pixel", 2);

    // The surface at the slice's center, so the slice straddles it.
    let center = gpu.preview_surface(planet.params([0.0; 3], 1.0), face, [cu, cv], 0.0, 1)[0];
    let center_dir = face_direction(face, [cu, cv]);
    println!(
        "Surface at the slice's center: {:.0} blocks above sea level",
        center.surface_radius - planet.sea_level
    );
    let center_radius = center.surface_radius;
    // Horizontal spacing: how far apart neighboring directions are at the surface, in face coordinates.
    let center_point = center_dir.map(|d| d * center_radius / render::lp_radius(center_dir));
    let face_step = scale * render::length(center_dir) / render::length(center_point);

    let size = CHUNK as f32 * scale;
    let half = planet.half_blocks();
    let chunk_key = |p: [f32; 3]| p.map(|x| ((x + half) / size).floor() as i64);

    // Each pixel's voxel: column = direction (about one voxel apart at the surface), row = height.
    let mut voxels = Vec::with_capacity(width * height);
    for row in 0..height {
        for col in 0..width {
            let dir = face_direction(face, [cu + (col as f32 - width as f32 / 2.0) * face_step, cv]);
            // Rows are measured with `lp_radius`, the same distance the terrain surface is defined in,
            // so ground at a constant height comes out flat.
            let radius = center_radius + (height as f32 / 2.0 - row as f32) * scale;
            let p = dir.map(|d| d * radius / render::lp_radius(dir));
            // Snap to the voxel grid at this scale.
            let voxel = p.map(|x| ((x + half) / scale).floor() * scale - half);
            voxels.push(voxel);
        }
    }

    let mut chunk_ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut chunks = Vec::new();
    for v in &voxels {
        let key = chunk_key(*v);
        chunk_ids.entry(key).or_insert_with(|| {
            chunks.push(key.map(|k| k as f32 * size - half));
            chunks.len() - 1
        });
    }

    let start = Instant::now();
    let params: Vec<GenerationParams> = chunks.iter().map(|c| planet.params(*c, scale)).collect();
    let (values, gpu_ms) = gpu.generate_chunks(&params);
    println!(
        "Generated {} chunks (scale {scale}) in {:.0} ms ({gpu_ms:.2} ms of GPU passes)",
        chunks.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );

    let n = CHUNK as usize;
    let mut cells = Vec::with_capacity(voxels.len());
    let mut chunk_of = Vec::with_capacity(voxels.len());
    for v in &voxels {
        let id = chunk_ids[&chunk_key(*v)];
        let local: [usize; 3] = std::array::from_fn(|k| (((v[k] - chunks[id][k]) / scale).round() as usize).min(n - 1));
        let value = values[id * n * n * n + local[2] * n * n + local[1] * n + local[0]];
        cells.push(render::SliceCell::from_voxel(value.depth, value.data));
        chunk_of.push(id);
    }

    if args.get("check", 0) == 1 {
        check_slice(
            gpu,
            planet,
            &voxels,
            &cells_depths(&voxels, &chunk_ids, &chunks, &values, scale, half, size),
        );
    }

    let image = render::slice(&cells, &chunk_of, width, height, pixel);
    let path = out_dir.join(format!(
        "{}_slice_face{}_u{cu}_v{cv}_scale{scale}.png",
        planet.name(),
        args.str("face", "+y").replace('+', "p").replace('-', "n")
    ));
    image.save(&path);
    println!("Wrote {}", path.display());
}

/// Top-down view of real voxel chunks: for each column, the highest block that isn't air, so trees
/// show up. Brighter is higher.
fn top_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let face = parse_face(&args.str("face", "+y"));
    let cu: f32 = args.get("u", 0.0);
    let cv: f32 = args.get("v", 0.0);
    let width: usize = args.get("width", 256);
    let scale: f32 = args.get("scale", 1.0);
    let pixel: usize = args.get("pixel", 3);
    // Blocks of air above the ground that are searched for trees, and of ground below.
    let above = (24.0 * scale.max(1.0)) as usize;
    let below = (4.0 * scale.max(1.0)) as usize;

    let span_c = width as f32 * scale / planet.sea_level;
    let corner = [cu - span_c / 2.0, cv - span_c / 2.0];
    let surface = gpu.preview_surface(planet.params([0.0; 3], 1.0), face, corner, span_c, width as u32);

    let size = CHUNK as f32 * scale;
    let half = planet.half_blocks();
    let chunk_key = |p: [f32; 3]| p.map(|x| ((x + half) / size).floor() as i64);

    // Each column's voxels, from the top down.
    let levels = (above + below) / scale.max(1.0) as usize;
    let mut voxels = Vec::with_capacity(width * width * levels);
    for row in 0..width {
        for col in 0..width {
            let c = [
                corner[0] + (col as f32 + 0.5) / width as f32 * span_c,
                corner[1] + (row as f32 + 0.5) / width as f32 * span_c,
            ];
            let dir = face_direction(face, c);
            let ground = surface[row * width + col].surface_radius;
            for level in 0..levels {
                let radius = ground + above as f32 - level as f32 * scale;
                let p = dir.map(|d| d * radius / render::lp_radius(dir));
                voxels.push(p.map(|x| ((x + half) / scale).floor() * scale - half));
            }
        }
    }

    let mut chunk_ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut chunks = Vec::new();
    for v in &voxels {
        let key = chunk_key(*v);
        chunk_ids.entry(key).or_insert_with(|| {
            chunks.push(key.map(|k| k as f32 * size - half));
            chunks.len() - 1
        });
    }
    let start = Instant::now();
    let params: Vec<GenerationParams> = chunks.iter().map(|c| planet.params(*c, scale)).collect();
    let (values, gpu_ms) = gpu.generate_chunks(&params);
    println!(
        "Generated {} chunks (scale {scale}) in {:.0} ms ({gpu_ms:.2} ms of GPU passes)",
        chunks.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );

    let n = CHUNK as usize;
    let mut image = render::Image::new(width * pixel, width * pixel);
    let (mut trees, mut leaves) = (0usize, 0usize);
    for column in 0..width * width {
        let mut color = [0.0, 0.0, 0.0];
        for level in 0..levels {
            let v = voxels[column * levels + level];
            let id = chunk_ids[&chunk_key(v)];
            let local: [usize; 3] = std::array::from_fn(|k| (((v[k] - chunks[id][k]) / scale).round() as usize).min(n - 1));
            let value = values[id * n * n * n + local[2] * n * n + local[1] * n + local[0]];
            let cell = render::SliceCell::from_voxel(value.depth, value.data);
            if matches!(cell, render::SliceCell::Air) {
                continue;
            }
            match cell {
                render::SliceCell::Trunk => trees += 1,
                render::SliceCell::Leaves => leaves += 1,
                _ => {}
            }
            let brightness = 0.55 + 0.45 * (1.0 - level as f32 / levels as f32);
            color = cell.color().map(|c| c * brightness);
            break;
        }
        let (x, y) = (column % width, column / width);
        for dy in 0..pixel {
            for dx in 0..pixel {
                image.set(x * pixel + dx, y * pixel + dy, color);
            }
        }
    }
    println!("{trees} columns topped by trunk, {leaves} by leaves, of {}", width * width);

    let path = out_dir.join(format!(
        "{}_top_face{}_u{cu}_v{cv}_scale{scale}.png",
        planet.name(),
        args.str("face", "+y").replace('+', "p").replace('-', "n")
    ));
    image.save(&path);
    println!("Wrote {}", path.display());
}

fn cells_depths(
    voxels: &[[f32; 3]],
    chunk_ids: &HashMap<[i64; 3], usize>,
    chunks: &[[f32; 3]],
    values: &[gpu::TerrainData],
    scale: f32,
    half: f32,
    size: f32,
) -> Vec<i32> {
    let n = CHUNK as usize;
    voxels
        .iter()
        .map(|v| {
            let id = chunk_ids[&v.map(|x| ((x + half) / size).floor() as i64)];
            let local: [usize; 3] = std::array::from_fn(|k| (((v[k] - chunks[id][k]) / scale).round() as usize).min(n - 1));
            values[id * n * n * n + local[2] * n * n + local[1] * n + local[0]].depth
        })
        .collect()
}

/// Debug check (`--check=1`): compares a sample of slice voxels against the surface evaluated
/// directly in each voxel's direction.
fn check_slice(gpu: &Gpu, planet: &Planet, voxels: &[[f32; 3]], depths: &[i32]) {
    let mut bad = Vec::new();
    for (i, world) in voxels.iter().enumerate().step_by(97) {
        let abs = world.map(f32::abs);
        let axis = if abs[0] >= abs[1] && abs[0] >= abs[2] {
            0
        } else if abs[1] >= abs[2] {
            1
        } else {
            2
        };
        let q = match axis {
            0 => [world[1], world[2], world[0]],
            1 => [world[2], world[0], world[1]],
            _ => *world,
        };
        let face = axis as u32 * 2 + if q[2] >= 0.0 { 0 } else { 1 };
        let c = [q[0] / q[2].abs(), q[1] / q[2].abs()];
        let exact = gpu.preview_surface(planet.params([0.0; 3], 1.0), face, c, 0.0, 1)[0].surface_radius;
        let expected = (exact - render::lp_radius(*world)).floor() as i32;
        // Overhangs (`OVERHANG_REACH` in `default_generation.wesl`) can move the surface up to 9
        // blocks, and caves turn rock into air, so only voxels outside the overhang band count,
        // and air where rock was expected is fine.
        if expected.abs() <= 10 || (depths[i] < 0 && expected >= 0) {
            continue;
        }
        if (depths[i] - expected).abs() > 2 {
            bad.push((world, depths[i], expected));
        }
    }
    println!(
        "check: {} of {} sampled voxels differ from the direct surface by more than 2 blocks (ignoring overhangs and caves)",
        bad.len(),
        voxels.len().div_ceil(97)
    );
    for (world, depth, expected) in bad.iter().take(10) {
        println!("  voxel {world:?}: depth {depth}, expected {expected}");
    }
}

/// Checks the game's surface patch shader (used by clients to draw planets from afar): for random
/// columns, evaluating the terrain directly must find solid ground at the returned height and air
/// half a block above it.
fn patch_check_command(gpu: &Gpu, planet: &Planet) {
    use gpu::{MAX_PATCHES, PATCH_NODES, PatchParams};

    let mut state = 12345u64;
    let mut random = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };

    let planet_blocks = (planet.chunks * CHUNK) as f32;
    let patches: Vec<PatchParams> = (0..MAX_PATCHES)
        .map(|i| {
            let level = (i % 5) as i32;
            let width = planet_blocks / 2f32.powi(level);
            let cells = 2f32.powi(level);
            let corner = |r: f32| -planet_blocks / 2.0 + (r * cells).floor() * width;
            let spacing = width / 32.0;
            PatchParams {
                generation: planet.params([0.0; 3], 1.0),
                // Column (0, 0) is a border column one step outside the patch.
                region: [corner(random()) - spacing, corner(random()) - spacing, spacing, 0.0],
                face: [(i % 6) as u32; 4],
            }
        })
        .collect();
    let nodes = gpu.game_patches(&patches);

    let (mut checked, mut on_face, mut bad) = (0, 0, 0);
    for (i, patch) in patches.iter().enumerate() {
        for k in (0..PATCH_NODES * PATCH_NODES).step_by(37) {
            let height = nodes[i * PATCH_NODES * PATCH_NODES + k].surface_radius;
            let u = patch.region[0] + (k % PATCH_NODES) as f32 * patch.region[2];
            let v = patch.region[1] + (k / PATCH_NODES) as f32 * patch.region[2];
            checked += 1;
            // Only columns whose surface is on this face count; others belong to a neighboring face.
            if height < u.abs().max(v.abs()) {
                continue;
            }
            on_face += 1;
            let face = patch.face[0];
            // How far `lp_radius` at height `h` in this column is below the terrain there (positive = solid).
            let gap = |h: f32| {
                let point = face_direction(face, [u / h, v / h]).map(|x| x * h);
                let terrain = gpu.preview_surface(patch.generation, face, [u / h, v / h], 0.0, 1)[0].surface_radius;
                terrain - render::lp_radius(point)
            };
            // The returned height must be solid, with air half a block above it.
            let (below, above) = (gap(height - 0.01), gap(height + 0.5));
            if below < -0.05 || above >= 0.0 {
                bad += 1;
                if std::env::var("DEBUG_PATCH").is_ok() {
                    println!("  face {face} u {u:.0} v {v:.0}: height {height:.2}, gap below {below:.2}, gap above {above:.2}");
                }
            }
        }
    }
    println!(
        "patch-check: {checked} columns checked, {on_face} on their face, {bad} whose height isn't the top of the terrain (solid there, air half a block up)"
    );
    assert!(on_face > checked / 4, "too few columns landed on their face");
    assert!(bad == 0, "some column heights are not the top of the terrain");
}
