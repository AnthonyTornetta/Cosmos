//! Client-side logic for non-player characters

use bevy::prelude::*;

mod person;

pub(super) fn register(app: &mut App) {
    person::register(app);
}
