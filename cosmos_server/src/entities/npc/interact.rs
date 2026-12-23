//! Handles players interacting with (talking to) NPCs

use bevy::prelude::*;
use cosmos_core::{
    entities::npc::{InteractWithNpcMessage, NPC, NPC_INTERACTION_DISTANCE, StopInteractingWithNpcMessage},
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

/// How far away a player can get from an NPC before they're no longer considered to be talking to
/// it. This is the same as how far away a player can trade from.
const CONVERSATION_DISTANCE: f32 = 16.0;

#[derive(Component, Debug)]
/// On an NPC that players are currently interacting with (talking to).
///
/// A player is added when they interact with the NPC, and removed once their client says they're
/// done, they get too far away, or they leave. This is removed once no players are left.
pub struct InConversation {
    players: Vec<Entity>,
}

impl InConversation {
    /// The players interacting with this NPC
    pub fn players(&self) -> &[Entity] {
        &self.players
    }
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

fn start_conversations(
    mut commands: Commands,
    mut evr_interact: MessageReader<NpcInteractMessage>,
    mut q_conversation: Query<&mut InConversation>,
) {
    let mut new_conversations: Vec<(Entity, Vec<Entity>)> = vec![];

    for ev in evr_interact.read() {
        if let Ok(mut conversation) = q_conversation.get_mut(ev.npc) {
            if !conversation.players.contains(&ev.player) {
                conversation.players.push(ev.player);
            }
        } else if let Some((_, players)) = new_conversations.iter_mut().find(|(npc, _)| *npc == ev.npc) {
            if !players.contains(&ev.player) {
                players.push(ev.player);
            }
        } else {
            new_conversations.push((ev.npc, vec![ev.player]));
        }
    }

    for (npc, players) in new_conversations {
        if let Ok(mut ecmds) = commands.get_entity(npc) {
            ecmds.insert(InConversation { players });
        }
    }
}

fn end_conversations(
    mut commands: Commands,
    mut nevr_stop: MessageReader<NettyMessageReceived<StopInteractingWithNpcMessage>>,
    lobby: Res<ServerLobby>,
    mut q_conversation: Query<(Entity, &mut InConversation, &Location)>,
    q_location: Query<&Location>,
) {
    for ev in nevr_stop.read() {
        let Some(player) = lobby.player_from_id(ev.client_id) else {
            continue;
        };

        if let Ok((_, mut conversation, _)) = q_conversation.get_mut(ev.npc) {
            conversation.players.retain(|p| *p != player);
        }
    }

    for (npc, mut conversation, npc_loc) in q_conversation.iter_mut() {
        conversation.players.retain(|player| {
            q_location
                .get(*player)
                .is_ok_and(|player_loc| player_loc.distance_sqrd(npc_loc) <= CONVERSATION_DISTANCE * CONVERSATION_DISTANCE)
        });

        if conversation.players.is_empty() {
            commands.entity(npc).remove::<InConversation>();
        }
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
    .add_systems(
        Update,
        (start_conversations, end_conversations)
            .chain()
            .after(NpcInteractionSet::SendInteractions)
            .before(NetworkingSystemsSet::SyncComponents)
            .run_if(in_state(GameState::Playing)),
    )
    .add_message::<NpcInteractMessage>();
}
