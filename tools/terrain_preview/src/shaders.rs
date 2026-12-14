//! Compiles the biosphere WESL shaders to WGSL, the same way the server assembles them.

use std::{fs, path::Path};

use wesl::{
    CompileOptions,
    resolver::FileResolver,
    syntax::{ModulePath, PathOrigin},
};

const BIOSPHERE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cosmos_server/assets/cosmos/shaders/biosphere");

pub struct CompiledShaders {
    /// The game's two-pass generation shader (`generate_surface_lattice` + `main`).
    pub game: String,
    /// A single pass that evaluates a biosphere's surface for a grid of directions.
    pub preview: String,
    /// The game's surface patch shader (`surface_patches.wesl`), which clients use to draw planets from afar.
    pub patches: String,
    /// Biosphere names, indexed by the id used in `GenerationParams::biosphere_id`.
    pub biospheres: Vec<String>,
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// Builds the import list and `switch` that `shader_assembler.rs` builds on the server.
fn biosphere_switch(biospheres: &[String], assign: &str) -> (String, String) {
    let mut imports = String::new();
    let mut switch = String::from("switch param.biosphere_id.x {\n");
    for (id, name) in biospheres.iter().enumerate() {
        imports.push_str(&format!(
            "import package::cosmos::shaders::biosphere::biospheres::{name}::generate_surface as generate_surface_{id};\n"
        ));
        switch.push_str(&format!(
            "        case {id}u: {{\n            {assign} = generate_surface_{id}(param, surface_point);\n            break;\n        }}\n"
        ));
    }
    switch.push_str("        default: {\n            break;\n        }\n    }");
    (imports, switch)
}

const PREVIEW_MAIN: &str = r#"
import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    lp_radius,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
    face_axis,
    face_sign,
    from_face_space,
};

// generate_imports

struct PreviewParams {
    generation: GenerationParams,
    /// xy: face coordinates of the region's corner, z: the region's size in face coordinates.
    region: vec4<f32>,
    /// x: face, y: resolution (pixels per side).
    output: vec4<u32>,
}

// 5-7 are the game's (`columns` and the planet map).
@group(0) @binding(8) var<storage, read_write> preview: array<SurfaceNode>;
@group(0) @binding(9) var<uniform> preview_params: PreviewParams;

@compute @workgroup_size(256)
fn preview_surface(@builtin(global_invocation_id) invocation_id: vec3<u32>) {
    let idx = invocation_id.x;
    let res = preview_params.output.y;
    if idx >= res * res {
        return;
    }

    let pixel = vec2<f32>(f32(idx % res), f32(idx / res)) + 0.5;
    let c = preview_params.region.xy + pixel / f32(res) * preview_params.region.z;
    let face = preview_params.output.x;
    let direction = from_face_space(vec3(c, face_sign(face)), face_axis(face));

    let param = preview_params.generation;
    let surface_point = direction * (param.sea_level.x / lp_radius(direction));

    // generate_biosphere_switch
}
"#;

fn compile_module(root: &Path, name: &str) -> String {
    let resolver = FileResolver::new(root);
    let path = ModulePath::new(PathOrigin::Absolute, vec![name.to_owned()]);
    match wesl::compile(&path, &CompileOptions::default(), &resolver) {
        Ok(result) => result.to_string(),
        Err(e) => panic!("Failed to compile {name}.wesl:\n{e}"),
    }
}

/// `species`, if set, makes every grass biome with trees grow only that species (numbered as in
/// `trees.wesl`), densely, to look at its shape.
pub fn compile(out_dir: &Path, species: Option<u32>) -> CompiledShaders {
    let root = out_dir.join("wesl");
    let _ = fs::remove_dir_all(&root);
    let biosphere_root = root.join("cosmos/shaders/biosphere");
    copy_dir(Path::new(BIOSPHERE_DIR), &biosphere_root);

    let mut biospheres: Vec<String> = fs::read_dir(biosphere_root.join("biospheres"))
        .unwrap()
        .filter_map(|e| {
            let path = e.unwrap().path();
            (path.extension()? == "wesl").then(|| path.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    biospheres.sort();

    // Only the grass biosphere's biomes are copied here; the others grow no trees in previews.
    let rules: Vec<(u32, Vec<_>)> = biospheres
        .iter()
        .enumerate()
        .map(|(id, name)| {
            let rules = if name == "grass" {
                let mut rules: Vec<_> = crate::biomes::grass().into_iter().map(|(rule, _)| rule).collect();
                if let Some(species) = species {
                    for rule in rules.iter_mut().filter(|r| r.tree_density > 0.0) {
                        rule.trees = vec![(species, 1.0)];
                        rule.tree_density = 0.9;
                    }
                }
                rules
            } else {
                vec![]
            };
            (id as u32, rules)
        })
        .collect();
    let biome_rules = crate::biomes::biome_rules::biospheres_wgsl(&rules);

    let main_text = fs::read_to_string(biosphere_root.join("main.wesl")).unwrap();
    let (imports, switch) = biosphere_switch(&biospheres, "surface");
    let game_main = main_text
        .replace("// generate_imports", &imports)
        .replace("// generate_biosphere_switch", &switch)
        .replace("// generate_biome_rules", &biome_rules);
    fs::write(root.join("game_main.wesl"), game_main).unwrap();

    let patches_text = fs::read_to_string(biosphere_root.join("surface_patches.wesl")).unwrap();
    let (imports, switch) = biosphere_switch(&biospheres, "surface");
    let game_patches = patches_text
        .replace("// generate_imports", &imports)
        .replace("// generate_biosphere_switch", &switch)
        .replace("// generate_biome_rules", &biome_rules);
    fs::write(root.join("game_patches.wesl"), game_patches).unwrap();

    let (imports, switch) = biosphere_switch(&biospheres, "preview[idx]");
    let preview_main = PREVIEW_MAIN
        .replace("// generate_imports", &imports)
        .replace("// generate_biosphere_switch", &switch);
    fs::write(root.join("preview_main.wesl"), preview_main).unwrap();

    CompiledShaders {
        game: compile_module(&root, "game_main"),
        preview: compile_module(&root, "preview_main"),
        patches: compile_module(&root, "game_patches"),
        biospheres,
    }
}
