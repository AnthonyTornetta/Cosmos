//! A wrapper around ui components that will make them movable and have a title bar with a close button.

use bevy::prelude::*;

use crate::ui::{
    UiSystemSet,
    constants::{CONTROL_RADIUS, PANEL_ACCENT, PANEL_INSET_BACKGROUND, PANEL_SELECTED, PANEL_TEXT},
    font::DefaultFont,
};

use super::button::{ButtonEvent, CosmosButton};

#[derive(Debug, Component, Default)]
/// The tab selected to be viewed - Should be put on the [`TabbedView`] entity.
pub enum SelectedTab {
    #[default]
    /// The first child (also the default displayed)
    Default,
    /// A specific tab (the String is the [`Tab`]'s header)
    Tab(String),
}

#[derive(Debug, Component)]
#[require(Node, SelectedTab)]
/// A wrapper around ui components that will make them movable and have a title bar with a close button.
pub struct TabbedView {
    /// The background color of the view (below the tabs). Defaults to transparent.
    pub view_background: BackgroundColor,
    /// The background color of the segmented control that holds the tabs
    pub tabs_background: BackgroundColor,
    /// The node the body of the tab views will use
    pub body_styles: Node,
}

impl Default for TabbedView {
    fn default() -> Self {
        Self {
            view_background: BackgroundColor(Color::NONE),
            tabs_background: BackgroundColor(PANEL_INSET_BACKGROUND),
            body_styles: Default::default(),
        }
    }
}

#[derive(Component, Reflect, Debug, Clone)]
/// This child of a [`TabbedView`] will only be shown if the tab with this name is selected
pub struct Tab {
    header: String,
}

impl Tab {
    /// This child of a [`TabbedView`] will only be shown if the tab with this name is selected
    pub fn new(header: impl Into<String>) -> Self {
        Self { header: header.into() }
    }
}

#[derive(Component)]
struct TabbedViewBody;
#[derive(Component)]
struct TabBar;

fn add_tab_view(
    mut commands: Commands,
    mut q_added_tabbed_view: Query<(Entity, &TabbedView, &SelectedTab, &Children, &mut Node), Added<TabbedView>>,
    font: Res<DefaultFont>,
    q_tab: Query<&Tab>,
    mut q_node: Query<&mut Node, (Without<TabbedView>, With<Tab>)>,
) {
    for (ent, tabbed_view, selected_tab, children, mut style) in &mut q_added_tabbed_view {
        style.flex_direction = FlexDirection::Column;

        let font = &font.0;

        let mut window_body = None;

        let tabs = children.iter().flat_map(|x| q_tab.get(x).map(|y| (x, y))).collect::<Vec<_>>();

        commands.entity(ent).with_children(|parent| {
            parent
                .spawn((
                    Name::new("Tabs Bar"),
                    TabBar,
                    // A segmented control, like the shop's Buy/Sell toggle
                    Node {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Row,
                        align_self: AlignSelf::FlexStart,
                        align_items: AlignItems::Center,
                        flex_shrink: 0.0,
                        column_gap: Val::Px(4.0),
                        padding: UiRect::all(Val::Px(4.0)),
                        margin: UiRect::axes(Val::Px(24.0), Val::Px(16.0)),
                        border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS + 2.0)),
                        ..default()
                    },
                    tabbed_view.tabs_background,
                ))
                .with_children(|p| {
                    for (idx, &(_, tab)) in tabs.iter().enumerate() {
                        let mut ecmds = p.spawn((
                            Name::new(format!("Tab: {}", tab.header)),
                            tab.clone(),
                            CosmosButton {
                                text: Some((
                                    tab.header.clone(),
                                    TextFont {
                                        font_size: FontSize::Px(18.0),
                                        font: font.clone().into(),
                                        ..Default::default()
                                    },
                                    TextColor(PANEL_TEXT),
                                )),
                                ..Default::default()
                            },
                            Node {
                                min_width: Val::Px(120.0),
                                height: Val::Px(40.0),
                                padding: UiRect::horizontal(Val::Px(14.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                ..Default::default()
                            },
                        ));

                        ecmds.observe(on_click_tab);

                        let selected = match selected_tab {
                            SelectedTab::Default => idx == 0,
                            SelectedTab::Tab(t) => &tab.header == t,
                        };
                        ecmds.insert(tab_colors(selected));
                    }
                });

            window_body = Some(
                parent
                    .spawn((
                        Name::new("Tab Body"),
                        tabbed_view.view_background,
                        TabbedViewBody,
                        Node {
                            flex_grow: 1.0,
                            min_height: Val::Px(0.0),
                            ..tabbed_view.body_styles.clone()
                        },
                    ))
                    .id(),
            );
        });

        for (idx, &(tab_ent, tab)) in tabs.iter().enumerate() {
            let window_body = window_body.expect("Set above");
            if let Ok(mut node) = q_node.get_mut(tab_ent) {
                match selected_tab {
                    SelectedTab::Default => {
                        if idx != 0 {
                            node.display = Display::None;
                        }
                    }
                    SelectedTab::Tab(t) => {
                        if &tab.header != t {
                            node.display = Display::None;
                        }
                    }
                }

                commands.entity(window_body).add_child(tab_ent);
            }
        }
    }
}

