//! The grass biosphere's biomes, copied from `grass_biosphere.rs` and the biome files, with a
//! color for each. Picked with the game's own `biome_rules.rs`.

#[path = "../../../cosmos_core/src/structure/planet/generation/biome_rules.rs"]
#[allow(dead_code)]
pub mod biome_rules;

use biome_rules::{BiomeRule, elevation_for_height, pick_biome};

const ANY: [f32; 2] = [0.0, 101.0];

/// `grass_biosphere.rs`'s heights, in blocks above sea level.
const TREELINE: f32 = 220.0;
const SNOWLINE: f32 = 300.0;
const BEACH_TOP: f32 = 4.0;
const SHORE_DEPTH: f32 = -10.0;

/// Elevation (min, max) for heights `a` to `b`, like `BiomeRange::height`.
fn heights(a: f32, b: f32) -> [f32; 2] {
    let end = elevation_for_height(b);
    [elevation_for_height(a), if end >= 100.0 { 101.0 } else { end }]
}

/// Tree species, numbered as in `trees.wesl`.
const BROADLEAF: u32 = 1;
const CONIFER: u32 = 2;
const CACTUS: u32 = 3;

fn rule(ideal: [f32; 3], range: [[f32; 2]; 3], tree_density: f32, trees: &[(u32, f32)]) -> BiomeRule {
    BiomeRule {
        ideal,
        range,
        rare_patch: 0,
        tree_density,
        trees: trees.to_vec(),
    }
}

/// The grass biosphere's biomes, in registration order, with their preview colors.
pub fn grass() -> Vec<(BiomeRule, [f32; 3])> {
    let e = elevation_for_height;
    let lowlands = heights(BEACH_TOP, TREELINE);
    vec![
        // Ocean
        (rule([e(-50.0), 55.0, 55.0], [heights(f32::NEG_INFINITY, SHORE_DEPTH), ANY, ANY], 0.0, &[]), [40.0, 80.0, 170.0]),
        // Beach
        (rule([e(0.0), 55.0, 55.0], [heights(SHORE_DEPTH, BEACH_TOP), ANY, ANY], 0.0, &[]), [240.0, 225.0, 160.0]),
        // Plains
        (
            rule([e(20.0), 55.0, 55.0], [lowlands, ANY, ANY], 0.45, &[(BROADLEAF, 1.0), (CONIFER, 0.4)]),
            [70.0, 150.0, 60.0],
        ),
        // Desert
        (rule([e(20.0), 15.0, 85.0], [lowlands, ANY, ANY], 0.1, &[(CACTUS, 1.0)]), [225.0, 200.0, 120.0]),
        // Mountain
        (rule([e(TREELINE), 50.0, 60.0], [heights(TREELINE, f32::INFINITY), ANY, ANY], 0.0, &[]), [130.0, 130.0, 130.0]),
        // Snowy peaks
        (
            rule([e(SNOWLINE), 50.0, 0.0], [heights(SNOWLINE, f32::INFINITY), ANY, [0.0, 30.0]], 0.0, &[]),
            [245.0, 245.0, 250.0],
        ),
    ]
}

/// A distinct color for each kind of rare patch, to see where they are.
pub fn patch_color(patch: u8) -> [f32; 3] {
    [[230.0, 60.0, 200.0], [60.0, 220.0, 230.0], [250.0, 140.0, 20.0], [150.0, 60.0, 240.0]][(patch as usize + 3) % 4]
}

/// The color of the grass biome for (elevation, humidity, temperature), picked the way the game
/// does: from the values `pack_biome_parameters` stores.
pub fn grass_color(params: [f32; 3], patch: u8) -> [f32; 3] {
    let [e, h, t] = params;
    let p = [e.clamp(0.0, 100.0).floor(), h.clamp(0.0, 99.999).floor(), t.clamp(0.0, 99.999).floor()];
    let biomes = grass();
    let rules: Vec<BiomeRule> = biomes.iter().map(|(r, _)| r.clone()).collect();
    let (i, _) = pick_biome(&rules, p, patch).expect("No grass biomes");
    biomes[i].1
}
