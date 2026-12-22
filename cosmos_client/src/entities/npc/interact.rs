//! Lets the player talk to NPCs by looking at them and pressing the interact key

use bevy::prelude::*;
use bevy_rapier3d::{
    geometry::{CollisionGroups, Group},
    plugin::ReadRapierContext,
    prelude::QueryFilter,
};
use cosmos_core::{
    block::blocks::fluid::FLUID_COLLISION_GROUP,
    ecs::compute_totally_accurate_global_transform,
    entities::npc::{InteractWithNpcMessage, NPC, NPC_INTERACTION_DISTANCE},
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter, system_sets::NetworkingSystemsSet},
    state::GameState,
    structure::{shields::SHIELD_COLLISION_GROUP, ship::pilot::Pilot},
};

use crate::{
    input::inputs::{CosmosInputs, InputChecker, InputHandler},
    rendering::MainCamera,
    ui::{components::show_cursor::no_open_menus, crosshair::CrosshairState},
};

const CROSSHAIR_ID: &str = "cosmos:looking_at_npc";

#[derive(Resource, Debug, Default, PartialEq, Eq)]
/// The NPC the local player is currently looking at and is close enough to interact with.
pub struct LookingAtNpc(pub Option<Entity>);

fn compute_looking_at_npc(
    q_camera: Query<Entity, With<MainCamera>>,
    q_player: Query<Entity, (With<LocalPlayer>, Without<Pilot>)>,
    rapier_context_access: ReadRapierContext,
    q_npc: Query<(), With<NPC>>,
    q_trans: Query<(&Transform, Option<&ChildOf>)>,
    mut looking_at: ResMut<LookingAtNpc>,
) {
    let found = (|| {
        let player = q_player.single().ok()?;
        let cam_trans = compute_totally_accurate_global_transform(q_camera.single().ok()?, &q_trans)?;
        let rapier_context = rapier_context_access.single().ok()?;

        let groups = Group::ALL & !(SHIELD_COLLISION_GROUP | FLUID_COLLISION_GROUP);

        let (hit, _) = rapier_context.cast_ray(
            cam_trans.translation(),
            cam_trans.forward().into(),
            NPC_INTERACTION_DISTANCE,
            true,
            QueryFilter::new()
                .exclude_rigid_body(player)
                .groups(CollisionGroups::new(groups, groups)),
        )?;

        q_npc.contains(hit).then_some(hit)
    })();

    looking_at.set_if_neq(LookingAtNpc(found));
}

fn indicate_looking_at_npc(looking_at: Res<LookingAtNpc>, mut q_crosshair: Query<&mut CrosshairState>) {
    if !looking_at.is_changed() {
        return;
    }

    let Ok(mut crosshair) = q_crosshair.single_mut() else {
        return;
    };

    if looking_at.0.is_some() {
        crosshair.request_indicating(CROSSHAIR_ID);
    } else {
        crosshair.remove_indicating(CROSSHAIR_ID);
    }
}

fn interact_with_npc(inputs: InputChecker, looking_at: Res<LookingAtNpc>, mut nevw_interact: NettyMessageWriter<InteractWithNpcMessage>) {
    if !inputs.check_just_pressed(CosmosInputs::Interact) {
        return;
    }

    let Some(npc) = looking_at.0 else {
        return;
    };

    nevw_interact.write(InteractWithNpcMessage { npc });
}

pub(super) fn register(app: &mut App) {
    app.init_resource::<LookingAtNpc>().add_systems(
        Update,
        (
            compute_looking_at_npc,
            indicate_looking_at_npc,
            interact_with_npc.run_if(no_open_menus),
        )
            .chain()
            .before(NetworkingSystemsSet::SyncComponents)
            .run_if(in_state(GameState::Playing)),
    );
}
