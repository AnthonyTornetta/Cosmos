//! Pause menu

use bevy::{
    app::{App, Update},
    prelude::*,
};
use bevy_renet::RenetClient;
use cosmos_core::{ecs::NeedsDespawned, state::GameState};

use crate::{
    asset::asset_loader::load_assets,
    input::inputs::{CosmosInputs, InputChecker, InputHandler},
    ui::friends::InviteFriendsUiBundle,
    window::setup::CursorFlagsSet,
};

use super::{
    CloseMenuMessage, CloseMethod, OpenMenu,
    components::{
        button::{ButtonEvent, ButtonStyles, CosmosButton},
        panel::{BACKDROP_COLOR, backdrop, divider, menu_button, panel, panel_header, text_font},
        show_cursor::ShowCursor,
    },
    constants::PANEL_TEXT,
    font::DefaultFont,
    settings::{NeedsSettingsAdded, SettingsCancelButtonMessage, SettingsDoneButtonMessage, SettingsMenuSet},
};

#[derive(Component)]
struct PauseMenu;

fn toggle_pause_menu(
    load_friend_image: Res<LoadFriendImage>,
    mut commands: Commands,
    mut q_open_menus: Query<(Entity, &OpenMenu, &mut Visibility, Option<&mut Node>)>,
    q_pause_menu: Query<Entity, With<PauseMenu>>,
    input_handler: InputChecker,
    font: Res<DefaultFont>,
    mut evw_close_custom_menus: MessageWriter<CloseMenuMessage>,
) {
    if !input_handler.check_just_pressed(CosmosInputs::Pause) {
        return;
    }

    if !q_open_menus.is_empty() {
        if close_topmost_menus(&mut q_open_menus, &mut commands, &mut evw_close_custom_menus)
            && let Ok(ent) = q_pause_menu.single()
        {
            commands.entity(ent).insert(Visibility::Visible);
        }
        return;
    }

    commands
        .spawn((
            Name::new("Pause Menu"),
            backdrop(BACKDROP_COLOR),
            GlobalZIndex(100),
            PauseMenu,
            OpenMenu::new(0),
            ShowCursor,
        ))
        .with_children(|p| {
            p.spawn((Name::new("Pause Panel"), panel(420.0))).with_children(|p| {
                panel_header(p, &font, "Paused");

                p.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    padding: UiRect::all(Val::Px(24.0)),
                    ..Default::default()
                })
                .with_children(|p| {
                    let (btn, node) = menu_button(&font, "Resume", ButtonStyles::primary());
                    p.spawn((
                        CosmosButton {
                            text: btn.text.clone().map(|(text, _, color)| (text, text_font(&font, 24.0), color)),
                            ..btn
                        },
                        Node {
                            height: Val::Px(62.0),
                            ..node
                        },
                    ))
                    .observe(resume);

                    p.spawn(menu_button(&font, "Settings", ButtonStyles::subtle()))
                        .observe(settings_clicked);

                    // Icon + text, so this can't use the button's own text
                    let (_, node) = menu_button(&font, "", ButtonStyles::subtle());
                    p.spawn((
                        Name::new("Invite Friends Button"),
                        CosmosButton {
                            button_styles: Some(ButtonStyles::subtle()),
                            ..Default::default()
                        },
                        Node {
                            column_gap: Val::Px(12.0),
                            ..node
                        },
                    ))
                    .observe(|_: On<ButtonEvent>, mut commands: Commands| {
                        commands.spawn((Name::new("Steam Invite Friends UI"), InviteFriendsUiBundle::default()));
                    })
                    .with_children(|p| {
                        p.spawn((
                            ImageNode::new(load_friend_image.0.clone()),
                            Node {
                                width: Val::Px(28.0),
                                height: Val::Px(28.0),
                                ..Default::default()
                            },
                            Pickable::IGNORE,
                        ));
                        p.spawn((
                            Text::new("Invite Friends"),
                            text_font(&font, 22.0),
                            TextColor(PANEL_TEXT),
                            Pickable::IGNORE,
                        ));
                    });

                    p.spawn(divider());

                    p.spawn(menu_button(&font, "Disconnect", ButtonStyles::subtle_danger()))
                        .observe(disconnect_clicked);
                });
            });
        });
}

