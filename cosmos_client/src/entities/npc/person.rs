//! Rendering for person NPCs

use bevy::prelude::*;
use cosmos_core::{ecs::sets::FixedUpdateSet, entities::npc::person::PersonNPC, state::GameState};

fn on_add_person(
    mut commands: Commands,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q_person: Query<Entity, Added<PersonNPC>>,
    asset_server: Res<AssetServer>,
) {
    for ent in q_person.iter() {
        commands.entity(ent).insert((
            Mesh3d(asset_server.load("cosmos/models/misc/person.obj")),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color_texture: Some(asset_server.load("cosmos/models/misc/person.png")),
                perceptual_roughness: 0.85,
                ..Default::default()
            })),
        ));
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        on_add_person
            .in_set(FixedUpdateSet::Main)
            .run_if(in_state(GameState::Playing).or_else(in_state(GameState::LoadingWorld))),
    );
}
