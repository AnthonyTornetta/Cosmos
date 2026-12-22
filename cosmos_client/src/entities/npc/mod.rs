//! Client-side logic for non-player characters

use bevy::prelude::*;

pub mod interact;
mod person;
mod shop;

pub(super) fn register(app: &mut App) {
    interact::register(app);
    person::register(app);
    shop::register(app);
}