fn close_topmost_menus(
    q_open_menus: &mut Query<(Entity, &OpenMenu, &mut Visibility, Option<&mut Node>)>,
    commands: &mut Commands,
    evw_close_custom_menus: &mut MessageWriter<CloseMenuMessage>,
) -> bool {
    let mut open = q_open_menus
        .iter_mut()
        .collect::<Vec<(Entity, &OpenMenu, Mut<Visibility>, Option<Mut<Node>>)>>();

    open.sort_by_key(|a| std::cmp::Reverse(a.1.level()));
    let topmost = open[0].1.level();
    for (ent, open_menu, mut visibility, node) in open {
        if open_menu.level() != topmost {
            return false;
        }

        match open_menu.close_method() {
            CloseMethod::Disabled => return false,
            CloseMethod::Despawn => {
                commands.entity(ent).insert(NeedsDespawned);
            }
            CloseMethod::Display => {
                let Some(mut node) = node else {
                    error!("Open menu type set to `Display::None`, but this is not a UI node!");
                    continue;
                };
                commands.entity(ent).remove::<OpenMenu>().remove::<ShowCursor>();
                node.display = Display::None;
            }
            CloseMethod::Visibility => {
                commands
                    .entity(ent)
                    .remove::<OpenMenu>()
                    // Typically ShowCursor is used in conjunction w/ OpenMenu. Maybe these should
                    // be combined at some point?
                    .remove::<ShowCursor>();
                *visibility = Visibility::Hidden;
            }
            CloseMethod::Custom => {
                evw_close_custom_menus.write(CloseMenuMessage(ent));
            }
        }
    }

    true
}

#[derive(Component)]
struct PauseMenuSettingsMenu;

fn settings_clicked(_trigger: On<ButtonEvent>, mut commands: Commands, mut q_pause_menu: Query<&mut Visibility, With<PauseMenu>>) {
    if let Ok(mut vis) = q_pause_menu.single_mut() {
        *vis = Visibility::Hidden;
    }

    commands.spawn((
        Name::new("Pause Menu Settings"),
        backdrop(BACKDROP_COLOR),
        GlobalZIndex(101),
        OpenMenu::new(1),
        NeedsSettingsAdded,
        PauseMenuSettingsMenu,
    ));
}

fn settings_done(mut commands: Commands, q_settings_menu: Query<Entity, With<PauseMenuSettingsMenu>>) {
    for ent in q_settings_menu.iter() {
        commands.entity(ent).insert(NeedsDespawned);
    }
}

fn show_pause_if_no_settings(
    q_settings_menu: Query<(), (With<PauseMenuSettingsMenu>, Without<NeedsDespawned>)>,
    mut q_pause_visibility: Query<&mut Visibility, With<PauseMenu>>,
) {
    if q_settings_menu.is_empty() {
        for mut vis in q_pause_visibility.iter_mut() {
            *vis = Visibility::default();
        }
    }
}

fn disconnect_clicked(_trigger: On<ButtonEvent>, mut client: ResMut<RenetClient>) {
    client.disconnect();
}

fn resume(_trigger: On<ButtonEvent>, mut commands: Commands, q_pause_menu: Query<Entity, With<PauseMenu>>) {
    if let Ok(pause_ent) = q_pause_menu.single() {
        commands.entity(pause_ent).insert(NeedsDespawned);
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// When the `Escape` key is pressed to open the pause menu, this set will be called
pub enum CloseMenusSet {
    /// This set is when close any menus open will be closed when `Escape` is pressed.
    CloseMenus,
}

#[derive(Resource)]
struct LoadFriendImage(Handle<Image>);

pub(super) fn register(app: &mut App) {
    app.configure_sets(Update, CloseMenusSet::CloseMenus);

    load_assets::<Image, LoadFriendImage, 1>(
        app,
        GameState::Loading,
        ["cosmos/images/ui/invite_friends.png"],
        |mut commands, [handle]| {
            commands.insert_resource(LoadFriendImage(handle.0));
        },
    );

    app.add_systems(
        Update,
        (toggle_pause_menu.in_set(CloseMenusSet::CloseMenus),)
            .chain()
            .run_if(in_state(GameState::Playing))
            .before(CursorFlagsSet::UpdateCursorFlags),
    )
    .add_systems(
        Update,
        (
            settings_done
                .run_if(on_message::<SettingsDoneButtonMessage>.or_else(on_message::<SettingsCancelButtonMessage>))
                .after(SettingsMenuSet::SettingsMenuInteractions),
            show_pause_if_no_settings,
        )
            .chain(),
    );
}
