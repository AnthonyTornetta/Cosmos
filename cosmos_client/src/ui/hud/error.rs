use bevy::prelude::*;
use cosmos_core::{ecs::NeedsDespawned, state::GameState};

use crate::ui::{
    components::toast::{ToastKind, spawn_toast},
    constants::PANEL_TEXT,
    font::DefaultFont,
};

#[derive(Message, Debug)]
pub struct ShowInfoPopup {
    pub text: String,
    pub popup_type: PopupType,
}

#[derive(Debug, Clone, Copy)]
pub enum PopupType {
    Success,
    Error,
}

impl ShowInfoPopup {
    pub fn success(message: impl Into<String>) -> Self {
        Self {
            text: message.into(),
            popup_type: PopupType::Success,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            text: message.into(),
            popup_type: PopupType::Error,
        }
    }
}

#[derive(Component, Debug)]
struct PopupsList;

#[derive(Component, Debug)]
struct Popup(f32);

fn init_error_list(mut commands: Commands) {
    commands.spawn((
        Name::new("Popup List"),
        PopupsList,
        Node {
            top: Val::Px(24.0),
            right: Val::Px(16.0),
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0),
            ..Default::default()
        },
        Pickable::IGNORE,
        // Above any open windows, since these are often the result of something done in one
        GlobalZIndex(30),
    ));
}

const WIDTH: f32 = 380.0;

fn show_error(
    font: Res<DefaultFont>,
    q_errors: Query<Entity, With<PopupsList>>,
    mut commands: Commands,
    mut evr_error: MessageReader<ShowInfoPopup>,
) {
    for ev in evr_error.read() {
        let Ok(ent) = q_errors.single() else {
            return;
        };

        info!("{ev:?}");

        let kind = match ev.popup_type {
            PopupType::Error => ToastKind::Error,
            PopupType::Success => ToastKind::Success,
        };

        commands.entity(ent).with_children(|p| {
            spawn_toast(
                p,
                &font,
                kind,
                [(ev.text.clone(), PANEL_TEXT)],
                Node {
                    width: Val::Px(WIDTH),
                    ..Default::default()
                },
                Popup(0.0),
            );
        });
    }
}

const POPUP_ALIVE_SECS: f32 = 8.0;

fn tick_error(mut commands: Commands, mut q_error: Query<(Entity, &mut Node, &mut Popup)>, time: Res<Time>) {
    for (entity, mut node, mut err) in q_error.iter_mut() {
        err.0 += time.delta_secs();
        let left = (err.0 - POPUP_ALIVE_SECS).max(0.0).powf(4.0);
        node.left = Val::Px(left);

        if left > 2.0 * WIDTH {
            commands.entity(entity).insert(NeedsDespawned);
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_message::<ShowInfoPopup>()
        .add_systems(Update, (show_error, tick_error).chain())
        .add_systems(OnEnter(GameState::Playing), init_error_list);
}
