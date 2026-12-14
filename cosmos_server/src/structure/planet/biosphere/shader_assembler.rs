//! Assembles the shaders in the assets directory for terrain generation & gets it ready to be used by the server and sent to the clients.

use std::{ffi::OsStr, fs};

use bevy::{platform::collections::HashSet, prelude::*};
use cosmos_core::{
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::planet::{
        biosphere::Biosphere,
        generation::{
            biome::{Biome, BiosphereBiomesRegistry},
            biome_rules,
        },
    },
};

use super::biome::RegisterBiomesSet;

#[derive(Debug, Resource, Default)]
/// Contains every shader loaded with its path and contents to send to clients
///
/// Vec<(path, contents)>
pub struct CachedShaders(pub Vec<(String, String)>);

/// Shader templates that get the biosphere imports and `switch` filled in: (template path, name sent to clients, what each biosphere's result is assigned to).
const TEMPLATES: [(&str, &str, &str); 2] = [
    // Voxel chunk generation, used by the server and clients.
    ("cosmos/shaders/biosphere/main.wesl", "main.wesl", "surface"),
    // Surface heightfield patches, used by clients to draw planets from afar.
    ("cosmos/shaders/biosphere/surface_patches.wesl", "surface_patches.wesl", "surface"),
];

fn assemble_shaders(
    mut commands: Commands,
    registered_biospheres: Res<Registry<Biosphere>>,
    biosphere_biomes: Res<Registry<BiosphereBiomesRegistry>>,
    biomes: Res<Registry<Biome>>,
) {
    let mut import_text = String::new();
    // (numeric id) for each biosphere, in registry order.
    let mut biosphere_ids = Vec::new();

    let mut cached_shaders = CachedShaders::default();

    let mut biospheres_to_find = HashSet::default();
    // (numeric id, how its biomes are picked) for each biosphere.
    let mut biome_rules = Vec::new();

    for biosphere in registered_biospheres.iter() {
        let num = biosphere.id();
        let unlocalized_name = biosphere.unlocalized_name();
        let mut split = unlocalized_name.split(':');
        let mod_id = split.next().expect("Empty biosphere name?");
        let biosphere_name = split
            .next()
            .unwrap_or_else(|| panic!("Unlocalized names must be formatted as modid:name - {unlocalized_name} is not valid."));

        let shader_path = format!("{mod_id}/shaders/biosphere/biospheres/{biosphere_name}.wesl");
        let module_path = shader_path.trim_end_matches(".wesl").replace('/', "::");
        import_text.push_str(&format!(
            "import package::{module_path}::generate_surface as generate_surface_{num};\n"
        ));
        biospheres_to_find.insert(shader_path);
        biosphere_ids.push(num);

        match biosphere_biomes.from_id(unlocalized_name) {
            Some(registry) => biome_rules.push((num as u32, registry.biome_rules(&biomes))),
            None => warn!("Biosphere {unlocalized_name} has no biomes registered; it won't grow trees."),
        }
    }
    let biome_rules_text = biome_rules::biospheres_wgsl(&biome_rules);

    let biosphere_switch = |assign_to: &str| {
        let mut text = String::from("switch param.biosphere_id.x {\n");
        for num in &biosphere_ids {
            text.push_str(&format!(
                "        case {num}u: {{
            {assign_to} = generate_surface_{num}(param, surface_point);
            break;
        }}\n"
            ));
        }
        text.push_str(
            "        default: {
            // If this happens, the biosphere may not have been registered properly
            break;
        }
    }",
        );
        text
    };

    let template_paths = TEMPLATES.map(|(path, _, _)| path);
    recursively_add_files(
        OsStr::new("assets/cosmos/shaders/biosphere/"),
        &mut cached_shaders,
        &mut biospheres_to_find,
        &template_paths,
    )
    .unwrap_or_else(|e| panic!("Failed to load files {e:?}!"));

    if !biospheres_to_find.is_empty() {
        panic!("Failed to find biosphere generation scripts for all biospheres! Missing: {biospheres_to_find:?}");
    }

    let _ = fs::create_dir_all("assets/temp/shaders/biosphere");
    for (template_path, name, assign_to) in TEMPLATES {
        let text = fs::read_to_string(format!("assets/{template_path}"))
            .unwrap_or_else(|e| panic!("Missing {template_path} for biosphere generation: {e:?}"))
            .replace("// generate_biosphere_switch", &biosphere_switch(assign_to))
            .replace("// generate_imports", &import_text)
            .replace("// generate_biome_rules", &biome_rules_text);

        fs::write(format!("assets/temp/shaders/biosphere/{name}"), &text).expect("Failed to write biosphere generation file!");
        cached_shaders.0.push((name.to_owned(), text));
    }

    commands.insert_resource(cached_shaders);
}

fn recursively_add_files(
    path: &OsStr,
    cached_shaders: &mut CachedShaders,
    biospheres_to_find: &mut HashSet<String>,
    templates: &[&str],
) -> std::io::Result<()> {
    let contents = fs::read_dir(path)?;

    for file in contents {
        let file = file?;
        let path = file.path();
        let path_str = path.as_os_str().to_str().expect("Failed to convert OsStr to str.");
        // Remove the assets/ folder from the path because it's meaningless to the client
        let clean_path = &path_str["assets/".len()..].replacen('\\', "/", usize::MAX);

        if templates.contains(&clean_path.as_str()) {
            continue;
        }

        if path.is_file() {
            if path.extension().map(|x| x == "wesl").unwrap_or(false) {
                // Removes the "assets/" from the beginning of the path and converts any '\' to /
                biospheres_to_find.remove(clean_path);

                let shader_text = fs::read_to_string(&path)?.replacen('\r', "", usize::MAX);

                cached_shaders.0.push((clean_path.to_owned(), shader_text));
            }
        } else {
            recursively_add_files(path.as_os_str(), cached_shaders, biospheres_to_find, templates)?;
        }
    }

    Ok(())
}

pub(super) fn register(app: &mut App) {
    // Biomes must all be registered: the shaders pick biomes to grow trees.
    app.add_systems(
        OnEnter(GameState::PostLoading),
        assemble_shaders.after(RegisterBiomesSet::RegisterBiomes),
    );
}
