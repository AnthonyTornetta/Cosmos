//! Server-side logic for shop NPCs

use bevy::prelude::*;
use cosmos_core::{
    block::Block,
    entities::npc::{person::PersonNPC, shop::ShopNPC},
    faction::FactionId,
    physics::location::SetPosition,
    registry::{Registry, identifiable::Identifiable},
    structure::{Structure, coordinates::BlockCoordinate, loading::StructureLoadingSet},
};

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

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
        let Some(c) = s.all_blocks_iter(false).filter(|x| s.block_id_at(*x) == b.id()).next() else {
            continue;
        };

        let relative_pos = s.block_relative_position(c + BlockCoordinate::new(0, 2, 0));

        commands.entity(e).remove::<NeedsShopNPCSpawned>().with_children(|p| {
            p.spawn((
                ShopNPC::default(),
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

pub(super) fn register(app: &mut App) {
    make_persistent::<ShopNPC>(app);

    app.add_systems(FixedUpdate, spawn_needed_shop_npcs.after(StructureLoadingSet::StructureLoaded));
}
