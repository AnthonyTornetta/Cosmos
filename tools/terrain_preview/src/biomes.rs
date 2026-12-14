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
const ACACIA: u32 = 4;
const JUNGLE: u32 = 5;
const MANGROVE: u32 = 6;
const PALM: u32 = 7;
const DEAD: u32 = 8;
const GIANT_MUSHROOM: u32 = 9;
const CRYSTAL: u32 = 10;

/// Limits on (elevation, humidity, temperature), like `BiomeRange`.
#[derive(Clone, Copy)]
struct Range {
    e: [f32; 2],
    h: [f32; 2],
    t: [f32; 2],
    rare: u8,
    priority: bool,
}

impl Range {
    fn height(a: f32, b: f32) -> Self {
        Self {
            e: heights(a, b),
            h: ANY,
            t: ANY,
            rare: 0,
            priority: false,
        }
    }
    fn humidity(self, a: f32, b: f32) -> Self {
        Self { h: [a, b], ..self }
    }
    fn temperature(self, a: f32, b: f32) -> Self {
        Self { t: [a, b], ..self }
    }
    fn rare(self, rare: u8) -> Self {
        Self { rare, ..self }
    }
    fn priority(self) -> Self {
        Self { priority: true, ..self }
    }
}

/// A biome: ideal (height, humidity, temperature), range, tree density, trees and color.
type Entry = ((f32, f32, f32), Range, f32, Vec<(u32, f32)>, [f32; 3]);

/// The grass biosphere's biomes, in registration order, with their preview colors.
pub fn grass() -> Vec<(BiomeRule, [f32; 3])> {
    let lowlands = Range::height(BEACH_TOP, TREELINE);
    let shore = Range::height(SHORE_DEPTH, BEACH_TOP);
    let up_high = |from: f32| Range::height(from, f32::INFINITY);
    let biomes: Vec<Entry> = vec![
        // Ocean, shores
        (
            (-50.0, 55.0, 55.0),
            Range::height(f32::NEG_INFINITY, SHORE_DEPTH),
            0.0,
            vec![],
            [40.0, 80.0, 170.0],
        ),
        ((0.0, 50.0, 15.0), shore.temperature(0.0, 25.0), 0.0, vec![], [140.0, 135.0, 128.0]),
        ((0.0, 50.0, 45.0), shore.temperature(25.0, 62.0), 0.0, vec![], [240.0, 225.0, 160.0]),
        (
            (0.0, 50.0, 80.0),
            shore.temperature(62.0, 101.0),
            0.12,
            vec![(PALM, 1.0)],
            [250.0, 235.0, 140.0],
        ),
        // Glacier, tundra, taiga
        (
            (20.0, 50.0, 5.0),
            lowlands.temperature(0.0, 12.0),
            0.0,
            vec![],
            [190.0, 225.0, 245.0],
        ),
        (
            (20.0, 50.0, 18.0),
            lowlands.temperature(12.0, 25.0),
            0.06,
            vec![(CONIFER, 1.0), (DEAD, 1.0)],
            [215.0, 220.0, 215.0],
        ),
        (
            (20.0, 65.0, 33.0),
            lowlands.temperature(25.0, 42.0).humidity(50.0, 101.0),
            0.8,
            vec![(CONIFER, 1.0)],
            [40.0, 90.0, 60.0],
        ),
        // Plains, temperate forest
        (
            (20.0, 45.0, 48.0),
            lowlands.temperature(25.0, 62.0).humidity(0.0, 60.0),
            0.12,
            vec![(BROADLEAF, 1.0), (CONIFER, 0.3)],
            [110.0, 170.0, 70.0],
        ),
        (
            (20.0, 70.0, 52.0),
            lowlands.temperature(42.0, 62.0).humidity(60.0, 101.0),
            0.8,
            vec![(BROADLEAF, 1.0)],
            [50.0, 125.0, 45.0],
        ),
        // Jungle, savanna, desert
        (
            (20.0, 75.0, 85.0),
            lowlands.temperature(62.0, 101.0).humidity(62.0, 101.0),
            0.9,
            vec![(JUNGLE, 1.0), (BROADLEAF, 0.4)],
            [20.0, 150.0, 40.0],
        ),
        (
            (20.0, 50.0, 75.0),
            lowlands.temperature(62.0, 101.0).humidity(45.0, 62.0),
            0.1,
            vec![(ACACIA, 1.0)],
            [195.0, 180.0, 90.0],
        ),
        (
            (20.0, 30.0, 80.0),
            lowlands.temperature(62.0, 101.0).humidity(0.0, 45.0),
            0.1,
            vec![(CACTUS, 1.0)],
            [225.0, 200.0, 120.0],
        ),
        // Swamp, badlands (with priority)
        (
            (6.0, 80.0, 65.0),
            Range::height(BEACH_TOP, 14.0)
                .temperature(45.0, 85.0)
                .humidity(65.0, 101.0)
                .priority(),
            0.5,
            vec![(MANGROVE, 1.0)],
            [85.0, 95.0, 55.0],
        ),
        (
            (150.0, 35.0, 75.0),
            Range::height(40.0, TREELINE)
                .temperature(62.0, 101.0)
                .humidity(0.0, 50.0)
                .priority(),
            0.03,
            vec![(DEAD, 1.0)],
            [190.0, 95.0, 55.0],
        ),
        // Mountain, snowy peaks
        ((TREELINE, 50.0, 60.0), up_high(TREELINE), 0.0, vec![], [130.0, 130.0, 130.0]),
        (
            (SNOWLINE, 50.0, 0.0),
            up_high(SNOWLINE).temperature(0.0, 30.0),
            0.0,
            vec![],
            [245.0, 245.0, 250.0],
        ),
        // Rare: cherry grove, fungal forest, crystal fields, volcanic ashlands
        (
            (20.0, 60.0, 52.0),
            lowlands.temperature(40.0, 65.0).humidity(40.0, 101.0).rare(1),
            0.7,
            vec![(BROADLEAF, 1.0)],
            [240.0, 140.0, 190.0],
        ),
        (
            (20.0, 70.0, 50.0),
            lowlands.temperature(30.0, 75.0).humidity(50.0, 101.0).rare(2),
            0.6,
            vec![(GIANT_MUSHROOM, 1.0)],
            [150.0, 100.0, 160.0],
        ),
        (
            (100.0, 50.0, 50.0),
            up_high(20.0).rare(3),
            0.3,
            vec![(CRYSTAL, 1.0)],
            [140.0, 90.0, 235.0],
        ),
        (
            (100.0, 30.0, 70.0),
            up_high(BEACH_TOP).rare(4),
            0.02,
            vec![(DEAD, 1.0)],
            [60.0, 55.0, 60.0],
        ),
    ];
    biomes
        .into_iter()
        .map(|((height, humidity, temperature), range, tree_density, trees, color)| {
            let rule = BiomeRule {
                ideal: [elevation_for_height(height), humidity, temperature],
                range: [range.e, range.h, range.t],
                rare_patch: range.rare,
                priority: range.priority,
                tree_density,
                trees,
            };
            (rule, color)
        })
        .collect()
}

