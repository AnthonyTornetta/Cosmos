//! The grass biosphere's biomes, copied from `grass_biosphere.rs` and the biome files, with a
//! color for each. Picked with the game's own `biome_rules.rs`.

#[path = "../../../cosmos_core/src/structure/planet/generation/biome_rules.rs"]
#[allow(dead_code)]
pub mod biome_rules;

use biome_rules::{BiomeRule, pick_biome};

const ANY: [f32; 2] = [0.0, 101.0];
/// Below the treeline (`TREELINE_ELEVATION`).
const LOWLANDS: [f32; 2] = [0.0, 61.0];

/// Tree species, numbered as in `trees.wesl`.
const BROADLEAF: u32 = 1;
const CONIFER: u32 = 2;
const CACTUS: u32 = 3;

fn rule(ideal: [f32; 3], range: [[f32; 2]; 3], tree_density: f32, trees: &[(u32, f32)]) -> BiomeRule {
    BiomeRule {
        ideal,
        range,
        tree_density,
        trees: trees.to_vec(),
    }
}

/// The grass biosphere's biomes, in registration order, with their preview colors.
pub fn grass() -> Vec<(BiomeRule, [f32; 3])> {
    vec![
        // Ocean
        (rule([49.0, 55.0, 55.0], [LOWLANDS, ANY, ANY], 0.0, &[]), [40.0, 80.0, 170.0]),
        // Plains
        (
            rule([50.0, 55.0, 55.0], [LOWLANDS, ANY, ANY], 0.45, &[(BROADLEAF, 1.0), (CONIFER, 0.4)]),
            [70.0, 150.0, 60.0],
        ),
        // Desert
        (rule([50.0, 15.0, 85.0], [LOWLANDS, ANY, ANY], 0.1, &[(CACTUS, 1.0)]), [225.0, 200.0, 120.0]),
        // Mountain
        (rule([61.0, 50.0, 60.0], [[61.0, 101.0], ANY, ANY], 0.0, &[]), [130.0, 130.0, 130.0]),
        // Snowy peaks
        (rule([65.0, 50.0, 0.0], [[65.0, 101.0], ANY, [0.0, 30.0]], 0.0, &[]), [245.0, 245.0, 250.0]),
    ]
}

/// The color of the grass biome for (elevation, humidity, temperature), picked the way the game
/// does: from the values `pack_biome_parameters` stores.
pub fn grass_color(params: [f32; 3]) -> [f32; 3] {
    let [e, h, t] = params;
    let p = [e.clamp(0.0, 100.0).floor(), h.clamp(0.0, 99.999).floor(), t.clamp(0.0, 99.999).floor()];
    let biomes = grass();
    let rules: Vec<BiomeRule> = biomes.iter().map(|(r, _)| r.clone()).collect();
    let (i, _) = pick_biome(&rules, p).expect("No grass biomes");
    biomes[i].1
}
