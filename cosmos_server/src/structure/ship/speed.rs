//! Controls a ship's max speed

use bevy::{platform::collections::HashMap, prelude::*};
use bevy_rapier3d::prelude::Velocity;
use cosmos_core::{
    ecs::sets::FixedUpdateSet,
    entities::player::Player,
    physics::location::Location,
    prelude::{Planet, Ship, Structure, StructureLoadingSet},
    structure::ship::{pilot::Pilot, speed::ShipSpeedLimit},
};

const DEFAULT_MAX_SHIP_SPEED: f32 = 350.0;

#[derive(Debug, Reflect)]
/// Modifies a ship's maxium speed
///
/// Works on conjunction with other modifiers in a [`MaxShipSpeed`] component
pub struct ShipSpeedModifier {
    max_speed: f32,
    impact: f32,
}

impl ShipSpeedModifier {
    /// Creates a new speed modifier
    ///
    /// - `max_speed` - The highest speed this ship can go
    /// - `impact` - How impactful this speed is (typically bounded between (0.0, 1.0], but you can
    ///   go infinitely high to have this value have the most effect).
    pub fn new(max_speed: f32, impact: f32) -> Self {
        Self { max_speed, impact }
    }
}

#[derive(Component, Debug, Reflect, Default)]
/// Determines a ship's maximum speed based on modifiers to the normal speed limit
pub struct MaxShipSpeed {
    modifiers: HashMap<&'static str, ShipSpeedModifier>,
}

impl MaxShipSpeed {
    /// Creates a new max ship speed with this modifier to start
    ///
    /// If you want one with no modifier, use [`MaxShipSpeed::default`] instead
    pub fn new(name: &'static str, modifier: ShipSpeedModifier) -> Self {
        let mut this = Self {
            modifiers: HashMap::default(),
        };

        this.add_modifier(name, modifier);

        this
    }

    /// Returns the maximum speed this ship can go based on the modifiers present
    pub fn max_speed(&self) -> f32 {
        let total_percent = self.modifiers.iter().map(|(_, x)| x.impact).sum::<f32>();

        let mut max_speed = 0.0;

        if total_percent < 1.0 {
            max_speed += DEFAULT_MAX_SHIP_SPEED * (1.0 - total_percent);
        }

        if total_percent != 0.0 {
            max_speed += self
                .modifiers
                .iter()
                .map(|(_, x)| x.max_speed * x.impact / total_percent)
                .sum::<f32>();
        }

        max_speed
    }

    /// Adds a modifier to this ship's speed.
    ///
    /// If a modifier with this name is already here, it is replaced.
    ///
    /// Does not overwrite any existing modifiers, and its impact is determined by the
    /// [`ShipSpeedModifier::impact`]
    pub fn add_modifier(&mut self, name: &'static str, modifier: ShipSpeedModifier) {
        self.modifiers.insert(name, modifier);
    }

    /// Removes a modifier based on its id.
    ///
    /// Does nothing if it isn't there
    pub fn remove_modifier(&mut self, name: &'static str) {
        self.modifiers.remove(&name);
    }
}

const REASON: &str = "cosmos:planet";

const MAX_PLANET_SPEED: f32 = 50.0;

fn add_planet_modifier(
    mut q_ship: Query<(&Location, &mut MaxShipSpeed), With<Ship>>,
    q_planet: Query<(&Location, &Structure, &GlobalTransform), With<Planet>>,
) {
    for (ship_loc, mut max_speed) in q_ship.iter_mut() {
        let Some((planet_loc, planet_structure, g_trans)) = q_planet
            .iter()
            .filter(|(l, _, _)| l.is_within_reasonable_range(ship_loc))
            .min_by_key(|(l, _, _)| l.distance_sqrd(ship_loc) as i32)
        else {
            max_speed.remove_modifier(REASON);
            continue;
        };

        let delta = (g_trans.rotation().inverse() * (*ship_loc - *planet_loc).absolute_coords_f32()).abs();
        let square_dist = delta.x.max(delta.y).max(delta.z);

        // All sides are the same side
        let square_radius = planet_structure.block_dimensions().x as f32 / 2.0;

        let impact = (square_radius.powf(2.0) / square_dist.powf(2.0)).clamp(0.0, 1.0);
        if impact < 0.1 {
            max_speed.remove_modifier(REASON);
        } else {
            max_speed.add_modifier(REASON, ShipSpeedModifier::new(MAX_PLANET_SPEED, impact));
        }
    }
}

fn add_max_speed(mut commands: Commands, q_ship: Query<Entity, (With<Ship>, Without<MaxShipSpeed>)>) {
    for ent in q_ship.iter() {
        commands.entity(ent).insert(MaxShipSpeed::default());
    }
}

/// Keeps the clients' copy of the speed limit up to date.
fn sync_speed_limit(
    mut commands: Commands,
    mut q_ship: Query<(Entity, &MaxShipSpeed, Option<&mut ShipSpeedLimit>), Changed<MaxShipSpeed>>,
) {
    for (ent, max_speed, speed_limit) in q_ship.iter_mut() {
        let limit = ShipSpeedLimit(max_speed.max_speed());

        match speed_limit {
            Some(mut speed_limit) => {
                speed_limit.set_if_neq(limit);
            }
            None => {
                commands.entity(ent).insert(limit);
            }
        }
    }
}

fn limit_speed(mut q_ship: Query<(&mut Velocity, &MaxShipSpeed), (With<Ship>, Or<(Changed<Velocity>, Changed<MaxShipSpeed>)>)>) {
    for (mut vel, max_speed) in q_ship.iter_mut() {
        let max_speed = max_speed.max_speed();

        vel.linear = vel.linear.clamp_length(0.0, max_speed);
    }
}

fn slowdown_ship_when_no_players_onboard(
    time: Res<Time>,
    q_player: Query<(), With<Player>>,
    mut q_ship: Query<(&mut Velocity, &Children), (Without<Pilot>, With<Ship>)>,
) {
    for (mut vel, children) in q_ship.iter_mut() {
        if vel.linear == Vec3::ZERO && vel.angular == Vec3::ZERO {
            continue;
        }

        if children.iter().any(|e| q_player.contains(e)) {
            continue;
        }

        // Don't wake up rigidbodies if we don't have to
        if vel.linear != Vec3::ZERO {
            if vel.linear.length_squared() > 0.01 {
                vel.linear = vel.linear.lerp(Vec3::ZERO, 0.1 * time.delta_secs());
            } else {
                vel.linear = Vec3::ZERO;
            }
        }
        if vel.angular != Vec3::ZERO {
            if vel.linear.length_squared() > 0.001 {
                vel.angular = vel.angular.lerp(Vec3::ZERO, 0.01 * time.delta_secs());
            } else {
                vel.angular = Vec3::ZERO;
            }
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (
            add_max_speed.in_set(StructureLoadingSet::StructureLoaded),
            limit_speed.in_set(FixedUpdateSet::PrePhysics),
        ),
    )
    .add_systems(
        FixedUpdate,
        (add_planet_modifier, sync_speed_limit)
            .chain()
            .in_set(FixedUpdateSet::PostLocationSyncingPostPhysics),
    )
    .add_systems(FixedUpdate, slowdown_ship_when_no_players_onboard.in_set(FixedUpdateSet::Main));
}
