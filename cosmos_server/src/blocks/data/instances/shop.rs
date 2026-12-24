//! Gives shop blocks their shop

use bevy::app::App;
use cosmos_core::shop::Shop;

use crate::blocks::data::utils::add_default_block_data_for_block;

pub(super) fn register(app: &mut App) {
    // This is given its stock by `crate::shop::stock`
    add_default_block_data_for_block(app, |_, _| Shop::new("Shop"), "cosmos:shop");
}
