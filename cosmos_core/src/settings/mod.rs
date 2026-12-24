//! Settings for the server that may need to be configured by the client in a single-player context

use std::{fmt::Display, str::FromStr};

use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
/// The gamemode the players will be set to next time they connect
pub enum WorldGamemode {
    #[default]
    /// Survival mode
    Survival,
    /// Creative mode
    Creative,
}

/// Used when loading a world to determine basic settings.
///
/// Any setting saved in the file will be overridden by the arguments passed to the server
#[derive(Serialize, Deserialize)]
pub struct WorldSettings {
    /// The gamemode the players will be set to next time they connect
    pub gamemode: WorldGamemode,
    /// If any asteroids should spawn
    pub asteroids: bool,
    /// If enemies should be prevented from spawning
    pub peaceful: bool,
    /// If any planets should spawn
    pub planets: bool,
    /// If any merchant ships should spawn
    pub merchant_ships: bool,
    /// Decides how often random events happen, and how they are chosen
    #[serde(default)]
    pub storyteller: StorytellerKind,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self {
            planets: true,
            gamemode: WorldGamemode::Survival,
            peaceful: false,
            merchant_ships: true,
            asteroids: true,
            storyteller: StorytellerKind::default(),
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// The storyteller decides the pacing of random events (such as pirate ambushes and merchant
/// encounters) and how they are chosen.
pub enum StorytellerKind {
    #[default]
    /// Steady pacing, with time to recover between threats.
    Balanced,
    /// Rarer, weaker threats and more frequent friendly encounters.
    Calm,
    /// Anything can happen at any time.
    Chaotic,
}

impl StorytellerKind {
    /// Every storyteller
    pub const ALL: [Self; 3] = [Self::Balanced, Self::Calm, Self::Chaotic];

    /// The name used for this storyteller in settings files and on the command line
    pub fn name(&self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Calm => "calm",
            Self::Chaotic => "chaotic",
        }
    }
}

impl Display for StorytellerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for StorytellerKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|x| x.name().eq_ignore_ascii_case(s))
            .ok_or_else(|| format!("Unknown storyteller '{s}' - expected one of: balanced, calm, chaotic"))
    }
}
