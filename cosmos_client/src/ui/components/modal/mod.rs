//! A pop-up that appears over all other UI elements

use bevy::prelude::*;

use crate::ui::{
    OpenMenu,
    components::{
        button::{ButtonStyles, CosmosButton},
        window::GuiWindow,
    },
    constants::{CONTROL_RADIUS, PANEL_TEXT},
    font::DefaultFont,
};

pub mod confirm_modal;
pub mod text_modal;

#[derive(Component, Default)]
#[require(Node)]
/// A pop-up that appears over all other UI elements
pub struct Modal {
    /// The title of the modal that will be shown
    pub title: String,
}

#[derive(Component)]
/// The body of a pop-up that appears over all other UI elements
pub struct ModalBody(Entity);

/// The Z-Index of all modals
pub const MODAL_MENU_LEVEL: u32 = 10;

fn on_add_modal(mut commands: Commands, q_modal: Query<(&mut Node, Entity, &Modal, Option<&Children>), Added<Modal>>) {
    for (node, ent, modal, children) in q_modal.iter() {
        let body_node = node.clone();
        let mut modal_body = commands.spawn((
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(24.0)),
                row_gap: Val::Px(16.0),
                ..Default::default()
            },
            Name::new("Modal Body"),
        ));

        if let Some(children) = children {
            for child in children {
                modal_body.add_child(*child);
            }
        }

        let modal_body = modal_body.id();

        commands
            .entity(ent)
            .insert((
                GuiWindow {
                    title: modal.title.clone(),
                    body_styles: body_node,
                    ..Default::default()
                },
                Node {
                    margin: UiRect::all(Val::Auto),
                    position_type: PositionType::Absolute,
                    width: Val::Px(480.0),
                    max_width: Val::Percent(92.0),
                    ..Default::default()
                },
                OpenMenu::new(MODAL_MENU_LEVEL),
                ModalBody(modal_body),
            ))
            .add_child(modal_body);
    }
}

/// The row of buttons along the bottom of a modal
pub(super) fn modal_button_row() -> Node {
    Node {
        width: Val::Percent(100.0),
        column_gap: Val::Px(10.0),
        margin: UiRect::top(Val::Px(8.0)),
        ..Default::default()
    }
}

/// One of the buttons along the bottom of a modal
pub(super) fn modal_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    (
        CosmosButton {
            text: Some((
                text.into(),
                TextFont {
                    font_size: FontSize::Px(20.0),
                    font: font.get().into(),
                    ..Default::default()
                },
                TextColor(PANEL_TEXT),
            )),
            button_styles: Some(styles),
            ..Default::default()
        },
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            height: Val::Px(50.0),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
    )
}

pub(super) fn register(app: &mut App) {
    text_modal::register(app);
    confirm_modal::register(app);

    app.add_systems(Update, on_add_modal);
}
