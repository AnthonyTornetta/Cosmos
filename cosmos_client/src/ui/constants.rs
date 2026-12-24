//! Constants used throughout the UI

/// A character representing an `X`.
pub const CROSS: char = '✕';
/// A character representing check mark.
pub const CHECK: char = '✓';

use bevy::color::Color;

/// Background of a solid menu panel (such as the shop or an NPC's dialogue box)
pub const PANEL_BACKGROUND: Color = Color::srgba(0.067, 0.106, 0.145, 0.96);
/// Background of a section nested within a menu panel
pub const PANEL_INSET_BACKGROUND: Color = Color::srgba(0.0, 0.0, 0.0, 0.28);
/// Primary text color used on panels
pub const PANEL_TEXT: Color = Color::srgb(0.890, 0.929, 0.949);
/// De-emphasized text color used on panels
pub const PANEL_MUTED_TEXT: Color = Color::srgb(0.635, 0.718, 0.776);
/// Accent color used for panel borders, headings, and selections
pub const PANEL_ACCENT: Color = Color::srgb(0.478, 0.827, 0.863);
/// A subtle version of [`PANEL_ACCENT`] for dividers and inactive borders
pub const PANEL_DIVIDER: Color = Color::srgba(0.478, 0.827, 0.863, 0.25);
/// Used to display amounts of credits
pub const CREDITS_COLOR: Color = Color::srgb(1.0, 0.851, 0.4);
/// Used for successful or favorable outcomes
pub const POSITIVE_COLOR: Color = Color::srgb(0.4, 0.8, 0.475);
/// Used for errors or unfavorable outcomes
pub const NEGATIVE_COLOR: Color = Color::srgb(0.937, 0.42, 0.388);
/// Background of a selected row, tab, or slot on a panel
pub const PANEL_SELECTED: Color = Color::srgba(0.478, 0.827, 0.863, 0.2);

/// Background of the main (confirming) action on a panel
pub const PRIMARY_BUTTON_COLOR: Color = Color::srgb(0.18, 0.55, 0.35);
/// [`PRIMARY_BUTTON_COLOR`] when hovered
pub const PRIMARY_BUTTON_HOVER_COLOR: Color = Color::srgb(0.22, 0.65, 0.42);
/// Background of a destructive action on a panel (such as deleting something)
pub const DANGER_BUTTON_COLOR: Color = Color::srgb(0.706, 0.278, 0.247);
/// [`DANGER_BUTTON_COLOR`] when hovered
pub const DANGER_BUTTON_HOVER_COLOR: Color = Color::srgb(0.8, 0.33, 0.3);

/// Corner radius of a top-level panel (window)
pub const PANEL_RADIUS: f32 = 16.0;
/// Corner radius of a section nested within a panel
pub const SECTION_RADIUS: f32 = 12.0;
/// Corner radius of a control (button, input, tab)
pub const CONTROL_RADIUS: f32 = 8.0;

/// Background of a row in a list on a panel
pub const PANEL_ROW: Color = Color::srgba(1.0, 1.0, 1.0, 0.03);
/// [`PANEL_ROW`] when hovered
pub const PANEL_ROW_HOVER: Color = Color::srgba(1.0, 1.0, 1.0, 0.09);
/// Background of a filled button that can't currently be pressed
pub const DISABLED_BUTTON_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.08);
