//! Moves person NPCs along paths found with [`cosmos_core::pathfinding`].
//!
//! For now, this only works for NPCs under a [`GravityWell`], where "up" is the +Y of the structure
//! they're on.

use bevy::prelude::*;
use bevy_rapier3d::{
    plugin::{RapierContextEntityLink, ReadRapierContext},
    prelude::{QueryFilter, Velocity},
};
use cosmos_core::{
    block::specific_blocks::gravity_well::GravityWell,
    ecs::sets::FixedUpdateSet,
    entities::npc::person::{PERSON_JUMP_SPEED, PersonNPC},
    pathfinding::{MAX_STEP_HEIGHT, Movement, PathNode},
    state::GameState,
};

/// How fast person NPCs walk (the same as a player that isn't sprinting)
const WALK_SPEED: f32 = 3.0;
/// How close (horizontally) an NPC needs to get to a path node before moving on to the next one
const REACHED_DISTANCE: f32 = 0.2;
/// If an NPC hasn't gotten closer to the next node in this many seconds, it gives up on the path.
const GIVE_UP_AFTER_SECS: f32 = 3.0;

#[derive(Component, Debug)]
/// Makes a [`PersonNPC`] under a [`GravityWell`] walk along this path.
///
/// This is removed once the end of the path is reached, or if the NPC gets stuck along the way.
pub struct FollowingPath {
    /// Positions are where the NPC's feet should go, relative to the structure it's on
    nodes: Vec<PathNode>,
    next: usize,
    closest_distance: f32,
    time_without_progress: f32,
}

impl FollowingPath {
    /// Follows this path. The positions should be relative to the structure the NPC is on, such as
    /// paths from [`cosmos_core::pathfinding::structure::StructurePathingWorld::find_path`].
    pub fn new(nodes: Vec<PathNode>) -> Self {
        Self {
            nodes,
            next: 0,
            closest_distance: f32::INFINITY,
            time_without_progress: 0.0,
        }
    }

    fn advance(&mut self) {
        self.next += 1;
        self.closest_distance = f32::INFINITY;
        self.time_without_progress = 0.0;
    }
}

fn reached(feet: Vec3, node: &PathNode) -> bool {
    let to_node = node.position - feet;
    Vec2::new(to_node.x, to_node.z).length() < REACHED_DISTANCE && to_node.y.abs() < 0.5
}

fn follow_paths(
    mut commands: Commands,
    time: Res<Time>,
    rapier_context_access: ReadRapierContext,
    mut q_npc: Query<
        (
            Entity,
            &mut FollowingPath,
            &mut Transform,
            &mut Velocity,
            &GlobalTransform,
            &ChildOf,
            Option<&RapierContextEntityLink>,
        ),
        (With<PersonNPC>, With<GravityWell>),
    >,
    q_parent: Query<&GlobalTransform, Without<PersonNPC>>,
) {
    for (entity, mut path, mut transform, mut velocity, g_trans, child_of, rapier_link) in q_npc.iter_mut() {
        let Ok(parent_trans) = q_parent.get(child_of.parent()) else {
            continue;
        };

        // Everything is worked out relative to the structure, since that's where "up" is.
        let structure_rotation = parent_trans.rotation();
        let feet = transform.translation - Vec3::Y * PersonNPC::FEET_OFFSET;
        let mut local_velocity = structure_rotation.inverse() * velocity.linear;

        while path.nodes.get(path.next).is_some_and(|node| reached(feet, node)) {
            path.advance();
        }

        let stop = |local_velocity: &mut Vec3, velocity: &mut Velocity, commands: &mut Commands| {
            local_velocity.x = 0.0;
            local_velocity.z = 0.0;
            velocity.linear = structure_rotation * *local_velocity;
            commands.entity(entity).remove::<FollowingPath>();
        };

        let Some(&target) = path.nodes.get(path.next) else {
            stop(&mut local_velocity, &mut velocity, &mut commands);
            continue;
        };

        let to_target = target.position - feet;

        let distance = to_target.length();
        if distance < path.closest_distance - 0.05 {
            path.closest_distance = distance;
            path.time_without_progress = 0.0;
        } else {
            path.time_without_progress += time.delta_secs();
            if path.time_without_progress > GIVE_UP_AFTER_SECS {
                stop(&mut local_velocity, &mut velocity, &mut commands);
                continue;
            }
        }

        let horizontal = Vec2::new(to_target.x, to_target.z);
        let direction = horizontal.normalize_or_zero();
        // Slow down when close, so it doesn't overshoot
        let speed = WALK_SPEED.min(horizontal.length() * 4.0 + 0.5);
        local_velocity.x = direction.x * speed;
        local_velocity.z = direction.y * speed;

        if target.movement == Movement::Jump && to_target.y > MAX_STEP_HEIGHT {
            let grounded = match rapier_link {
                Some(rapier_link) => rapier_context_access
                    .get(*rapier_link)
                    .cast_ray(
                        g_trans.translation(),
                        structure_rotation * Vec3::NEG_Y,
                        PersonNPC::FEET_OFFSET + 0.1,
                        true,
                        QueryFilter::new().exclude_rigid_body(entity).exclude_sensors(),
                    )
                    .is_some(),
                // Not in a physics world to check, so the best guess is it's not moving up or down
                None => local_velocity.y.abs() < 0.01,
            };

            if grounded {
                local_velocity.y = PERSON_JUMP_SPEED;
            }
        }

        velocity.linear = structure_rotation * local_velocity;

        if direction != Vec2::ZERO {
            // Face where it's walking
            let rotation = Transform::IDENTITY
                .looking_to(Vec3::new(direction.x, 0.0, direction.y), Vec3::Y)
                .rotation;
            if !transform.rotation.abs_diff_eq(rotation, 0.001) {
                transform.rotation = transform.rotation.slerp_long(rotation, 0.1);
            }
        }
    }
}

/// People have no friction (so they don't stick to walls), so they need to be slowed down when
/// they're not walking anywhere.
fn stop_idle_people(
    mut q_npc: Query<(&mut Velocity, &ChildOf), (With<PersonNPC>, With<GravityWell>, Without<FollowingPath>)>,
    q_parent: Query<&GlobalTransform, Without<PersonNPC>>,
) {
    for (mut velocity, child_of) in q_npc.iter_mut() {
        let Ok(parent_trans) = q_parent.get(child_of.parent()) else {
            continue;
        };

        let structure_rotation = parent_trans.rotation();
        let mut local_velocity = structure_rotation.inverse() * velocity.linear;
        if local_velocity.x == 0.0 && local_velocity.z == 0.0 {
            continue;
        }

        local_velocity.x *= 0.5;
        local_velocity.z *= 0.5;
        if Vec2::new(local_velocity.x, local_velocity.z).length() < 0.01 {
            local_velocity.x = 0.0;
            local_velocity.z = 0.0;
        }

        velocity.linear = structure_rotation * local_velocity;
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Moving NPCs along their paths
pub enum NpcPathingSet {
    /// Systems that give NPCs a [`FollowingPath`] should run before this
    FollowPaths,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(FixedUpdate, NpcPathingSet::FollowPaths.in_set(FixedUpdateSet::Main))
        .add_systems(
            FixedUpdate,
            (follow_paths, stop_idle_people)
                .chain()
                .in_set(NpcPathingSet::FollowPaths)
                .run_if(in_state(GameState::Playing)),
        );
}
