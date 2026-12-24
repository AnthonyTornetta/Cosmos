//! Shared types for random events (things that randomly happen to players as they play, such as
//! pirate ambushes). The events themselves are run by the server.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netty::sync::events::netty_event::{IdentifiableMessage, MessageReceiver, NettyMessage, SyncedMessageImpl};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize)]
/// The general disposition of a random event towards the players.
///
/// Each category has its own countdown, so events in the same category are paced together.
pub enum RandomEventCategory {
    /// Events that put the player in danger (such as pirate ambushes).
    ///
    /// These never occur on peaceful servers.
    Hostile,
    /// Events that help the player (such as finding a derelict ship).
    Positive,
    /// Events that are neither for nor against the player (such as a merchant offering a quest).
    Neutral,
}

impl RandomEventCategory {
    /// Every category, in priority order. If a player is due for several categories at once,
    /// the earliest one that has an event able to happen is chosen.
    pub const ALL: [Self; 3] = [Self::Hostile, Self::Positive, Self::Neutral];

    /// This category's position in [`Self::ALL`]
    pub const fn index(&self) -> usize {
        match self {
            Self::Hostile => 0,
            Self::Positive => 1,
            Self::Neutral => 2,
        }
    }
}

#[derive(Message, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
/// Sent to each player a random event happens to, so they can be told about it.
pub struct RandomEventStartedMessage {
    /// The kind of event this is
    pub category: RandomEventCategory,
    /// A short name for the event, such as "Pirate ambush"
    pub title: String,
    /// A sentence telling the player what is happening
    pub description: String,
}

impl IdentifiableMessage for RandomEventStartedMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:random_event_started"
    }
}

impl NettyMessage for RandomEventStartedMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Client
    }
}

pub(super) fn register(app: &mut App) {
    app.add_netty_message::<RandomEventStartedMessage>();
}
