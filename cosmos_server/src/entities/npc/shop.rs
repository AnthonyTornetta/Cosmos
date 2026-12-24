//! Server-side logic for shop NPCs

use std::time::Duration;

use bevy::prelude::*;
use cosmos_core::{
    block::{Block, specific_blocks::gravity_well::GravityWell},
    ecs::sets::FixedUpdateSet,
    entities::npc::{person::PersonNPC, shop::ShopNPC},
    faction::FactionId,
    physics::location::SetPosition,
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::{Structure, coordinates::BlockCoordinate, loading::StructureLoadingSet},
};

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

use super::wander::Wander;

/// How far (in blocks walked) shop NPCs will wander
const SHOP_NPC_WANDER_DISTANCE: f32 = 12.0;
/// How often shop NPCs pick a new spot to wander to
const SHOP_NPC_WANDER_INTERVAL: Duration = Duration::from_secs(10);

impl DefaultPersistentComponent for ShopNPC {}

#[derive(Component, Debug, Reflect, Default)]
/// Signals this structure needs a shop NPC spawned. Only works on structures with a faction and a
/// shop block somewhere on it. Otherwise, this will do nothing.
pub struct NeedsShopNPCSpawned;

fn spawn_needed_shop_npcs(
    q_s: Query<(Entity, &Structure, &FactionId), With<NeedsShopNPCSpawned>>,
    mut commands: Commands,
    blocks: Res<Registry<Block>>,
) {
    for (e, s, fac_id) in q_s.iter() {
        let Some(b) = blocks.from_id("cosmos:shop") else {
            error!("Missing shop block!!");
            return;
        };
        let Some(c) = s.all_blocks_iter(false).find(|x| s.block_id_at(*x) == b.id()) else {
            continue;
        };

        let relative_pos = s.block_relative_position(c + BlockCoordinate::new(0, 2, 0));

        commands.entity(e).remove::<NeedsShopNPCSpawned>().with_children(|p| {
            p.spawn((
                ShopNPC::new(c),
                PersonNPC {
                    name: "Evil Wizard Zargothrax".into(),
                },
                Transform::from_translation(relative_pos),
                SetPosition::RelativeTo {
                    entity: e,
                    offset: relative_pos,
                },
                *fac_id,
            ));
        });
    }
}

/// Shop NPCs act as if they're under their station's gravity, and wander around it.
///
/// This is checked every frame, since gravity wells can be removed (for example, when any gravity
/// well block is broken).
fn give_shop_npcs_gravity(
    mut commands: Commands,
    q_shop_npcs: Query<(Entity, &ShopNPC, &ChildOf, Has<GravityWell>, Has<Wander>), Or<(Without<GravityWell>, Without<Wander>)>>,
    q_structure: Query<(), With<Structure>>,
) {
    for (entity, shop_npc, child_of, has_gravity, wanders) in q_shop_npcs.iter() {
        if !q_structure.contains(child_of.parent()) {
            continue;
        }

        let mut ecmds = commands.entity(entity);

        if !has_gravity {
            ecmds.insert(GravityWell {
                // The same as a gravity well block
                g_constant: Vec3::new(0.0, -9.8, 0.0),
                structure_entity: child_of.parent(),
                // There isn't a gravity well block, so this is the closest equivalent
                block: shop_npc.shop_block,
            });
        }

        if !wanders {
            ecmds.insert(Wander::new(SHOP_NPC_WANDER_DISTANCE, SHOP_NPC_WANDER_INTERVAL));
        }
    }
}

pub(super) fn register(app: &mut App) {
    make_persistent::<ShopNPC>(app);

    app.add_systems(FixedUpdate, spawn_needed_shop_npcs.after(StructureLoadingSet::StructureLoaded))
        .add_systems(
            FixedUpdate,
            give_shop_npcs_gravity
                .in_set(FixedUpdateSet::Main)
                .run_if(in_state(GameState::Playing)),
        );
}
