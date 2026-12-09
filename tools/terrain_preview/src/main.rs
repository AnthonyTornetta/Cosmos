//! Terrain preview: runs the real biosphere generation shaders on the GPU and renders PNGs.
//!
//! The shaders are compiled straight from `cosmos_server/assets/cosmos/shaders/biosphere`, so a
//! preview always reflects the current shader code. See `README.md` for usage.

mod gpu;
mod render;
mod shaders;

use std::{collections::HashMap, path::PathBuf, time::Instant};

use gpu::{Gpu, GenerationParams, SurfaceNode};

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
        }
    }

    fn params(&self, chunk_coords: [f32; 3], scale: f32) -> GenerationParams {
        GenerationParams {
            chunk_coords: [chunk_coords[0], chunk_coords[1], chunk_coords[2], 0.0],
            terrain_seed: [self.seed as u32, (self.seed >> 32) as u32, 0, 0],
            sea_level: [self.sea_level; 4],
            scale: [scale; 4],
            biosphere_id: [self.biosphere_id; 4],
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

/// Mirrors `from_face_space` in `surface_lattice.wesl`.
fn from_face_space(q: [f32; 3], axis: u32) -> [f32; 3] {
    match axis {
        0 => [q[2], q[0], q[1]],
        1 => [q[1], q[2], q[0]],
        _ => q,
    }
}

fn face_direction(face: u32, c: [f32; 2]) -> [f32; 3] {
    let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
    from_face_space([c[0], c[1], sign], face / 2)
}

fn main() {
    let args = Args::parse();
    let out_dir = PathBuf::from(args.str("out", concat!(env!("CARGO_MANIFEST_DIR"), "/out")));
    std::fs::create_dir_all(&out_dir).unwrap();

    if args.command == "help" {
        println!("{}", include_str!("../README.md"));
        return;
    }

    let compiled = shaders::compile(&out_dir);
    let gpu = Gpu::new(&compiled, args.get("seed", 1u64));
    let planet = Planet::from_args(&args, &compiled.biospheres);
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
        other => panic!("Unknown command `{other}`. Run with `help` for usage."),
    }
}

/// Whole-planet views: an equirectangular map and three globe views.
fn planet_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let res: u32 = args.get("res", 512);
    let start = Instant::now();
    let faces: Vec<Vec<SurfaceNode>> = (0..6)
        .map(|face| gpu.preview_surface(planet.params([0.0; 3], 1.0), face, [-1.0, -1.0], 2.0, res))
        .collect();
    println!("Sampled 6 x {res}^2 surface directions in {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);

    let cube = render::CubeHeights::new(faces, res, planet.sea_level);
    cube.print_stats();

    let map = render::equirect(&cube, args.get("width", 2048));
    let map_path = out_dir.join(format!("{}_map.png", planet.name()));
    map.save(&map_path);

    let globes = render::globes(&cube, args.get("globe-size", 640));
    let globe_path = out_dir.join(format!("{}_globes.png", planet.name()));
    globes.save(&globe_path);

    println!("Wrote {}\nWrote {}", map_path.display(), globe_path.display());
}

/// A close-up of part of one face, rendered at (up to) block resolution.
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
    println!("Sampled {res}^2 surface directions in {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);

    let heights: Vec<f32> = nodes.iter().map(|n| n.surface_radius - planet.sea_level).collect();
    render::print_height_stats(&heights);
    let image = render::patch(&heights, res, span_blocks / res as f32, args.get("contour", 16.0));
    let path = out_dir.join(format!(
        "{}_patch_face{}_u{cu}_v{cv}_{}blocks.png",
        planet.name(),
        args.str("face", "+y").replace('+', "p").replace('-', "n"),
        span_blocks
    ));
    image.save(&path);
    println!("Wrote {}", path.display());
}

/// A vertical cross-section through real voxel chunks, generated with the game's two-pass pipeline.
fn slice_command(args: &Args, gpu: &Gpu, planet: &Planet, out_dir: &std::path::Path) {
    let face = parse_face(&args.str("face", "+y"));
    let cu: f32 = args.get("u", 0.0);
    let cv: f32 = args.get("v", 0.0);
    let width: i64 = args.get("width", 16);
    let height: i64 = args.get("height", 4);
    let scale: f32 = args.get("scale", 1.0);
    let pixel: u32 = args.get("pixel", 2);

    let axis = face / 2;
    let sign: f32 = if face % 2 == 0 { 1.0 } else { -1.0 };
    let up_axis = axis as usize;
    let u_axis = ((axis + 1) % 3) as usize;
    let v_axis = ((axis + 2) % 3) as usize;

    // Find the surface under the slice's center so the chunks straddle it.
    let center = gpu.preview_surface(planet.params([0.0; 3], 1.0), face, [cu, cv], 0.0, 1)[0];
    let dir = face_direction(face, [cu, cv]);
    let lp = render::lp_radius(dir);
    let p0 = dir.map(|d| d * center.surface_radius / lp);

    let size = CHUNK as f32 * scale;
    let half = planet.half_blocks();
    let chunk_index = |coord: f32| ((coord + half) / size).floor() as i64;
    let chunk_min = |k: i64| k as f32 * size - half;

    let ku0 = chunk_index(p0[u_axis]) - width / 2;
    let kup0 = chunk_index(p0[up_axis]) - height / 2;
    let kv = chunk_index(p0[v_axis]);
    let local_v = (((p0[v_axis] - chunk_min(kv)) / scale).floor() as usize).min(CHUNK as usize - 1);

    let mut chunks = Vec::new();
    for ku in ku0..ku0 + width {
        for kup in kup0..kup0 + height {
            let mut c = [0.0; 3];
            c[u_axis] = chunk_min(ku);
            c[up_axis] = chunk_min(kup);
            c[v_axis] = chunk_min(kv);
            chunks.push(((ku - ku0, kup - kup0), c));
        }
    }

    let start = Instant::now();
    let params: Vec<GenerationParams> = chunks.iter().map(|(_, c)| planet.params(*c, scale)).collect();
    let (values, gpu_ms) = gpu.generate_chunks(&params);
    println!(
        "Generated {} chunks (scale {scale}) in {:.0} ms ({gpu_ms:.2} ms of GPU passes)",
        chunks.len(),
        start.elapsed().as_secs_f64() * 1000.0
    );

    let w = (width * CHUNK) as usize;
    let h = (height * CHUNK) as usize;
    let mut cells = vec![render::SliceCell::Air; w * h];
    let n = CHUNK as usize;
    for (i, ((cu_i, cup_i), c)) in chunks.iter().enumerate() {
        for a in 0..n {
            for b in 0..n {
                // a along u, b along up; build local chunk coordinates in world axis order.
                let mut local = [0usize; 3];
                local[u_axis] = a;
                local[up_axis] = b;
                local[v_axis] = local_v;
                let idx = i * n * n * n + local[2] * n * n + local[1] * n + local[0];
                let value = values[idx];

                let mut world = [0.0f32; 3];
                for k in 0..3 {
                    world[k] = c[k] + local[k] as f32 * scale;
                }

                let col = *cu_i as usize * n + a;
                let up = *cup_i as usize * n + b;
                let row = if sign > 0.0 { h - 1 - up } else { up };
                cells[row * w + col] = render::SliceCell::from_depth(value.depth, render::lp_radius(world) <= planet.sea_level);
            }
        }
    }

    let image = render::slice(&cells, w, h, pixel);
    let path = out_dir.join(format!(
        "{}_slice_face{}_u{cu}_v{cv}_scale{scale}.png",
        planet.name(),
        args.str("face", "+y").replace('+', "p").replace('-', "n")
    ));
    image.save(&path);
    println!("Wrote {}", path.display());
}
