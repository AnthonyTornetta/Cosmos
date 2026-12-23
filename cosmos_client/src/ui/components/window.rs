//! A wrapper around ui components that will make them movable and have a title bar with a close button.

use bevy::{picking::hover::PickingInteraction, prelude::*, window::PrimaryWindow};
use cosmos_core::ecs::NeedsDespawned;

use crate::{
    ui::{
        UiSystemSet,
        constants::{CONTROL_RADIUS, CROSS, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_RADIUS, PANEL_TEXT},
        font::DefaultFont,
    },
    window::setup::CursorFlagsSet,
};

use super::{
    button::{ButtonEvent, ButtonStyles, CosmosButton},
    show_cursor::{ShowCursor, any_open_menus},
};

#[derive(Debug, Component)]
#[require(Node, ShowCursor)]
/// A wrapper around ui components that will make them movable and have a title bar with a close button.
pub struct GuiWindow {
    /// The title that should be displayed
    pub title: String,
    /// Styles that effect the wrapper around the children of the window node
    pub body_styles: Node,
    /// The background color of the window's body (below the title bar). Defaults to transparent, so
    /// the window's panel background shows through.
    pub window_background: BackgroundColor,
}

impl Default for GuiWindow {
    fn default() -> Self {
        Self {
            title: Default::default(),
            body_styles: Default::default(),
            window_background: BackgroundColor(Color::NONE),
        }
    }
}

impl GuiWindow {
    /// The height of a window's title bar
    pub const TITLE_BAR_HEIGHT_PX: f32 = 72.0;
}

#[derive(Component)]
struct TitleBar {
    window_entity: Entity,
}

fn add_window(
    mut commands: Commands,
    mut q_added_window: Query<(Entity, &GuiWindow, Option<&Children>, &mut Node), Added<GuiWindow>>,
    font: Res<DefaultFont>,
    q_title_bar: Query<(), With<GuiWindowTitleBar>>,
) {
    for (ent, window, children, mut style) in &mut q_added_window {
        style.flex_direction = FlexDirection::Column;
        style.border = UiRect::all(Val::Px(2.0));
        style.border_radius = BorderRadius::all(Val::Px(PANEL_RADIUS));

        let font = &font.0;

        let mut window_body = None;

        let close_button = CloseButton(ent);

        let titlebar_children = children
            .map(|x| x.iter().filter(|x| q_title_bar.contains(*x)).collect::<Vec<_>>())
            .unwrap_or_default();

        commands
            .entity(ent)
            .insert((
                Pickable::default(),
                BackgroundColor(PANEL_BACKGROUND),
                BorderColor::all(PANEL_ACCENT),
                GlobalZIndex(5),
            ))
            .with_children(|parent| {
                // Title bar - a divider separates it from the body rather than a filled background
                let mut title_bar = parent.spawn((
                    Name::new("Title Bar"),
                    TitleBar { window_entity: ent },
                    PickingInteraction::None,
                    Pickable::default(),
                    BorderColor::all(PANEL_DIVIDER),
                    Node {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(12.0),
                        width: Val::Percent(100.0),
                        height: Val::Px(GuiWindow::TITLE_BAR_HEIGHT_PX),
                        flex_shrink: 0.0,
                        padding: UiRect::new(Val::Px(24.0), Val::Px(14.0), Val::Px(0.0), Val::Px(0.0)),
                        border: UiRect::bottom(Val::Px(1.0)),
                        ..default()
                    },
                ));

                title_bar.with_children(|parent| {
                    parent.spawn((
                        Pickable {
                            should_block_lower: false,
                            ..Default::default()
                        },
                        Name::new("Title Text"),
                        Text::new(&window.title),
                        TextColor(PANEL_TEXT),
                        TextFont {
                            font_size: FontSize::Px(28.0),
                            font: font.clone().into(),
                            ..Default::default()
                        },
                        Node {
                            // Pushes any extra title bar children + the close button to the right
                            flex_grow: 1.0,
                            ..Default::default()
                        },
                    ));
                });

                for child in titlebar_children {
                    title_bar.add_child(child);
                }

                title_bar.with_children(|parent| {
                    parent
                        .spawn((
                            Name::new("Window Close Button"),
                            close_button,
                            Node {
                                width: Val::Px(44.0),
                                height: Val::Px(44.0),
                                flex_shrink: 0.0,
                                border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                ..Default::default()
                            },
                            CosmosButton {
                                button_styles: Some(ButtonStyles::subtle()),
                                text: Some((
                                    CROSS.to_string(),
                                    TextFont {
                                        font_size: FontSize::Px(22.0),
                                        font: font.clone().into(),
                                        ..Default::default()
                                    },
                                    TextColor(PANEL_TEXT),
                                )),
                                ..Default::default()
                            },
                        ))
                        .observe(close_event_listener);
                });

                window_body = Some(
                    parent
                        .spawn((
                            Name::new("Window Body"),
                            window.window_background,
                            Node {
                                flex_grow: 1.0,
                                min_height: Val::Px(0.0),
                                // Keeps a colored body from poking out past the window's rounded corners
                                border_radius: BorderRadius::bottom(Val::Px(PANEL_RADIUS - 2.0)),
                                ..window.body_styles.clone()
                            },
                        ))
                        .id(),
                );
            });

        if let Some(children) = children {
            let window_body = window_body.expect("Set above");
            for &child in children {
                if !q_title_bar.contains(child) {
                    commands.entity(child).insert(ChildOf(window_body));
                }
            }
        }
    }
}

