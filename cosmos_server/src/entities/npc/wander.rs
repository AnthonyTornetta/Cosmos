//! NPCs that wander around the structure they're on

use std::time::Duration;

use bevy::prelude::*;
use cosmos_core::{
    block::{Block, specific_blocks::gravity_well::GravityWell},
    ecs::sets::FixedUpdateSet,
    entities::npc::person::PersonNPC,
    pathfinding::{DEFAULT_MAX_SEARCHED_NODES, structure::StructurePathingWorld},
    physics::block_colliders::BlockCollider,
    registry::Registry,
    state::GameState,
    structure::Structure,
};

use super::{
    interact::InConversation,
    pathing::{FollowingPath, NpcPathingSet},
};

/// The most spots that will be considered when picking where to wander to
const MAX_WANDER_SPOTS: usize = 2_000;

#[derive(Component, Debug, Reflect)]
/// Makes a [`PersonNPC`] under a [`GravityWell`] walk to a random nearby spot every so often.
///
/// NPCs don't wander while they're [`InConversation`] with a player.
pub struct Wander {
    /// The furthest (in blocks walked) a spot can be to be wandered to
    pub max_distance: f32,
    timer: Timer,
}

impl Wander {
    /// Wander to a new spot up to `max_distance` blocks away (walking distance) this often
    pub fn new(max_distance: f32, every: Duration) -> Self {
        Self {
            max_distance,
            timer: Timer::new(every, TimerMode::Repeating),
        }
    }
}

fn wander(
    mut commands: Commands,
    time: Res<Time>,
    mut q_wanderers: Query<(Entity, &mut Wander, &Transform, &ChildOf), (With<PersonNPC>, With<GravityWell>, Without<InConversation>)>,
    q_structure: Query<&Structure>,
    blocks: Res<Registry<Block>>,
    colliders: Res<Registry<BlockCollider>>,
) {
    for (entity, mut wander, transform, child_of) in q_wanderers.iter_mut() {
        if !wander.timer.tick(time.delta()).just_finished() {
            continue;
        }

        let Ok(structure) = q_structure.get(child_of.parent()) else {
            continue;
        };

        let world = StructurePathingWorld::new(structure, &blocks, &colliders);
        let agent = PersonNPC::pathing_agent();
        let feet = transform.translation - Vec3::Y * PersonNPC::FEET_OFFSET;

        let spots = match world.reachable_positions(&agent, feet, wander.max_distance, MAX_WANDER_SPOTS) {
            Ok(spots) => spots,
            Err(e) => {
                warn!("NPC {entity:?} can't wander from {feet} (relative to its structure) - {e:?}");
                continue;
            }
        };

        // The first spot is where it's already standing
        let Some(&goal) = spots
            .get(1..)
            .and_then(|options| options.get(rand::random_range(0..options.len().max(1))))
        else {
            error!("No goal spot.");
            continue;
        };

        match world.find_path(&agent, feet, goal, DEFAULT_MAX_SEARCHED_NODES) {
            Ok(path) => {
                commands.entity(entity).insert(FollowingPath::new(path));
            }
            Err(e) => warn!("NPC {entity:?} couldn't path from {feet} to {goal} (relative to its structure) - {e:?}"),
        }
    }
}

/// Stop wandering when a player starts talking to this NPC
fn stop_wandering_in_conversations(
    mut commands: Commands,
    q_talking: Query<Entity, (With<Wander>, With<FollowingPath>, Added<InConversation>)>,
) {
    for entity in q_talking.iter() {
        commands.entity(entity).remove::<FollowingPath>();
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (stop_wandering_in_conversations, wander)
            .in_set(FixedUpdateSet::Main)
            .before(NpcPathingSet::FollowPaths)
            .run_if(in_state(GameState::Playing)),
    );
}
