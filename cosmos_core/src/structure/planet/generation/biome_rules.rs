//! How a biosphere picks its biome and trees, in one place for the CPU and the GPU.
//!
//! The CPU builds its biome lookup table with [`pick_biome`], and [`rules_wgsl`] writes the same
//! logic as WGSL for the terrain shaders, which need a spot's biome to grow its trees.
//!
//! This file only uses `std`, so tools outside the game (`tools/terrain_preview`) can include it.

/// Within this many blocks of sea level, the biome elevation parameter changes by a point per
/// block, so biomes can follow the shore. Farther up or down it's [`ELEVATION_PER_BLOCK`].
pub const SHORE_BLOCKS: f32 = 10.0;
/// Elevation-parameter points per block of height beyond [`SHORE_BLOCKS`] of sea level.
pub const ELEVATION_PER_BLOCK: f32 = 0.04;

/// The biome elevation parameter (0 to 100, 50 is sea level) for terrain `height` blocks above
/// sea level. Mirrors `elevation_for_height` in `terrain.wesl`.
pub fn elevation_for_height(height: f32) -> f32 {
    let beyond = (height.abs() - SHORE_BLOCKS).max(0.0);
    let near = height.clamp(-SHORE_BLOCKS, SHORE_BLOCKS);
    (50.0 + near + height.signum() * beyond * ELEVATION_PER_BLOCK).clamp(0.0, 100.0)
}

/// How one biome of a biosphere is picked, and the trees it grows.
#[derive(Clone, Debug, PartialEq)]
pub struct BiomeRule {
    /// Ideal (elevation, humidity, temperature).
    pub ideal: [f32; 3],
    /// The (min, max) of (elevation, humidity, temperature) the biome can generate in. Max is exclusive.
    pub range: [[f32; 2]; 3],
    /// 0 for a common biome. Otherwise the biome only generates in rare patches of this kind
    /// (1 to 7), where it takes priority over common biomes.
    pub rare_patch: u8,
    /// Whether this (common) biome wins wherever its range contains the parameters, over common
    /// biomes without priority. For biomes that are mostly about where they are, like swamps on
    /// low, wet ground.
    pub priority: bool,
    /// The most of its tree cells the biome fills with trees, 0 to 1.
    pub tree_density: f32,
    /// The tree species (numbered as in the shaders) that grow here, with their relative weights.
    pub trees: Vec<(u32, f32)>,
}

impl BiomeRule {
    fn contains(&self, p: [f32; 3]) -> bool {
        (0..3).all(|k| p[k] >= self.range[k][0] && p[k] < self.range[k][1])
    }

    fn distance_squared(&self, p: [f32; 3]) -> f32 {
        (0..3).map(|k| (p[k] - self.ideal[k]).powi(2)).sum()
    }
}

