//! Handles players interacting with (talking to) NPCs

use bevy::prelude::*;
use cosmos_core::{
    entities::npc::{InteractWithNpcMessage, NPC, NPC_INTERACTION_DISTANCE},
    netty::{server::ServerLobby, sync::events::server_event::NettyMessageReceived, system_sets::NetworkingSystemsSet},
    physics::location::Location,
    state::GameState,
};

/// Extra distance allowed on top of [`NPC_INTERACTION_DISTANCE`] to account for latency and the
/// player's camera being offset from their body.
const INTERACTION_DISTANCE_LEEWAY: f32 = 3.0;

#[derive(Message, Debug, Clone, Copy)]
/// Sent whenever a player has successfully interacted with an NPC.
///
/// This has already been validated (the NPC exists and the player was close enough to it), so
/// specific NPC types should listen for this to respond to the interaction.
pub struct NpcInteractMessage {
    /// The player that interacted with the NPC
    pub player: Entity,
    /// The NPC that was interacted with
    pub npc: Entity,
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Systems that respond to NPC interactions should go after [`NpcInteractionSet::SendInteractions`].
pub enum NpcInteractionSet {
    /// Validates client interactions and sends [`NpcInteractMessage`]s
    SendInteractions,
}

fn receive_npc_interactions(
    mut nevr_interact: MessageReader<NettyMessageReceived<InteractWithNpcMessage>>,
    mut evw_interact: MessageWriter<NpcInteractMessage>,
    lobby: Res<ServerLobby>,
    q_npc: Query<&Location, With<NPC>>,
    q_location: Query<&Location>,
) {
    const MAX_DIST: f32 = NPC_INTERACTION_DISTANCE + INTERACTION_DISTANCE_LEEWAY;

    for ev in nevr_interact.read() {
        let Some(player) = lobby.player_from_id(ev.client_id) else {
            continue;
        };

        let Ok(npc_loc) = q_npc.get(ev.npc) else {
            // Probably despawned/unloaded since the client sent this
            continue;
        };

        let Ok(player_loc) = q_location.get(player) else {
            continue;
        };

        if player_loc.distance_sqrd(npc_loc) > MAX_DIST * MAX_DIST {
            continue;
        }

        evw_interact.write(NpcInteractMessage { player, npc: ev.npc });
    }
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        NpcInteractionSet::SendInteractions
            .after(NetworkingSystemsSet::ProcessReceivedMessages)
            .before(NetworkingSystemsSet::SyncComponents),
    )
    .add_systems(
        Update,
        receive_npc_interactions
            .in_set(NpcInteractionSet::SendInteractions)
            .run_if(in_state(GameState::Playing)),
    )
    .add_message::<NpcInteractMessage>();
}
