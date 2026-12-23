use bevy::prelude::*;

use crate::ui::constants::{
    NEGATIVE_COLOR, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_SELECTED,
    PANEL_TEXT,
};

pub(super) const BACKGROUND: Color = PANEL_BACKGROUND;
pub(super) const SURFACE: Color = PANEL_INSET_BACKGROUND;
pub(super) const BORDER: Color = PANEL_DIVIDER;
pub(super) const SELECTED: Color = PANEL_SELECTED;
pub(super) const TEXT: Color = PANEL_TEXT;
pub(super) const MUTED: Color = PANEL_MUTED_TEXT;
pub(super) const ACCENT: Color = PANEL_ACCENT;
pub(super) const DANGER: Color = NEGATIVE_COLOR;

pub(super) fn font(font: &Handle<Font>, size: f32) -> TextFont {
    TextFont {
        font: font.clone().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

pub(super) fn label(p: &mut ChildSpawnerCommands, handle: &Handle<Font>, text: &str, size: f32, color: Color) {
    p.spawn((
        Text::new(text),
        font(handle, size),
        TextColor(color),
        Node {
            max_width: Val::Percent(100.0),
            ..Default::default()
        },
    ));
}
