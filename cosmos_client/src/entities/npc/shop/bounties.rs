//! The bounty board a shop NPC shows.
//!
//! Bounties don't exist in the game yet, so this is currently just a placeholder that always
//! shows an empty board. Once bounties are added, they could be a synced component on the
//! station (like its [`cosmos_core::shop::Shop`]) and listed in [`spawn_bounty_board`].

use bevy::prelude::*;

use crate::ui::{
    constants::{PANEL_ACCENT, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT},
    font::DefaultFont,
};

/// What the NPC says when showing the bounty board
pub(super) const BOUNTY_BOARD_LINE: &str = "Nothing on the board right now. Check back with me later.";

/// Spawns the bounty board listing.
pub(super) fn spawn_bounty_board(p: &mut ChildSpawnerCommands, font: &DefaultFont) {
    p.spawn((
        Name::new("Bounty Board"),
        BackgroundColor(PANEL_INSET_BACKGROUND),
        BorderColor::all(PANEL_DIVIDER),
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(16.0)),
            row_gap: Val::Px(12.0),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            ..Default::default()
        },
    ))
    .with_children(|p| {
        p.spawn((
            Text::new("BOUNTY BOARD"),
            TextFont {
                font: font.get().into(),
                font_size: FontSize::Px(16.0),
                ..Default::default()
            },
            TextColor(PANEL_ACCENT),
        ));

        p.spawn((
            Name::new("No Bounties"),
            Node {
                min_height: Val::Px(80.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((
                Text::new("No bounties are currently posted."),
                TextFont {
                    font: font.get().into(),
                    font_size: FontSize::Px(20.0),
                    ..Default::default()
                },
                TextColor(PANEL_MUTED_TEXT),
            ));
        });
    });
}
