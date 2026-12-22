//! A humanoid NPC

use bevy::prelude::*;
use bevy_rapier3d::prelude::{ActiveEvents, CoefficientCombineRule, Collider, Friction, LockedAxes, ReadMassProperties, RigidBody};
use serde::{Deserialize, Serialize};

use crate::{
    ecs::sets::FixedUpdateSet,
    entities::npc::NPC,
    netty::sync::{IdentifiableComponent, SyncableComponent, sync_component},
    persistence::LoadingDistance,
};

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
            Collider::capsule_y(0.65, 0.25),
            LockedAxes::ROTATION_LOCKED,
            RigidBody::Dynamic,
            Friction {
                coefficient: 0.0,
                combine_rule: CoefficientCombineRule::Min,
            },
            ReadMassProperties::default(),
            ActiveEvents::COLLISION_EVENTS,
            LoadingDistance::new(1, 2),
        ));
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<PersonNPC>(app);

    app.add_systems(FixedUpdate, on_add_person.in_set(FixedUpdateSet::Main))
        .register_type::<PersonNPC>();
}
