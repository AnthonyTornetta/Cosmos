//! Gives shops their stock

use bevy::prelude::*;
use cosmos_core::{ecs::sets::FixedUpdateSet, shop::Shop, state::GameState};

use crate::persistence::make_persistent::{DefaultPersistentComponent, make_persistent};

use super::prices::DefaultShopEntries;

impl DefaultPersistentComponent for Shop {}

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
        stock_new_shops
            .run_if(resource_exists::<DefaultShopEntries>)
            .in_set(FixedUpdateSet::Main)
            .run_if(in_state(GameState::Playing)),
    );
}
