//! The storyteller decides how often each category of random event happens, how dangerous they
//! are, and how the specific event is chosen.
//!
//! It is selected per-world via the `storyteller` world setting (or `--storyteller` on the
//! command line).

use std::time::Duration;

use bevy::prelude::*;
use cosmos_core::{settings::StorytellerKind, universe::SectorDangerRange};

use crate::settings::ServerSettings;

use super::RandomEventCategory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect)]
/// How a choice is made between several options (events, strategies, etc.)
pub enum WeightMode {
    /// Options with a higher weight are picked more often
    Weighted,
    /// Every available option is equally likely, ignoring weights
    Uniform,
}

#[derive(Debug, Clone, Copy, Reflect)]
/// How fast a category's countdown runs, relative to real time, at each danger level.
///
/// - `> 0.0` - The countdown runs, and events of this category can happen here.
/// - `0.0` - The countdown is paused, and events of this category cannot happen here.
/// - `< 0.0` - The countdown is pushed back (never beyond its original length), and events of
///   this category cannot happen here.
pub struct DangerRates {
    /// Rate in [`SectorDangerRange::VeryPeaceful`] sectors
    pub very_peaceful: f64,
    /// Rate in [`SectorDangerRange::Peaceful`] sectors
    pub peaceful: f64,
    /// Rate in [`SectorDangerRange::Neutral`] sectors
    pub neutral: f64,
    /// Rate in [`SectorDangerRange::Dangerous`] sectors
    pub dangerous: f64,
    /// Rate in [`SectorDangerRange::VeryDangerous`] sectors
    pub very_dangerous: f64,
}

impl DangerRates {
    /// The same rate everywhere
    pub const fn uniform(rate: f64) -> Self {
        Self {
            very_peaceful: rate,
            peaceful: rate,
            neutral: rate,
            dangerous: rate,
            very_dangerous: rate,
        }
    }

    /// The rate for this danger level
    pub fn rate(&self, danger: SectorDangerRange) -> f64 {
        match danger {
            SectorDangerRange::VeryPeaceful => self.very_peaceful,
            SectorDangerRange::Peaceful => self.peaceful,
            SectorDangerRange::Neutral => self.neutral,
            SectorDangerRange::Dangerous => self.dangerous,
            SectorDangerRange::VeryDangerous => self.very_dangerous,
        }
    }
}

#[derive(Debug, Clone, Copy, Reflect)]
/// The pacing of one [`RandomEventCategory`]
pub struct CategoryPacing {
    /// The minimum countdown before a player's first event of this category
    pub first_delay: Duration,
    /// The minimum countdown between events of this category
    pub min_delay: Duration,
    /// Up to `delay * variance` extra time is randomly added on top of each delay
    pub variance: f64,
    /// How fast the countdown runs in each danger level
    pub danger_rates: DangerRates,
    /// Multiplies the difficulty budget of events in this category
    pub budget_scale: f32,
}

impl CategoryPacing {
    fn roll(&self, min_delay: Duration) -> f64 {
        let min_secs = min_delay.as_secs_f64();
        min_secs + rand::random::<f64>() * min_secs * self.variance
    }

    /// Rolls the countdown for a player's first event of this category (in seconds)
    pub fn roll_first_delay(&self) -> f64 {
        self.roll(self.first_delay)
    }

    /// Rolls the countdown between events of this category (in seconds)
    pub fn roll_delay(&self) -> f64 {
        self.roll(self.min_delay)
    }
}

#[derive(Resource, Debug, Clone, Reflect)]
#[reflect(Resource, Debug)]
/// Decides the pacing of random events and how they are chosen.
pub struct Storyteller {
    /// The name of this storyteller
    pub name: String,
    /// Pacing of [`RandomEventCategory::Hostile`] events
    pub hostile: CategoryPacing,
    /// Pacing of [`RandomEventCategory::Positive`] events
    pub positive: CategoryPacing,
    /// Pacing of [`RandomEventCategory::Neutral`] events
    pub neutral: CategoryPacing,
    /// After any random event happens to a player, no other random event (of any category) will
    /// happen to them for this long.
    pub quiet_period: Duration,
    /// How events (and their variants) are chosen
    pub weight_mode: WeightMode,
    /// Every event's difficulty budget is multiplied by a random value in this range
    pub budget_roll: (f32, f32),
}

