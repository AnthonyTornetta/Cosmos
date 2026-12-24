//! Keeps transform interpolation from blending across a change of parent

use bevy::prelude::*;
use bevy_transform_interpolation::{RotationEasingState, TranslationEasingState};

/// An entity's [`Transform`] is relative to its parent, so when the parent changes the easing
/// start (recorded before the change) and end (recorded after) are in different spaces.
///
/// Easing between them would draw the entity somewhere meaningless for a frame, so start the
/// easing at the new transform instead.
fn snap_easing_on_parent_change(
    q_parent_changed: Query<Entity, Changed<ChildOf>>,
    mut removed_parents: RemovedComponents<ChildOf>,
    mut q_easing: Query<(&Transform, Option<&mut TranslationEasingState>, Option<&mut RotationEasingState>)>,
) {
    for ent in q_parent_changed.iter().chain(removed_parents.read()) {
        let Ok((trans, translation, rotation)) = q_easing.get_mut(ent) else {
            continue;
        };

        if let Some(mut translation) = translation {
            translation.start = Some(trans.translation);
        }
        if let Some(mut rotation) = rotation {
            rotation.start = Some(trans.rotation);
        }
    }
}

pub(super) fn register(app: &mut App) {
    // Runs after `FixedUpdate`'s parent changes are applied, but before `FixedLast` records the
    // easing end.
    app.add_systems(FixedPostUpdate, snap_easing_on_parent_change);
}
