//! A humanoid NPC

use bevy::prelude::*;
use bevy_rapier3d::prelude::{
    ActiveEvents, CoefficientCombineRule, Collider, ExternalImpulse, Friction, LockedAxes, ReadMassProperties, RigidBody, Velocity,
};
use serde::{Deserialize, Serialize};

use crate::{
    ecs::sets::FixedUpdateSet,
    entities::npc::NPC,
    netty::sync::{IdentifiableComponent, SyncableComponent, sync_component},
    pathfinding::PathingAgent,
    persistence::LoadingDistance,
};

/// The radius of a person's capsule collider
pub const PERSON_RADIUS: f32 = 0.25;
/// Half the height of the cylinder part of a person's capsule collider
pub const PERSON_HALF_HEIGHT: f32 = 0.65;
/// How fast a person moves upwards when they jump (the same as a player)
pub const PERSON_JUMP_SPEED: f32 = 5.0;
/// The furthest a person NPC is willing to fall while following a path
pub const PERSON_MAX_FALL_HEIGHT: f32 = 3.0;

#[derive(Component, Debug, Reflect, Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[require(NPC)]
/// A person-shaped NPC.
///
/// Adding this to an entity with a [`crate::physics::location::Location`] will automatically give
/// it a person's physics body (and model on the client).
pub struct PersonNPC {
    /// The display name of this person
    pub name: String,
}

impl PersonNPC {
    /// Creates a new person NPC with this name
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }

    /// How a person walks around, for pathfinding under a gravity well.
    ///
    /// A person's feet are [`PersonNPC::FEET_OFFSET`] below their position.
    pub fn pathing_agent() -> PathingAgent {
        PathingAgent {
            half_width: PERSON_RADIUS,
            height: 2.0 * (PERSON_HALF_HEIGHT + PERSON_RADIUS),
            jump_height: PathingAgent::jump_height_for(PERSON_JUMP_SPEED, 9.8),
            max_fall_height: PERSON_MAX_FALL_HEIGHT,
        }
    }

    /// How far below a person's position (the center of their collider) their feet are
    pub const FEET_OFFSET: f32 = PERSON_HALF_HEIGHT + PERSON_RADIUS;
}

impl IdentifiableComponent for PersonNPC {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:person_npc"
    }
}

impl SyncableComponent for PersonNPC {
    fn get_sync_type() -> crate::netty::sync::SyncType {
        crate::netty::sync::SyncType::ServerAuthoritative
    }
}

/// Gives every person the same physics body a player has
fn on_add_person(mut commands: Commands, q_person: Query<(Entity, &PersonNPC), Added<PersonNPC>>) {
    for (ent, person) in q_person.iter() {
        commands.entity(ent).insert((
            Name::new(format!("Person NPC ({})", person.name)),
            Collider::capsule_y(PERSON_HALF_HEIGHT, PERSON_RADIUS),
            LockedAxes::ROTATION_LOCKED,
            RigidBody::Dynamic,
            Friction {
                coefficient: 0.0,
                combine_rule: CoefficientCombineRule::Min,
            },
            ReadMassProperties::default(),
            Velocity::default(),
            ExternalImpulse::default(),
            ActiveEvents::COLLISION_EVENTS,
            LoadingDistance::new(1, 2),
        ));
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<PersonNPC>(app);

    app.add_systems(FixedUpdate, on_add_person.in_set(FixedUpdateSet::Main));
}
