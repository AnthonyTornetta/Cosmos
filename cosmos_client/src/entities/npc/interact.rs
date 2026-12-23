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
    entities::npc::{InteractWithNpcMessage, NPC, NPC_INTERACTION_DISTANCE, StopInteractingWithNpcMessage},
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

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
/// Put this on the root of any menu that's part of talking to this NPC.
///
/// Once there are no menus left with this for an NPC, the server is told the player is done
/// talking to it. Moving from one of these menus to another (such as from an NPC's dialogue to its
/// shop) keeps the conversation going, as long as the new menu is open by the time the old one is
/// despawned.
pub struct TalkingToNpc(pub Entity);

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

/// Tells the server when the player stops talking to an NPC (all its [`TalkingToNpc`] menus are
/// closed).
///
/// Runs in [`PostUpdate`], since menus are despawned in [`First`] and opened during [`Update`]. This
/// way, switching from one menu to another doesn't look like the conversation ended.
fn send_stopped_talking(
    q_talking: Query<&TalkingToNpc>,
    mut talking_to: Local<Vec<Entity>>,
    mut nevw_stop: NettyMessageWriter<StopInteractingWithNpcMessage>,
) {
    let now_talking_to = q_talking.iter().map(|t| t.0).fold(vec![], |mut npcs, npc| {
        if !npcs.contains(&npc) {
            npcs.push(npc);
        }
        npcs
    });

    for &npc in talking_to.iter().filter(|npc| !now_talking_to.contains(npc)) {
        nevw_stop.write(StopInteractingWithNpcMessage { npc });
    }

    *talking_to = now_talking_to;
}

pub(super) fn register(app: &mut App) {
    app.add_systems(PostUpdate, send_stopped_talking.run_if(in_state(GameState::Playing)));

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
