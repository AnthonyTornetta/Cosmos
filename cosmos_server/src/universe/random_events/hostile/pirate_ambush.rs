//! A fleet of pirates ambushes players in dangerous sectors.

use bevy::prelude::*;
use cosmos_core::{
    physics::location::{Location, SECTOR_DIMENSIONS},
    structure::shared::MeltingDown,
};

use crate::universe::{
    random_events::{
        RandomEvent, RandomEventCategory, RandomEventContext, RandomEventSet, RandomEventTriggered, add_random_event,
        fleet::{PlannedShip, escalating_fleet, heavy_fleet, swarm_fleet},
        storyteller::{Storyteller, weighted_choice},
    },
    spawners::pirate::{MAX_PIRATE_DIFFICULTY, Pirate, PirateNeedsSpawned, PirateSpawningSet},
};

/// Players already fighting pirates within this distance won't be ambushed again.
const ALREADY_FIGHTING_DISTANCE: f32 = SECTOR_DIMENSIONS * 2.0;

#[derive(Reflect)]
/// A fleet of pirates ambushes the players.
///
/// How the ambush happens depends on its difficulty budget (see [`AmbushStrategy`]).
pub struct PirateAmbush;

impl RandomEvent for PirateAmbush {
    const CATEGORY: RandomEventCategory = RandomEventCategory::Hostile;
    const WEIGHT: f32 = 1.0;
    const TITLE: &'static str = "Pirate ambush";
    const DESCRIPTION: &'static str = "Pirates have spotted you and are closing in!";

    type Param = Query<'static, 'static, &'static Location, (With<Pirate>, Without<MeltingDown>)>;

    fn can_fire(context: &RandomEventContext, q_pirates: &mut Query<&Location, (With<Pirate>, Without<MeltingDown>)>) -> bool {
        context.budget > 0 && !q_pirates.iter().any(|loc| context.is_near(loc, ALREADY_FIGHTING_DISTANCE))
    }
}

#[derive(Debug, Clone, Copy)]
/// The different ways a pirate ambush can play out
enum AmbushStrategy {
    /// A mixed fleet, usually one strong ship with a few weaker escorts
    Raiders,
    /// Many weak ships
    Swarm,
    /// A few of the strongest ships the budget allows
    Heavy,
    /// Two fleets attacking from opposite sides
    Pincer,
}

struct StrategyOption {
    strategy: AmbushStrategy,
    /// The smallest budget this strategy can be picked with
    min_budget: u32,
    weight: f32,
}

const STRATEGIES: [StrategyOption; 4] = [
    StrategyOption {
        strategy: AmbushStrategy::Raiders,
        min_budget: 1,
        weight: 1.0,
    },
    StrategyOption {
        strategy: AmbushStrategy::Swarm,
        min_budget: 4,
        weight: 0.5,
    },
    StrategyOption {
        strategy: AmbushStrategy::Heavy,
        min_budget: 6,
        weight: 0.4,
    },
    StrategyOption {
        strategy: AmbushStrategy::Pincer,
        min_budget: 8,
        weight: 0.4,
    },
];

const MAX_SWARM_SHIPS: u32 = 10;
const MAX_HEAVY_SHIPS: u32 = 3;

fn plan_ambush(strategy: AmbushStrategy, context: &RandomEventContext) -> Vec<PlannedShip> {
    let max = MAX_PIRATE_DIFFICULTY as u32;
    let budget = context.budget;
    let origin = context.spawn_origin;

    match strategy {
        AmbushStrategy::Raiders => escalating_fleet(origin, budget, max),
        AmbushStrategy::Swarm => swarm_fleet(origin, budget, max, MAX_SWARM_SHIPS),
        AmbushStrategy::Heavy => heavy_fleet(origin, budget, max, MAX_HEAVY_SHIPS),
        AmbushStrategy::Pincer => {
            let half = budget / 2;
            let mut fleet = escalating_fleet(origin, budget - half, max);
            fleet.extend(escalating_fleet(context.opposite_origin(), half, max));
            fleet
        }
    }
}

fn spawn_pirate_ambush(
    mut commands: Commands,
    mut mr_triggered: MessageReader<RandomEventTriggered<PirateAmbush>>,
    storyteller: Res<Storyteller>,
) {
    for ev in mr_triggered.read() {
        let context = &ev.context;

        let Some(option) = weighted_choice(
            &STRATEGIES,
            |s| if context.budget >= s.min_budget { s.weight } else { 0.0 },
            storyteller.weight_mode,
        ) else {
            continue;
        };

        let fleet = plan_ambush(option.strategy, context);
        info!("Pirate ambush strategy: {:?} ({} ships).", option.strategy, fleet.len());

        for ship in fleet {
            commands.spawn((
                Name::new("Loading Pirate Ship"),
                PirateNeedsSpawned {
                    location: ship.location,
                    difficulty: ship.difficulty,
                    heading_towards: context.center(),
                },
            ));
        }
    }
}

pub(super) fn register(app: &mut App) {
    add_random_event::<PirateAmbush>(app);

    app.add_systems(
        FixedUpdate,
        spawn_pirate_ambush
            .in_set(RandomEventSet::HandleEvents)
            .before(PirateSpawningSet::PirateSpawningLogic),
    );
}
