//! Ways of spending an event's difficulty budget on a fleet of ships

use bevy::prelude::*;
use cosmos_core::{physics::location::Location, utils::random::random_range};

/// How far apart ships in a fleet are placed
const SHIP_SPACING: f32 = 500.0;
/// How many ships are placed side-by-side before starting a new row
const FORMATION_WIDTH: u32 = 4;

#[derive(Debug, Clone, Copy)]
/// A ship in a planned fleet
pub struct PlannedShip {
    /// Where the ship should be spawned
    pub location: Location,
    /// The difficulty of the ship (used to pick its blueprint)
    pub difficulty: u32,
}

fn formation_location(origin: Location, index: u32) -> Location {
    origin
        + Vec3::new(
            (index % FORMATION_WIDTH) as f32 * SHIP_SPACING,
            (index / FORMATION_WIDTH) as f32 * SHIP_SPACING,
            0.0,
        )
}

/// A mixed fleet: the first ship may be strong, and every additional ship costs more than the
/// last, which keeps the fleet small.
///
/// Ship `i` (counting from 1) rolls a difficulty from `0` to `min(remaining / i², max_ship_difficulty)`
/// and uses up `(difficulty + 1) * i²` of the budget.
pub fn escalating_fleet(origin: Location, budget: u32, max_ship_difficulty: u32) -> Vec<PlannedShip> {
    let mut remaining = budget;
    let mut fleet = vec![];

    let mut i: u32 = 0;
    while remaining > 0 {
        let location = formation_location(origin, i);
        i += 1;

        let difficulty = random_range(0.0, (remaining / i.pow(2)).min(max_ship_difficulty) as f32).round() as u32;
        remaining -= remaining.min((difficulty + 1) * i.pow(2));

        fleet.push(PlannedShip { location, difficulty });
    }

    fleet
}

/// Many weak ships. Each ship is difficulty 0 or 1 (capped by `max_ship_difficulty`) and costs
/// `difficulty + 1`.
pub fn swarm_fleet(origin: Location, budget: u32, max_ship_difficulty: u32, max_ships: u32) -> Vec<PlannedShip> {
    let mut remaining = budget;
    let mut fleet = vec![];

    let mut i: u32 = 0;
    while remaining > 0 && i < max_ships {
        let difficulty = random_range(0.0, max_ship_difficulty.min(1).min(remaining - 1) as f32).round() as u32;
        remaining -= difficulty + 1;

        fleet.push(PlannedShip {
            location: formation_location(origin, i),
            difficulty,
        });
        i += 1;
    }

    fleet
}

/// A few of the strongest ships the budget allows.
///
/// Ship `i` (counting from 1) takes the highest difficulty it can afford and costs
/// `(difficulty + 1) * i`.
pub fn heavy_fleet(origin: Location, budget: u32, max_ship_difficulty: u32, max_ships: u32) -> Vec<PlannedShip> {
    let mut remaining = budget;
    let mut fleet = vec![];

    let mut i: u32 = 1;
    while remaining >= i && i <= max_ships {
        let difficulty = (remaining / i - 1).min(max_ship_difficulty);
        remaining -= (difficulty + 1) * i;

        fleet.push(PlannedShip {
            location: formation_location(origin, i - 1),
            difficulty,
        });
        i += 1;
    }

    fleet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_budget_spawns_nothing() {
        assert!(escalating_fleet(Location::ZERO, 0, 4).is_empty());
        assert!(swarm_fleet(Location::ZERO, 0, 4, 10).is_empty());
        assert!(heavy_fleet(Location::ZERO, 0, 4, 3).is_empty());
    }

    #[test]
    fn fleets_respect_limits() {
        for budget in 1..60 {
            for max in 0..=4 {
                for ship in escalating_fleet(Location::ZERO, budget, max) {
                    assert!(ship.difficulty <= max);
                }

                let swarm = swarm_fleet(Location::ZERO, budget, max, 10);
                assert!(swarm.len() <= 10);
                assert!(swarm.iter().all(|s| s.difficulty <= max.min(1)));
                assert!(swarm.iter().map(|s| s.difficulty + 1).sum::<u32>() <= budget);

                let heavy = heavy_fleet(Location::ZERO, budget, max, 3);
                assert!(!heavy.is_empty() && heavy.len() <= 3);
                assert!(heavy.iter().all(|s| s.difficulty <= max));
                assert!(
                    heavy
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (s.difficulty + 1) * (i as u32 + 1))
                        .sum::<u32>()
                        <= budget
                );
            }
        }
    }

    #[test]
    fn heavy_fleet_takes_biggest_ship_first() {
        let heavy = heavy_fleet(Location::ZERO, 10, 4, 3);
        assert_eq!(heavy[0].difficulty, 4);
    }
}