/// A distinct color for each kind of rare patch, to see where they are.
pub fn patch_color(patch: u8) -> [f32; 3] {
    [
        [230.0, 60.0, 200.0],
        [60.0, 220.0, 230.0],
        [250.0, 140.0, 20.0],
        [150.0, 60.0, 240.0],
    ][(patch as usize + 3) % 4]
}

/// The grass biomes' names, in the order of `grass`.
pub const GRASS_NAMES: [&str; 20] = [
    "ocean",
    "stony shore",
    "beach",
    "tropical beach",
    "glacier",
    "tundra",
    "taiga",
    "plains",
    "temperate forest",
    "jungle",
    "savanna",
    "desert",
    "swamp",
    "badlands",
    "mountain",
    "snowy peaks",
    "cherry grove",
    "fungal forest",
    "crystal fields",
    "volcanic ashlands",
];

/// The grass biome (index into `grass`) for (elevation, humidity, temperature) in rare patch
/// `patch`, picked the way the game does: from the values `pack_biome_parameters` stores.
pub fn grass_index(params: [f32; 3], patch: u8) -> usize {
    let [e, h, t] = params;
    let p = [
        e.clamp(0.0, 100.0).floor(),
        h.clamp(0.0, 99.999).floor(),
        t.clamp(0.0, 99.999).floor(),
    ];
    let rules: Vec<BiomeRule> = grass().into_iter().map(|(r, _)| r).collect();
    pick_biome(&rules, p, patch).expect("No grass biomes").0
}

/// The color of the grass biome for (elevation, humidity, temperature), picked the way the game
/// does: from the values `pack_biome_parameters` stores.
pub fn grass_color(params: [f32; 3], patch: u8) -> [f32; 3] {
    let [e, h, t] = params;
    let p = [
        e.clamp(0.0, 100.0).floor(),
        h.clamp(0.0, 99.999).floor(),
        t.clamp(0.0, 99.999).floor(),
    ];
    let biomes = grass();
    let rules: Vec<BiomeRule> = biomes.iter().map(|(r, _)| r.clone()).collect();
    let (i, _) = pick_biome(&rules, p, patch).expect("No grass biomes");
    biomes[i].1
}