#[derive(Component, Debug)]
/// If something is the child of a [`GuiWindow`] with this component, this will be moved to be a child of
/// the title bar created by the [`GuiWindow`].
pub struct GuiWindowTitleBar;

fn move_window(
    q_window: Query<&Window, With<PrimaryWindow>>,
    mut q_style: Query<(&ComputedNode, &UiGlobalTransform, &mut Node)>,
    q_title_bar: Query<(&PickingInteraction, &TitleBar)>,
    mut last_cursor_pos: Local<Vec2>,
) {
    let Ok(window) = q_window.single() else {
        return;
    };

    let Some(cursor_pos) = window.cursor_position() else {
        return;
    };

    let delta = cursor_pos - *last_cursor_pos;
    *last_cursor_pos = cursor_pos;

    for (interaction, title_bar) in &q_title_bar {
        if *interaction == PickingInteraction::Pressed {
            let Ok((node, g_trans, mut style)) = q_style.get_mut(title_bar.window_entity) else {
                continue;
            };

            let scale = node.inverse_scale_factor();
            let logical_translation = g_trans.translation * scale;
            let logical_size = node.size() * scale;
            let bounds = Rect::from_center_size(logical_translation, logical_size);

            let left = match style.left {
                Val::Px(px) => px,
                _ => bounds.min.x,
            };

            let top = match style.top {
                Val::Px(px) => px,
                _ => bounds.min.y,
            };

            let width = bounds.max.x - bounds.min.x;
            let (max_x, max_y) = (window.width() - 50.0, window.height() - 50.0);
            let (min_x, min_y) = (50.0 - width, 0.0);

            style.left = Val::Px((left + delta.x).clamp(min_x, max_x));
            style.top = Val::Px((top + delta.y).clamp(min_y, max_y));
            if style.position_type != PositionType::Absolute {
                style.position_type = PositionType::Absolute;
            }
        }
    }
}

#[derive(Component, Debug)]
struct CloseButton(Entity);

fn close_event_listener(ev: On<ButtonEvent>, mut commands: Commands, q_close_button: Query<&CloseButton>) {
    let Ok(close_btn) = q_close_button.get(ev.0) else {
        return;
    };

    commands.entity(close_btn.0).insert(NeedsDespawned);
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// UI Window system set
pub enum UiWindowSystemSet {
    /// Creates the window
    CreateWindow,
    /// Messages such as closing and moving the window are performed
    SendWindowMessages,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        (UiWindowSystemSet::CreateWindow, UiWindowSystemSet::SendWindowMessages).in_set(UiSystemSet::DoUi),
    );

    app.add_systems(
        Update,
        (
            add_window.in_set(UiWindowSystemSet::CreateWindow),
            move_window
                .run_if(any_open_menus)
                .after(CursorFlagsSet::UpdateCursorFlags)
                .in_set(UiWindowSystemSet::SendWindowMessages),
        ),
    );
}