impl Storyteller {
    const HOSTILE_RATES: DangerRates = DangerRates {
        very_peaceful: -0.1,
        peaceful: -0.1,
        neutral: 0.0,
        dangerous: 1.0,
        very_dangerous: 3.0,
    };

    /// Steady pacing, with time to recover between threats.
    pub fn balanced() -> Self {
        Self {
            name: StorytellerKind::Balanced.name().into(),
            hostile: CategoryPacing {
                first_delay: Duration::from_mins(30),
                min_delay: Duration::from_mins(30),
                variance: 3.0,
                danger_rates: Self::HOSTILE_RATES,
                budget_scale: 1.0,
            },
            positive: CategoryPacing {
                first_delay: Duration::from_mins(45),
                min_delay: Duration::from_mins(90),
                variance: 1.0,
                danger_rates: DangerRates {
                    very_peaceful: 1.5,
                    peaceful: 1.25,
                    neutral: 1.0,
                    dangerous: 0.5,
                    very_dangerous: 0.25,
                },
                budget_scale: 1.0,
            },
            neutral: CategoryPacing {
                first_delay: Duration::from_mins(60),
                min_delay: Duration::from_mins(120),
                variance: 0.5,
                danger_rates: DangerRates::uniform(1.0),
                budget_scale: 1.0,
            },
            quiet_period: Duration::from_mins(10),
            weight_mode: WeightMode::Weighted,
            budget_roll: (1.0, 1.0),
        }
    }

    /// Rarer, weaker threats and more frequent friendly encounters.
    pub fn calm() -> Self {
        Self {
            name: StorytellerKind::Calm.name().into(),
            hostile: CategoryPacing {
                first_delay: Duration::from_mins(60),
                min_delay: Duration::from_mins(60),
                variance: 3.0,
                danger_rates: DangerRates {
                    very_peaceful: -0.2,
                    peaceful: -0.2,
                    neutral: 0.0,
                    dangerous: 1.0,
                    very_dangerous: 2.0,
                },
                budget_scale: 0.75,
            },
            positive: CategoryPacing {
                first_delay: Duration::from_mins(30),
                min_delay: Duration::from_mins(60),
                variance: 1.0,
                danger_rates: DangerRates {
                    very_peaceful: 2.0,
                    peaceful: 1.5,
                    neutral: 1.0,
                    dangerous: 0.75,
                    very_dangerous: 0.5,
                },
                budget_scale: 1.0,
            },
            neutral: CategoryPacing {
                first_delay: Duration::from_mins(30),
                min_delay: Duration::from_mins(60),
                variance: 0.5,
                danger_rates: DangerRates::uniform(1.0),
                budget_scale: 1.0,
            },
            quiet_period: Duration::from_mins(15),
            weight_mode: WeightMode::Weighted,
            budget_roll: (1.0, 1.0),
        }
    }

    /// Anything can happen at any time.
    pub fn chaotic() -> Self {
        Self {
            name: StorytellerKind::Chaotic.name().into(),
            hostile: CategoryPacing {
                first_delay: Duration::from_mins(10),
                min_delay: Duration::from_mins(10),
                variance: 9.0,
                danger_rates: DangerRates {
                    very_peaceful: -0.1,
                    peaceful: 0.0,
                    neutral: 0.25,
                    dangerous: 1.0,
                    very_dangerous: 3.0,
                },
                budget_scale: 1.0,
            },
            positive: CategoryPacing {
                first_delay: Duration::from_mins(15),
                min_delay: Duration::from_mins(20),
                variance: 8.0,
                danger_rates: DangerRates::uniform(1.0),
                budget_scale: 1.0,
            },
            neutral: CategoryPacing {
                first_delay: Duration::from_mins(20),
                min_delay: Duration::from_mins(30),
                variance: 6.0,
                danger_rates: DangerRates::uniform(1.0),
                budget_scale: 1.0,
            },
            quiet_period: Duration::from_mins(5),
            weight_mode: WeightMode::Uniform,
            budget_roll: (0.5, 1.5),
        }
    }

