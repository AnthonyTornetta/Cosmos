//! NPCs that hang around a station's social areas, walking around.

use std::time::Duration;

use bevy::{platform::collections::HashMap, prelude::*};
use cosmos_core::{
    block::{Block, specific_blocks::gravity_well::GravityWell},
    ecs::sets::FixedUpdateSet,
    entities::npc::person::PersonNPC,
    faction::FactionId,
    netty::sync::IdentifiableComponent,
    pathfinding::structure::StructurePathingWorld,
    physics::{block_colliders::BlockCollider, location::SetPosition},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::{Structure, coordinates::BlockCoordinate, loading::StructureLoadingSet},
};
use rand::seq::IteratorRandom;
use serde::{Deserialize, Serialize};

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

use super::wander::Wander;

/// How far (in blocks walked) social NPCs will wander each time they move
const SOCIAL_NPC_WANDER_DISTANCE: f32 = 24.0;
/// How often social NPCs pick a new spot to wander to
const SOCIAL_NPC_WANDER_INTERVAL: Duration = Duration::from_secs(8);
/// How far (in blocks walked) from a gravity well social NPCs can be spawned
const SOCIAL_NPC_SPAWN_DISTANCE: f32 = 40.0;
/// The most spots considered around each gravity well when picking where to spawn social NPCs
const MAX_SPAWN_SPOTS: usize = 5_000;

const FIRST_NAMES: [&str; 4] = ["Angus", "Json", "Alex", "Dan"];
const LAST_NAMES: [&str; 4] = ["McFife", "Bebbins", "McFife XIII", "O'Reilly"];

#[derive(Component, Debug, Reflect, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[require(PersonNPC)]
/// A person NPC that hangs around the structure it's a child of, walking around under that
/// structure's gravity.
pub struct SocialNPC {
    /// The gravity well block this NPC was spawned near, used as the source of its gravity.
    pub gravity_well_block: BlockCoordinate,
}

impl IdentifiableComponent for SocialNPC {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:social_npc"
    }
}

impl DefaultPersistentComponent for SocialNPC {}

#[derive(Component, Debug, Reflect, Clone, Copy)]
/// Signals this structure needs [`SocialNPC`]s spawned on it.
///
/// They're spawned in the spots NPCs can walk to from the structure's gravity well blocks, so place
/// gravity wells in the floor of the areas they should hang around. If the structure has no
/// gravity wells, none will be spawned.
pub struct NeedsSocialNPCsSpawned {
    /// How many social NPCs to spawn
    pub amount: usize,
}

fn random_name() -> String {
    let mut rng = rand::rng();
    format!(
        "{} {}",
        FIRST_NAMES.iter().choose(&mut rng).expect("Not empty"),
        LAST_NAMES.iter().choose(&mut rng).expect("Not empty")
    )
}

fn spawn_needed_social_npcs(
    q_needs_npcs: Query<(Entity, &Structure, &NeedsSocialNPCsSpawned, Option<&FactionId>)>,
    mut commands: Commands,
    blocks: Res<Registry<Block>>,
    colliders: Res<Registry<BlockCollider>>,
) {
    for (entity, structure, needs_npcs, faction_id) in q_needs_npcs.iter() {
        // Pathfinding treats chunks that aren't loaded as solid, so wait until they all are
        let Structure::Full(full) = structure else {
            warn!("Social NPCs can only be spawned on full structures - not spawning any on {entity:?}.");
            commands.entity(entity).remove::<NeedsSocialNPCsSpawned>();
            continue;
        };
        if !full.is_loaded() {
            continue;
        }

        commands.entity(entity).remove::<NeedsSocialNPCsSpawned>();

        let Some(gravity_well) = blocks.from_id("cosmos:gravity_well") else {
            error!("Missing gravity well block!");
            continue;
        };

        let world = StructurePathingWorld::new(structure, &blocks, &colliders);
        let agent = PersonNPC::pathing_agent();

        // Keyed by the block the spot is in, so two gravity wells near each other don't make the
        // same spot twice as likely to be picked (and NPCs don't spawn inside each other)
        let mut spots = HashMap::<IVec3, (BlockCoordinate, Vec3)>::default();

        for well in structure
            .all_blocks_iter(false)
            .filter(|&c| structure.block_id_at(c) == gravity_well.id())
        {
            let above = BlockCoordinate::new(well.x, well.y + 1, well.z);
            if !structure.is_within_blocks(above) {
                continue;
            }
            let feet = structure.block_relative_position(above) - Vec3::Y * 0.5;

            match world.reachable_positions(&agent, feet, SOCIAL_NPC_SPAWN_DISTANCE, MAX_SPAWN_SPOTS) {
                Ok(reachable) => {
                    for spot in reachable {
                        spots.entry(spot.floor().as_ivec3()).or_insert((well, spot));
                    }
                }
                Err(e) => warn!("Nobody can stand on the gravity well at {well} on {entity:?} - {e:?}"),
            }
        }

        if spots.is_empty() {
            warn!("Nowhere to spawn social NPCs on {entity:?} - does it have any gravity wells?");
            continue;
        }

        let chosen = spots.into_values().sample(&mut rand::rng(), needs_npcs.amount);

        commands.entity(entity).with_children(|p| {
            for (well, feet) in chosen {
                let position = feet + Vec3::Y * PersonNPC::FEET_OFFSET;

                let mut ecmds = p.spawn((
                    SocialNPC { gravity_well_block: well },
                    PersonNPC::new(random_name()),
                    Transform::from_translation(position),
                    SetPosition::RelativeTo { entity, offset: position },
                ));

                if let Some(faction_id) = faction_id {
                    ecmds.insert(*faction_id);
                }
            }
        });
    }
}

/// Social NPCs act as if they're under their structure's gravity, and wander around it.
///
/// This is checked every frame, since their gravity is removed when any gravity well block they
/// could be using is broken.
fn give_social_npcs_gravity(
    mut commands: Commands,
    q_social_npcs: Query<(Entity, &SocialNPC, &ChildOf, Has<GravityWell>, Has<Wander>), Or<(Without<GravityWell>, Without<Wander>)>>,
    q_structure: Query<(), With<Structure>>,
) {
    for (entity, social_npc, child_of, has_gravity, wanders) in q_social_npcs.iter() {
        if !q_structure.contains(child_of.parent()) {
            continue;
        }

        let mut ecmds = commands.entity(entity);

        if !has_gravity {
            ecmds.insert(GravityWell {
                // The same as a gravity well block
                g_constant: Vec3::new(0.0, -9.8, 0.0),
                structure_entity: child_of.parent(),
                block: social_npc.gravity_well_block,
            });
        }

        if !wanders {
            ecmds.insert(Wander::new(SOCIAL_NPC_WANDER_DISTANCE, SOCIAL_NPC_WANDER_INTERVAL));
        }
    }
}

pub(super) fn register(app: &mut App) {
    make_persistent::<SocialNPC>(app);

    app.add_systems(
        FixedUpdate,
        spawn_needed_social_npcs
            .after(StructureLoadingSet::StructureLoaded)
            .run_if(in_state(GameState::Playing)),
    )
    .add_systems(
        FixedUpdate,
        give_social_npcs_gravity
            .in_set(FixedUpdateSet::Main)
            .run_if(in_state(GameState::Playing)),
    );
}
