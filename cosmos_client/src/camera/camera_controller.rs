//! Handles the player's camera movement.

use std::f32::consts::PI;

use bevy::prelude::*;
use bevy_rapier3d::na::clamp;
use cosmos_core::{
    ecs::sets::FixedUpdateSet,
    netty::client::LocalPlayer,
    state::GameState,
    structure::{planet::Planet, ship::pilot::Pilot},
};

use crate::{
    rendering::MainCamera,
    settings::MouseSensitivity,
    structure::planet::align_player::{PlayerAlignment, align_player},
    window::setup::{CursorFlags, DeltaCursorPosition},
};

/// Attach this to the player to give it a first person camera
#[derive(Component, Default, Debug)]
pub struct CameraHelper {
    angle_y: f32,
    angle_x: f32,
}

impl CameraHelper {
    fn rotate_player(&mut self, player_transform: &mut Transform) {
        const MAX_RADIANS: f32 = 80.0_f32.to_radians();
        let camera_yaw = self.angle_y.clamp(-MAX_RADIANS, MAX_RADIANS);
        let body_yaw = self.angle_y - camera_yaw;
        self.angle_y = camera_yaw;
        // Yaw is relative to the player's local up, regardless of the planet's orientation.
        player_transform.rotate_local_y(body_yaw);
    }

    fn reset(&mut self) {
        self.angle_x = 0.0;
        self.angle_y = 0.0;
    }

    /// The camera's rotation relative to the player
    fn rotation(&self) -> Quat {
        Quat::from_axis_angle(Vec3::Y, self.angle_y) * Quat::from_axis_angle(Vec3::X, self.angle_x)
    }

    /// Rotates the player so their up moves `amount` (0..=1) of the way towards `target_up`,
    /// while keeping the direction the camera is looking in unchanged.
    ///
    /// Heading is folded into the player's body, and only pitch is left on the camera.
    fn align_player_up(&mut self, player_transform: &mut Transform, target_up: Vec3, amount: f32) {
        let view_forward = player_transform.rotation * self.rotation() * Vec3::NEG_Z;

        // Build the fully aligned rotation directly (rather than via `Quat::from_rotation_arc`, which
        // treats tiny differences as no rotation and so never quite finishes aligning).
        let rotation = player_transform.rotation;
        let forward = rotation * Vec3::NEG_Z;
        let mut aligned_forward = forward.reject_from_normalized(target_up);
        if aligned_forward.length_squared() < 1e-6 {
            // Looking straight along the target up - tip forwards/backwards onto the plane instead.
            aligned_forward = -forward.dot(target_up).signum() * (rotation * Vec3::Y);
        }
        let aligned = Transform::IDENTITY.looking_to(aligned_forward, target_up).rotation;
        let rotation = rotation.slerp(aligned, amount).normalize();

        let local_forward = rotation.inverse() * view_forward;
        let yaw = f32::atan2(-local_forward.x, -local_forward.z);

        player_transform.rotation = (rotation * Quat::from_rotation_y(yaw)).normalize();
        self.angle_y = 0.0;
        self.angle_x = local_forward.y.clamp(-1.0, 1.0).asin().clamp(-PI / 2.0 + 0.001, PI / 2.0 - 0.001);
    }
}

fn process_player_camera(
    mut q_camera: Query<(&mut Transform, &mut CameraHelper, &ChildOf), With<MainCamera>>,
    mut q_player_trans: Query<&mut Transform, (Without<MainCamera>, With<LocalPlayer>)>,
    is_pilot_query: Query<&LocalPlayer, With<Pilot>>,
    cursor_delta: Res<DeltaCursorPosition>,
    cursor_flags: Res<CursorFlags>,
    sensitivity: Res<MouseSensitivity>,
    q_is_player_aligned: Query<(), (With<PlayerAlignment>, With<LocalPlayer>, Without<MainCamera>)>,
) {
    if !cursor_flags.is_cursor_locked() {
        return;
    }

    // get the camera info and transform
    // assuming there is exactly one main camera entity, so query::single() is OK
    let Ok((mut camera_transform, mut camera_helper, parent)) = q_camera.single_mut() else {
        error!("Missing player camera!");
        return;
    };

    if is_pilot_query.is_empty() {
        camera_helper.angle_x += cursor_delta.y * 0.005 * sensitivity.0;
        camera_helper.angle_y += -cursor_delta.x * 0.005 * sensitivity.0;

        // looking straight down/up breaks movement - too lazy to make better fix
        camera_helper.angle_x = clamp(camera_helper.angle_x, -PI / 2.0 + 0.001, PI / 2.0 - 0.001);

        if !q_is_player_aligned.is_empty() {
            let parent = parent.parent();

            let Ok(mut player_trans) = q_player_trans.get_mut(parent) else {
                error!("Player missing transform");
                return;
            };

            camera_helper.rotate_player(&mut player_trans);

            camera_transform.rotation = camera_helper.rotation();

            // let left_over = camera_transform.rotation.angle_between(Quat::from_axis_angle(Vec3::Y, MAX_RADIANS));
            //
            // let right_over = camera_transform
            //     .rotation
            //     .angle_between(Quat::from_axis_angle(Vec3::Y, -MAX_RADIANS));
            //
            // let mut delta = 0.0;
            // if left_over < 0.0 {
            //     delta += left_over;
            // }
            // if right_over > 0.0 {
            //     delta += right_over;
            // }
            //
            // camera_transform.rotation *= Quat::from_axis_angle(Vec3::Y, delta);
            // player_trans.rotation *= Quat::from_axis_angle(Vec3::Y, -delta);
        }
    } else {
        camera_helper.reset();
    }
}