    /// Creates the storyteller for this setting
    pub fn from_kind(kind: StorytellerKind) -> Self {
        match kind {
            StorytellerKind::Balanced => Self::balanced(),
            StorytellerKind::Calm => Self::calm(),
            StorytellerKind::Chaotic => Self::chaotic(),
        }
    }

    /// The pacing of this category
    pub fn pacing(&self, category: RandomEventCategory) -> &CategoryPacing {
        match category {
            RandomEventCategory::Hostile => &self.hostile,
            RandomEventCategory::Positive => &self.positive,
            RandomEventCategory::Neutral => &self.neutral,
        }
    }

    /// Rolls the multiplier for an event's difficulty budget
    pub fn roll_budget_multiplier(&self) -> f32 {
        let (min, max) = self.budget_roll;
        min + rand::random::<f32>() * (max - min)
    }
}

/// Chooses one of these options based on their weights. Options with a weight of 0 or less are
/// never chosen.
///
/// Returns [`None`] if there are no options that can be chosen.
pub fn weighted_choice<T>(options: &[T], weight: impl Fn(&T) -> f32, mode: WeightMode) -> Option<&T> {
    let weight = |x: &T| match mode {
        WeightMode::Weighted => weight(x).max(0.0),
        WeightMode::Uniform => {
            if weight(x) > 0.0 {
                1.0
            } else {
                0.0
            }
        }
    };

    let total = options.iter().map(weight).sum::<f32>();
    if total <= 0.0 {
        return None;
    }

    let mut roll = rand::random::<f32>() * total;
    for option in options {
        let w = weight(option);
        if w <= 0.0 {
            continue;
        }
        if roll < w {
            return Some(option);
        }
        roll -= w;
    }

    // Floating point rounding - fall back to the last valid option
    options.iter().rev().find(|x| weight(x) > 0.0)
}

fn load_storyteller(mut commands: Commands, settings: Res<ServerSettings>) {
    let storyteller = Storyteller::from_kind(settings.storyteller);
    info!("Using the {} storyteller for random events.", storyteller.name);
    commands.insert_resource(storyteller);
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Startup, load_storyteller).register_type::<Storyteller>();
}

#[cfg(test)]
mod tests {
    use cosmos_core::settings::{StorytellerKind, WorldSettings};

    use super::*;

    #[test]
    fn old_world_settings_default_to_balanced() {
        let old = "gamemode = \"Survival\"\nasteroids = true\npeaceful = false\nplanets = true\nmerchant_ships = true\n";
        let settings = toml::from_str::<WorldSettings>(old).expect("Old settings files must still load");
        assert_eq!(settings.storyteller, StorytellerKind::Balanced);
    }

    #[test]
    fn storyteller_setting_round_trips() {
        let settings = WorldSettings {
            storyteller: StorytellerKind::Chaotic,
            ..Default::default()
        };
        let text = toml::to_string_pretty(&settings).unwrap();
        assert!(text.contains("storyteller = \"chaotic\""));
        assert_eq!(
            toml::from_str::<WorldSettings>(&text).unwrap().storyteller,
            StorytellerKind::Chaotic
        );
        assert_eq!("Calm".parse::<StorytellerKind>(), Ok(StorytellerKind::Calm));
    }

    #[test]
    fn weighted_choice_skips_zero_weights() {
        let options = [0.0_f32, 2.0, 0.0];
        for mode in [WeightMode::Weighted, WeightMode::Uniform] {
            for _ in 0..100 {
                assert_eq!(*weighted_choice(&options, |x| *x, mode).unwrap(), 2.0);
            }
        }
        assert!(weighted_choice(&[0.0_f32], |x| *x, WeightMode::Weighted).is_none());
    }
}
