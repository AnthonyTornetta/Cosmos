//! Client logic for the shop

use bevy::prelude::*;

mod ui;

pub use ui::OpenShopUiMessage;

pub(super) fn register(app: &mut App) {
    ui::register(app);
}
