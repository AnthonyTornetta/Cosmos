//! Building blocks for the floating panels used by full-screen menus (title screen, pause menu,
//! settings, ...), so they all share the same look.
//!
//! In-game windows that can be dragged around should use [`super::window::GuiWindow`] instead.

use bevy::{ecs::observer::IntoEntityObserver, prelude::*};

use crate::ui::{
    constants::{CROSS, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_RADIUS, PANEL_TEXT},
    font::DefaultFont,
};

use super::button::{ButtonStyles, CosmosButton};

/// How much a [`backdrop`] darkens what is behind it by default
pub const BACKDROP_COLOR: Color = Color::srgba(0.016, 0.027, 0.039, 0.6);

/// Creates a [`TextFont`] using the default font
pub fn text_font(font: &DefaultFont, size: f32) -> TextFont {
    TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

/// A full-screen node that dims what is behind it and centers its children
pub fn backdrop(color: Color) -> (Node, BackgroundColor) {
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        },
        BackgroundColor(color),
    )
}

/// The frame of a panel: a dark, rounded box with an accent outline.
///
/// Children are laid out in a column. Use [`panel_header`] for its title.
pub fn panel(width: f32) -> (Node, BackgroundColor, BorderColor) {
    (
        Node {
            width: Val::Px(width),
            max_width: Val::Percent(92.0),
            max_height: Val::Percent(90.0),
            flex_direction: FlexDirection::Column,
            align_self: AlignSelf::Center,
            border: UiRect::all(Val::Px(2.0)),
            border_radius: BorderRadius::all(Val::Px(PANEL_RADIUS)),
            ..Default::default()
        },
        BackgroundColor(PANEL_BACKGROUND),
        BorderColor::all(PANEL_ACCENT),
    )
}

/// The title of a [`panel`], with a divider below it
pub fn panel_header<'a>(p: &'a mut ChildSpawnerCommands, font: &DefaultFont, title: &str) -> EntityCommands<'a> {
    let mut ecmds = p.spawn((
        Name::new("Panel Header"),
        Node {
            min_height: Val::Px(72.0),
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            padding: UiRect::new(Val::Px(24.0), Val::Px(14.0), Val::Px(0.0), Val::Px(0.0)),
            border: UiRect::bottom(Val::Px(1.0)),
            ..Default::default()
        },
        BorderColor::all(PANEL_DIVIDER),
    ));

    ecmds.with_children(|p| {
        p.spawn((
            Text::new(title),
            text_font(font, 30.0),
            TextColor(PANEL_TEXT),
            Node {
                flex_grow: 1.0,
                ..Default::default()
            },
        ));
    });

    ecmds
}

/// A [`panel_header`] with a close button that runs `on_close` when clicked
pub fn panel_header_with_close<M>(p: &mut ChildSpawnerCommands, font: &DefaultFont, title: &str, on_close: impl IntoEntityObserver<M>) {
    panel_header(p, font, title).with_children(|p| {
        p.spawn((
            Name::new("Close Button"),
            CosmosButton {
                text: Some((CROSS.into(), text_font(font, 22.0), TextColor(PANEL_TEXT))),
                button_styles: Some(ButtonStyles::subtle()),
                ..Default::default()
            },
            Node {
                width: Val::Px(44.0),
                height: Val::Px(44.0),
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..Default::default()
            },
        ))
        .observe(on_close);
    });
}

/// A full-width button for the column of buttons in a menu
pub fn menu_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    (
        CosmosButton {
            text: Some((text.into(), text_font(font, 22.0), TextColor(styles.foreground_color))),
            button_styles: Some(styles),
            ..Default::default()
        },
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(58.0),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(10.0)),
            ..Default::default()
        },
    )
}

/// A thin horizontal line to separate groups of things in a panel
pub fn divider() -> (Node, BackgroundColor) {
    (
        Node {
            height: Val::Px(1.0),
            flex_shrink: 0.0,
            margin: UiRect::vertical(Val::Px(4.0)),
            ..Default::default()
        },
        BackgroundColor(PANEL_DIVIDER),
    )
}
