//! Spawns pirate ships
//!
//! Random pirate ambushes are handled by
//! [`crate::universe::random_events::hostile::pirate_ambush`].

use bevy::prelude::*;
use cosmos_core::{physics::location::Location, state::GameState, utils::quat_math::QuatMath};

use crate::persistence::loading::{LoadingBlueprintSystemSet, NeedsBlueprintLoaded};

#[derive(Component)]
/// A pirate needs spawned for this entity, please add the components it needs to function
pub struct PirateNeedsSpawned {
    /// The location this pirate should be spawned
    pub location: Location,
    /// The difficulty of this pirate (used to load the appropriate blueprint)
    pub difficulty: u32,
    /// Where the pirate should face and head towards
    pub heading_towards: Location,
}

#[derive(Component)]
/// A pirate-controlled ship
pub struct Pirate;

/// The maximum difficulty of ship we can spawn. This is NOT the total difficulty.
///
/// Difficulty range is [0, MAX_DIFFICULTY]
pub const MAX_PIRATE_DIFFICULTY: u64 = 4;

fn on_needs_pirate_spawned(mut commands: Commands, q_needs_pirate_spawned: Query<(Entity, &PirateNeedsSpawned)>) {
    for (ent, pns) in q_needs_pirate_spawned.iter() {
        let difficulty = pns.difficulty;

        let rotation = (pns.heading_towards - pns.location).absolute_coords_f32().normalize_or_zero();

        commands.entity(ent).remove::<PirateNeedsSpawned>().insert((
            Pirate,
            NeedsBlueprintLoaded {
                path: format!("default_blueprints/pirate/default_{difficulty}.bp"),
                rotation: Quat::looking_to(rotation, Vec3::Y),
                spawn_at: pns.location,
            },
        ));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Pirate spawning should be done around this set
pub enum PirateSpawningSet {
    /// Entities with the [`PirateNeedsSpawned`] component will be spawn as a pirate
    PirateSpawningLogic,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        FixedUpdate,
        PirateSpawningSet::PirateSpawningLogic
            .before(LoadingBlueprintSystemSet::BeginLoadingBlueprints)
            .run_if(in_state(GameState::Playing)),
    )
    .add_systems(FixedUpdate, on_needs_pirate_spawned.in_set(PirateSpawningSet::PirateSpawningLogic));
}