/// The background + border of a tab's button
fn tab_colors(selected: bool) -> (BackgroundColor, BorderColor) {
    if selected {
        (BackgroundColor(PANEL_SELECTED), BorderColor::all(PANEL_ACCENT))
    } else {
        (BackgroundColor(Color::NONE), BorderColor::all(Color::NONE))
    }
}

fn on_change_selected(
    q_changed_selected: Query<(&SelectedTab, &Children), (With<TabbedView>, Changed<SelectedTab>)>,
    mut q_tab: Query<(&Tab, &mut Node)>,
    q_tab_bar: Query<&Children, With<TabBar>>,
    q_tabbed_body: Query<&Children, With<TabbedViewBody>>,
    mut q_colors: Query<(&mut BackgroundColor, &mut BorderColor)>,
) {
    for (selected_tab, children) in q_changed_selected.iter() {
        let Some(tabbed_bar_children) = children.iter().flat_map(|x| q_tab_bar.get(x)).next() else {
            continue;
        };

        let Some(children) = children.iter().flat_map(|x| q_tabbed_body.get(x)).next() else {
            continue;
        };

        let mut first = true;
        for (child, tab_ent) in children.iter().zip(tabbed_bar_children.iter()) {
            let Ok((tab, mut node)) = q_tab.get_mut(child) else {
                continue;
            };

            let selected = match selected_tab {
                SelectedTab::Default => first,
                SelectedTab::Tab(t) => t == &tab.header,
            };

            node.display = if selected { Display::Flex } else { Display::None };
            if let Ok((mut bg, mut border)) = q_colors.get_mut(tab_ent) {
                (*bg, *border) = tab_colors(selected);
            }

            first = false;
        }
    }
}

fn on_click_tab(ev: On<ButtonEvent>, q_parent: Query<&ChildOf>, q_tab: Query<&Tab>, mut q_selected_tab: Query<&mut SelectedTab>) {
    let Ok(tab) = q_tab.get(ev.0) else {
        error!("No tab component on tab!");
        return;
    };
    let Ok(p) = q_parent.get(ev.0).and_then(|e| q_parent.get(e.parent())) else {
        error!("Invalid UI heirarchy");
        return;
    };

    let Ok(mut selected) = q_selected_tab.get_mut(p.parent()) else {
        error!("Unable to get selected tab component");
        return;
    };

    *selected = SelectedTab::Tab(tab.header.clone());
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// UI Window system set
pub enum UiTabViewSystemSet {
    /// Creates the window
    CreateTabView,
    /// Messages such as closing and moving the window are performed
    SendTabViewMessages,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        (UiTabViewSystemSet::CreateTabView, UiTabViewSystemSet::SendTabViewMessages).in_set(UiSystemSet::DoUi),
    );

    app.add_systems(
        Update,
        (
            add_tab_view.in_set(UiTabViewSystemSet::CreateTabView),
            on_change_selected.in_set(UiTabViewSystemSet::SendTabViewMessages),
        ),
    )
    .register_type::<Tab>();
}
