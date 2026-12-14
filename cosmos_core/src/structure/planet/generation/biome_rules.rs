//! How a biosphere picks its biome and trees, in one place for the CPU and the GPU.
//!
//! The CPU builds its biome lookup table with [`pick_biome`], and [`rules_wgsl`] writes the same
//! logic as WGSL for the terrain shaders, which need a spot's biome to grow its trees.
//!
//! This file only uses `std`, so tools outside the game (`tools/terrain_preview`) can include it.

/// How one biome of a biosphere is picked, and the trees it grows.
#[derive(Clone, Debug, PartialEq)]
pub struct BiomeRule {
    /// Ideal (elevation, humidity, temperature).
    pub ideal: [f32; 3],
    /// The (min, max) of (elevation, humidity, temperature) the biome can generate in. Max is exclusive.
    pub range: [[f32; 2]; 3],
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
/// temperature), and whether `p` is inside its range.
///
/// Among the biomes whose ranges contain `p`, the one with the nearest ideal; the first one
/// registered on ties. If no range contains `p`, the nearest of all. `None` without biomes.
pub fn pick_biome(rules: &[BiomeRule], p: [f32; 3]) -> Option<(usize, bool)> {
    let nearest = |in_range_only: bool| {
        let mut best: Option<(f32, usize)> = None;
        for (i, rule) in rules.iter().enumerate() {
            if in_range_only && !rule.contains(p) {
                continue;
            }
            let d = rule.distance_squared(p);
            if best.is_none_or(|(best_d, _)| d < best_d) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    };
    nearest(true).map(|i| (i, true)).or_else(|| nearest(false).map(|i| (i, false)))
}

/// Formats an `f32` so WGSL reads it as an `f32`.
fn f(x: f32) -> String {
    if x.is_finite() {
        format!("{x:?}")
    } else {
        "0.0".into()
    }
}

/// WGSL for one biosphere's biomes, `num` being the biosphere's numeric id:
///
/// - `pick_biome_{num}(p: vec3<f32>) -> u32` does what [`pick_biome`] does.
/// - `biome_trees_{num}(biome: u32, r: f32) -> vec2<f32>` gives the species of a tree growing in
///   `biome`, picked by `r` (0 to 1) by weight, and the biome's tree density. The species is 0 if
///   no trees grow there.
pub fn rules_wgsl(num: u32, rules: &[BiomeRule]) -> String {
    let mut s = String::new();

    s.push_str(&format!("fn pick_biome_{num}(p: vec3<f32>) -> u32 {{\n"));
    s.push_str("    var best = 0u;\n    var best_d = 3.4e38;\n    var found = false;\n");
    for (i, rule) in rules.iter().enumerate() {
        let [e, h, t] = rule.range;
        s.push_str(&format!(
            "    if p.x >= {} && p.x < {} && p.y >= {} && p.y < {} && p.z >= {} && p.z < {} {{\n",
            f(e[0]),
            f(e[1]),
            f(h[0]),
            f(h[1]),
            f(t[0]),
            f(t[1])
        ));
        s.push_str(&format!(
            "        let d = p - vec3({}, {}, {});\n        if dot(d, d) < best_d {{\n            best_d = dot(d, d);\n            best = {i}u;\n            found = true;\n        }}\n    }}\n",
            f(rule.ideal[0]),
            f(rule.ideal[1]),
            f(rule.ideal[2])
        ));
    }
    s.push_str("    if found {\n        return best;\n    }\n");
    for (i, rule) in rules.iter().enumerate() {
        s.push_str(&format!(
            "    {{\n        let d = p - vec3({}, {}, {});\n        if dot(d, d) < best_d {{\n            best_d = dot(d, d);\n            best = {i}u;\n        }}\n    }}\n",
            f(rule.ideal[0]),
            f(rule.ideal[1]),
            f(rule.ideal[2])
        ));
    }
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
                s.push_str(&format!("            return vec2({}, {});\n", f(*species as f32), f(rule.tree_density)));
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

/// WGSL for `biome_trees(param: GenerationParams, p: vec3<f32>, r: f32) -> vec2<f32>`: the
/// [`rules_wgsl`] of every biosphere, `(numeric id, rules)`, and a function that calls the right
/// biosphere's `biome_trees_{num}` for `param.biosphere_id`.
pub fn biospheres_wgsl(biospheres: &[(u32, Vec<BiomeRule>)]) -> String {
    let mut s = String::new();
    for (num, rules) in biospheres {
        s.push_str(&rules_wgsl(*num, rules));
        s.push('\n');
    }
    s.push_str("fn biome_trees(param: GenerationParams, p: vec3<f32>, r: f32) -> vec2<f32> {\n");
    s.push_str("    switch param.biosphere_id.x {\n");
    for (num, _) in biospheres {
        s.push_str(&format!(
            "        case {num}u: {{\n            return biome_trees_{num}(pick_biome_{num}(p), r);\n        }}\n"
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
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 10.0]), Some((0, true)));
        assert_eq!(pick_biome(&rules, [70.0, 50.0, 50.0]), Some((1, true)));
        assert_eq!(pick_biome(&[rules[2].clone()], [70.0, 50.0, 50.0]), Some((0, false)));
        assert_eq!(pick_biome(&[], [70.0, 50.0, 50.0]), None);
    }

    #[test]
    fn ties_go_to_the_first_biome() {
        let rules = [rule([40.0, 50.0, 50.0], [ANY; 3]), rule([60.0, 50.0, 50.0], [ANY; 3])];
        assert_eq!(pick_biome(&rules, [50.0, 50.0, 50.0]), Some((0, true)));
    }

    #[test]
    fn wgsl_covers_every_biome_and_its_trees() {
        let mut rules = vec![rule([50.0, 50.0, 50.0], [ANY; 3]), rule([60.0, 50.0, 10.0], [ANY; 3])];
        rules[1].tree_density = 0.5;
        rules[1].trees = vec![(1, 3.0), (2, 1.0)];
        let wgsl = rules_wgsl(7, &rules);
        assert!(wgsl.contains("fn pick_biome_7(p: vec3<f32>) -> u32"));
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
        assert!(wgsl.contains("case 3u: {\n            return biome_trees_3(pick_biome_3(p), r);"));
    }
}