fn adjust_player_to_face_camera(
    mut q_player_trans: Query<&mut Transform, (Without<PlayerAlignment>, With<LocalPlayer>, Without<MainCamera>)>,
    mut q_cam_trans: Query<(&mut Transform, &mut CameraHelper), With<MainCamera>>,
) {
    let Ok(mut local_t) = q_player_trans.single_mut() else {
        return;
    };
    let Ok((mut cam_t, mut cam_helper)) = q_cam_trans.single_mut() else {
        return;
    };

    local_t.rotation *= cam_helper.rotation();
    cam_t.rotation = Quat::IDENTITY;
    cam_helper.reset();
}

/// When the player is inside a structure they're aligned to (such as walking around a ship), rotates
/// them so their up matches the structure's alignment axis. Without this, a player who entered the
/// ship while floating at an angle would stay tilted relative to it.
///
/// Planets are handled separately in [`align_player`].
fn align_player_to_parent_structure(
    mut q_player: Query<(&mut Transform, &ChildOf, &PlayerAlignment), (With<LocalPlayer>, Without<Pilot>, Without<MainCamera>)>,
    mut q_camera: Query<(&mut Transform, &mut CameraHelper), With<MainCamera>>,
    q_planet: Query<(), With<Planet>>,
) {
    // Smoothly roll into place, but snap once close enough so it actually finishes.
    const ALIGN_SPEED: f32 = 0.3;
    const SNAP_RADIANS: f32 = 0.01;
    const ALIGNED_EPSILON: f32 = 1e-5;

    let Ok((mut player_trans, child_of, alignment)) = q_player.single_mut() else {
        return;
    };

    if alignment.aligned_to != child_of.parent() || q_planet.contains(alignment.aligned_to) {
        return;
    }

    let target_up = alignment.axis.as_vec3();
    if player_trans.up().abs_diff_eq(target_up, ALIGNED_EPSILON) {
        return;
    }
    let angle = player_trans.up().angle_between(target_up);

    let Ok((mut cam_trans, mut cam_helper)) = q_camera.single_mut() else {
        return;
    };

    let amount = if angle < SNAP_RADIANS { 1.0 } else { ALIGN_SPEED };
    cam_helper.align_player_up(&mut player_trans, target_up, amount);
    cam_trans.rotation = cam_helper.rotation();
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (align_player_to_parent_structure, process_player_camera)
            .chain()
            .in_set(FixedUpdateSet::Main)
            .after(align_player)
            .run_if(in_state(GameState::Playing)),
    )
    .add_systems(
        FixedUpdate,
        adjust_player_to_face_camera
            .in_set(FixedUpdateSet::Main)
            .after(process_player_camera),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligning_to_structure_keeps_view_direction_and_converges() {
        for initial in [
            Quat::from_euler(EulerRot::XYZ, 0.7, -1.3, 2.1),
            Quat::from_euler(EulerRot::XYZ, -2.5, 0.4, -0.9),
            Quat::from_rotation_x(PI - 0.2),
            // Looking straight up
            Quat::from_rotation_x(PI / 2.0),
        ] {
            let mut player = Transform::from_rotation(initial);
            let mut helper = CameraHelper {
                angle_y: 0.5,
                angle_x: -0.3,
            };
            let view = (initial * helper.rotation() * Vec3::NEG_Z).normalize();

            for _ in 0..40 {
                helper.align_player_up(&mut player, Vec3::Y, 0.3);
                let new_view = player.rotation * helper.rotation() * Vec3::NEG_Z;
                assert!(new_view.abs_diff_eq(view, 1e-3), "{new_view:?} != {view:?}");
                assert_eq!(helper.angle_y, 0.0);
            }

            helper.align_player_up(&mut player, Vec3::Y, 1.0);
            assert!(player.up().abs_diff_eq(Vec3::Y, 1e-5), "{initial:?} {:?}", player.up());
            assert!((player.rotation.length() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn camera_yaw_turns_about_local_up_on_every_rotated_face() {
        for planet_rotation in [Quat::IDENTITY, Quat::from_euler(EulerRot::XYZ, 0.4, -0.7, 1.2)] {
            for up in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
                for yaw in [-2.0, 0.3, 2.0] {
                    let initial = planet_rotation * Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(0.8);
                    let mut player = Transform::from_rotation(initial);
                    let mut helper = CameraHelper {
                        angle_y: yaw,
                        angle_x: 0.4,
                    };
                    helper.rotate_player(&mut player);

                    assert!((player.rotation * Vec3::Y).abs_diff_eq(initial * Vec3::Y, 1e-5));
                    let view = player.rotation * Quat::from_rotation_y(helper.angle_y) * Quat::from_rotation_x(helper.angle_x);
                    let expected = initial * Quat::from_rotation_y(yaw) * Quat::from_rotation_x(0.4);
                    assert!((view * Vec3::NEG_Z).abs_diff_eq(expected * Vec3::NEG_Z, 1e-5));
                    assert!(helper.angle_y.abs() <= 80.0_f32.to_radians());
                }
            }
        }
    }
}