/// The biome (index into `rules`) for whole-number parameters `p`: (elevation, humidity,
/// temperature) in rare patch `patch` (0 for none), and whether `p` is inside its range.
///
/// In a rare patch, a rare biome of that patch whose range contains `p` comes first. Then common
/// biomes with priority whose ranges contain `p`, then the other common biomes whose ranges
/// contain `p`: each time the one with the nearest ideal, the first one registered on ties. If no
/// range contains `p`, the nearest common biome. `None` without common biomes.
pub fn pick_biome(rules: &[BiomeRule], p: [f32; 3], patch: u8) -> Option<(usize, bool)> {
    let nearest = |kind: u8, priority_only: bool, in_range_only: bool| {
        let mut best: Option<(f32, usize)> = None;
        for (i, rule) in rules.iter().enumerate() {
            if rule.rare_patch != kind || (priority_only && !rule.priority) || (in_range_only && !rule.contains(p)) {
                continue;
            }
            let d = rule.distance_squared(p);
            if best.is_none_or(|(best_d, _)| d < best_d) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    };
    if patch != 0
        && let Some(i) = nearest(patch, false, true)
    {
        return Some((i, true));
    }
    nearest(0, true, true)
        .or_else(|| nearest(0, false, true))
        .map(|i| (i, true))
        .or_else(|| nearest(0, false, false).map(|i| (i, false)))
}

/// Formats an `f32` so WGSL reads it as an `f32`.
fn f(x: f32) -> String {
    if x.is_finite() { format!("{x:?}") } else { "0.0".into() }
}

/// WGSL for one biosphere's biomes, `num` being the biosphere's numeric id:
///
/// - `pick_biome_{num}(p: vec3<f32>, rare_patch: u32) -> u32` does what [`pick_biome`] does.
/// - `biome_trees_{num}(biome: u32, r: f32) -> vec2<f32>` gives the species of a tree growing in
///   `biome`, picked by `r` (0 to 1) by weight, and the biome's tree density. The species is 0 if
///   no trees grow there.
pub fn rules_wgsl(num: u32, rules: &[BiomeRule]) -> String {
    let mut s = String::new();

    // Same order as `pick_biome`: the patch's rare biomes, common biomes with priority in range,
    // other common biomes in range, then the nearest common biome.
    let nearest = |s: &mut String, kind: u8, priority_only: bool, in_range_only: bool| {
        for (i, rule) in rules.iter().enumerate() {
            if rule.rare_patch != kind || (priority_only && !rule.priority) {
                continue;
            }
            let [e, h, t] = rule.range;
            let mut condition = Vec::new();
            if kind != 0 {
                condition.push(format!("rare_patch == {kind}u"));
            }
            if in_range_only {
                condition.push(format!(
                    "p.x >= {} && p.x < {} && p.y >= {} && p.y < {} && p.z >= {} && p.z < {}",
                    f(e[0]),
                    f(e[1]),
                    f(h[0]),
                    f(h[1]),
                    f(t[0]),
                    f(t[1])
                ));
            }
            let found = if in_range_only { "\n            found = true;" } else { "" };
            s.push_str(&format!(
                "    if {} {{\n        let d = p - vec3({}, {}, {});\n        if dot(d, d) < best_d {{\n            best_d = dot(d, d);\n            best = {i}u;{found}\n        }}\n    }}\n",
                if condition.is_empty() { "true".to_owned() } else { condition.join(" && ") },
                f(rule.ideal[0]),
                f(rule.ideal[1]),
                f(rule.ideal[2])
            ));
        }
    };

    s.push_str(&format!("fn pick_biome_{num}(p: vec3<f32>, rare_patch: u32) -> u32 {{\n"));
    s.push_str("    var best = 0u;\n    var best_d = 3.4e38;\n    var found = false;\n");
    let rare_kinds: std::collections::BTreeSet<u8> = rules.iter().map(|r| r.rare_patch).filter(|k| *k != 0).collect();
    for kind in rare_kinds {
        nearest(&mut s, kind, false, true);
    }
    s.push_str("    if found {\n        return best;\n    }\n");
    if rules.iter().any(|r| r.priority && r.rare_patch == 0) {
        nearest(&mut s, 0, true, true);
        s.push_str("    if found {\n        return best;\n    }\n");
    }
    nearest(&mut s, 0, false, true);
    s.push_str("    if found {\n        return best;\n    }\n");
    nearest(&mut s, 0, false, false);
    s.push_str("    return best;\n}\n\n");

    s.push_str(&format!("fn biome_trees_{num}(biome: u32, r: f32) -> vec2<f32> {{\n"));
    s.push_str("    switch biome {\n");
    for (i, rule) in rules.iter().enumerate() {
        let total: f32 = rule.trees.iter().map(|(_, w)| w.max(0.0)).sum();
        if rule.tree_density <= 0.0 || total <= 0.0 {
            continue;
        }
        s.push_str(&format!("        case {i}u: {{\n"));
        let mut cumulative = 0.0;
        let last = rule.trees.iter().rposition(|(_, w)| *w > 0.0).unwrap_or(0);
        for (k, (species, weight)) in rule.trees.iter().enumerate() {
            if *weight <= 0.0 {
                continue;
            }
            cumulative += weight / total;
            if k == last {
                s.push_str(&format!(
                    "            return vec2({}, {});\n",
                    f(*species as f32),
                    f(rule.tree_density)
                ));
            } else {
                s.push_str(&format!(
                    "            if r < {} {{\n                return vec2({}, {});\n            }}\n",
                    f(cumulative),
                    f(*species as f32),
                    f(rule.tree_density)
                ));
            }
        }
        s.push_str("        }\n");
    }
    s.push_str("        default: {}\n    }\n    return vec2(0.0, 0.0);\n}\n");
    s
}

/// WGSL for `biome_trees(param: GenerationParams, p: vec4<f32>, r: f32) -> vec2<f32>` (`p` is
/// `biome_point`'s (elevation, humidity, temperature, rare patch)): the
/// [`rules_wgsl`] of every biosphere, `(numeric id, rules)`, and a function that calls the right
/// biosphere's `biome_trees_{num}` for `param.biosphere_id`.
pub fn biospheres_wgsl(biospheres: &[(u32, Vec<BiomeRule>)]) -> String {
    let mut s = String::new();
    for (num, rules) in biospheres {
        s.push_str(&rules_wgsl(*num, rules));
        s.push('\n');
    }
    s.push_str("fn biome_trees(param: GenerationParams, p: vec4<f32>, r: f32) -> vec2<f32> {\n");
    s.push_str("    switch param.biosphere_id.x {\n");
    for (num, _) in biospheres {
        s.push_str(&format!(
            "        case {num}u: {{\n            return biome_trees_{num}(pick_biome_{num}(p.xyz, u32(p.w)), r);\n        }}\n"
        ));
    }
    s.push_str("        default: {}\n    }\n    return vec2(0.0, 0.0);\n}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: [f32; 2] = [0.0, 101.0];

    fn rule(ideal: [f32; 3], range: [[f32; 2]; 3]) -> BiomeRule {
        BiomeRule {
            ideal,
            range,
            rare_patch: 0,
            priority: false,
            tree_density: 0.0,
            trees: vec![],
        }
    }

    #[test]
    fn picks_the_nearest_ideal_in_range_and_falls_back_to_the_nearest() {
        let rules = [
            rule([50.0, 50.0, 50.0], [[0.0, 60.0], ANY, ANY]),
            rule([60.0, 50.0, 10.0], [[60.0, 101.0], ANY, ANY]),
            rule([20.0, 50.0, 50.0], [[0.0, 0.0], ANY, ANY]),
        ];
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 10.0], 0), Some((0, true)));
        assert_eq!(pick_biome(&rules, [70.0, 50.0, 50.0], 0), Some((1, true)));
        assert_eq!(pick_biome(&[rules[2].clone()], [70.0, 50.0, 50.0], 0), Some((0, false)));
        assert_eq!(pick_biome(&[], [70.0, 50.0, 50.0], 0), None);
    }

    #[test]
    fn rare_biomes_only_generate_in_their_patches() {
        let mut rare = rule([50.0, 50.0, 50.0], [[0.0, 60.0], ANY, ANY]);
        rare.rare_patch = 2;
        let rules = [rule([50.0, 50.0, 50.0], [ANY; 3]), rare];
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 50.0], 0), Some((0, true)));
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 50.0], 1), Some((0, true)));
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 50.0], 2), Some((1, true)));
        // Outside its range, the patch is common ground.
        assert_eq!(pick_biome(&rules, [70.0, 50.0, 50.0], 2), Some((0, true)));
        // Rare biomes are never a fallback.
        assert_eq!(pick_biome(&rules[1..], [50.0, 50.0, 50.0], 0), None);
    }

    #[test]
    fn elevation_is_finer_near_the_sea() {
        assert_eq!(elevation_for_height(0.0), 50.0);
        assert_eq!(elevation_for_height(3.0), 53.0);
        assert_eq!(elevation_for_height(-10.0), 40.0);
        assert!((elevation_for_height(260.0) - 70.0).abs() < 1e-4);
        assert!((elevation_for_height(-260.0) - 30.0).abs() < 1e-4);
        assert!(elevation_for_height(999.0) <= 100.0);
        let mut last = elevation_for_height(-400.0);
        for h in -399..1000 {
            let e = elevation_for_height(h as f32);
            assert!(e > last, "{h}");
            last = e;
        }
    }

    #[test]
    fn priority_biomes_win_wherever_their_range_reaches() {
        let mut swamp = rule([50.0, 90.0, 50.0], [[50.0, 55.0], ANY, ANY]);
        swamp.priority = true;
        let rules = [rule([55.0, 50.0, 50.0], [ANY; 3]), swamp];
        // The forest's ideal is nearer, but the swamp has priority on low ground.
        assert_eq!(pick_biome(&rules, [52.0, 50.0, 50.0], 0), Some((1, true)));
        assert_eq!(pick_biome(&rules, [60.0, 50.0, 50.0], 0), Some((0, true)));
        let wgsl = rules_wgsl(0, &rules);
        assert_eq!(wgsl.matches("if found {").count(), 3);
    }

    #[test]
    fn ties_go_to_the_first_biome() {
        let rules = [rule([40.0, 50.0, 50.0], [ANY; 3]), rule([60.0, 50.0, 50.0], [ANY; 3])];
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 50.0], 0), Some((0, true)));
    }

    #[test]
    fn wgsl_covers_every_biome_and_its_trees() {
        let mut rules = vec![rule([50.0, 50.0, 50.0], [ANY; 3]), rule([60.0, 50.0, 10.0], [ANY; 3])];
        rules[1].tree_density = 0.5;
        rules[1].trees = vec![(1, 3.0), (2, 1.0)];
        let wgsl = rules_wgsl(7, &rules);
        assert!(wgsl.contains("fn pick_biome_7(p: vec3<f32>, rare_patch: u32) -> u32"));
        assert!(wgsl.contains("best = 1u;"));
        assert!(wgsl.contains("case 1u:"));
        assert!(wgsl.contains("if r < 0.75 {\n                return vec2(1.0, 0.5);"));
        assert!(wgsl.contains("return vec2(2.0, 0.5);"));
        // Biomes without trees fall to the default.
        assert!(!wgsl.contains("case 0u:"));
    }

    #[test]
    fn dispatcher_calls_each_biosphere() {
        let wgsl = biospheres_wgsl(&[(0, vec![rule([50.0; 3], [ANY; 3])]), (3, vec![rule([50.0; 3], [ANY; 3])])]);
        assert!(wgsl.contains("fn pick_biome_0(") && wgsl.contains("fn pick_biome_3("));
        assert!(wgsl.contains("case 3u: {\n            return biome_trees_3(pick_biome_3(p.xyz, u32(p.w)), r);"));
    }
}
