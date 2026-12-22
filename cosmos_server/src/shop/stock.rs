//! Gives shops their stock

use bevy::prelude::*;
use cosmos_core::{
    ecs::sets::FixedUpdateSet,
    entities::npc::{person::PersonNPC, shop::ShopNPC},
    shop::Shop,
    state::GameState,
};

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

use super::prices::DefaultShopEntries;

impl DefaultPersistentComponent for Shop {}

/// Every shop NPC runs a shop
fn give_shop_npcs_shops(mut commands: Commands, q_shop_npc: Query<(Entity, &PersonNPC), (With<ShopNPC>, Without<Shop>)>) {
    for (ent, person) in q_shop_npc.iter() {
        commands.entity(ent).insert(Shop::new(format!("{}'s Shop", person.name)));
    }
}

/// Newly created shops start out empty, so give them the default stock.
///
/// Shops loaded from disk already have their contents, so they are left alone.
fn stock_new_shops(mut q_shop: Query<&mut Shop, Added<Shop>>, default_shop_entries: Res<DefaultShopEntries>) {
    for mut shop in q_shop.iter_mut() {
        if shop.contents.is_empty() {
            shop.contents = default_shop_entries.0.clone();
        }
    }
}

pub(super) fn register(app: &mut App) {
    make_persistent::<Shop>(app);

    app.add_systems(
        FixedUpdate,
        (give_shop_npcs_shops, stock_new_shops.run_if(resource_exists::<DefaultShopEntries>))
            .chain()
            .in_set(FixedUpdateSet::Main)
            .run_if(in_state(GameState::Playing)),
    );
}
