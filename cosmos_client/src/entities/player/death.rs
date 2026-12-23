//! Handles the client-side logic of dying + respawning

use bevy::prelude::*;
use bevy_renet::RenetClient;
use cosmos_core::{
    ecs::{NeedsDespawned, sets::FixedUpdateSet},
    entities::{
        health::Dead,
        player::respawn::{RequestRespawnMessage, RespawnMessage},
    },
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    physics::location::{Location, SetPosition},
};

use crate::ui::{
    CloseMenuMessage, CloseMethod, OpenMenu, UiSystemSet,
    components::{
        button::{ButtonEvent, ButtonStyles},
        panel::{backdrop, menu_button, panel, text_font},
        show_cursor::ShowCursor,
    },
    constants::{NEGATIVE_COLOR, PANEL_TEXT},
    font::DefaultFont,
};

#[derive(Component)]
struct DeathUi;

fn display_death_ui(
    mut commands: Commands,
    mut q_open_menus: Query<(Entity, &OpenMenu, &mut Visibility, &mut Node)>,
    q_added_death: Query<(), (Added<Dead>, With<LocalPlayer>)>,
    font: Res<DefaultFont>,
    mut evw_close_custom_menus: MessageWriter<CloseMenuMessage>,
) {
    if q_added_death.is_empty() {
        return;
    }

    for (ent, open_menu, mut visibility, mut node) in q_open_menus.iter_mut() {
        match open_menu.close_method() {
            CloseMethod::Disabled => continue,
            CloseMethod::Despawn => {
                commands.entity(ent).insert(NeedsDespawned);
            }
            CloseMethod::Display => {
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

    commands
        .spawn((
            OpenMenu::with_close_method(0, CloseMethod::Disabled),
            ShowCursor,
            Name::new("Death Ui"),
            DeathUi,
            // Tinted red so it's obvious something went wrong
            backdrop(Color::srgba(0.157, 0.024, 0.031, 0.62)),
            GlobalZIndex(1),
        ))
        .with_children(|p| {
            let (node, bg, _) = panel(460.0);
            p.spawn((
                Node {
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(28.0),
                    padding: UiRect::new(Val::Px(32.0), Val::Px(32.0), Val::Px(36.0), Val::Px(32.0)),
                    ..node
                },
                bg,
                BorderColor::all(NEGATIVE_COLOR),
            ))
            .with_children(|p| {
                p.spawn((Text::new("You Died"), text_font(&font, 56.0), TextColor(PANEL_TEXT)));

                p.spawn(Node {
                    width: Val::Percent(100.0),
                    column_gap: Val::Px(10.0),
                    ..Default::default()
                })
                .with_children(|p| {
                    let (btn, node) = menu_button(&font, "Quit", ButtonStyles::muted());
                    p.spawn((
                        btn,
                        Node {
                            flex_grow: 1.0,
                            flex_basis: Val::Px(0.0),
                            ..node
                        },
                    ))
                    .observe(title_screen_clicked);

                    let (btn, node) = menu_button(&font, "Respawn", ButtonStyles::primary());
                    p.spawn((
                        btn,
                        Node {
                            flex_grow: 2.0,
                            flex_basis: Val::Px(0.0),
                            ..node
                        },
                    ))
                    .observe(respawn_clicked);
                });
            });
        });
}

fn on_not_dead(
    mut commands: Commands,
    q_respawn_ui: Query<Entity, With<DeathUi>>,
    mut removed_components: RemovedComponents<Dead>,
    q_local_player: Query<(), With<LocalPlayer>>,
) {
    for c in removed_components.read() {
        if q_local_player.contains(c)
            && let Ok(ent) = q_respawn_ui.single()
        {
            commands.entity(ent).insert(NeedsDespawned);
        }
    }
}

fn on_respawn(
    mut commands: Commands,
    mut evr_respawn: MessageReader<RespawnMessage>,
    mut q_local_player: Query<(Entity, &mut Location, &mut Transform), With<LocalPlayer>>,
) {
    for ev in evr_respawn.read() {
        let Ok((entity, mut loc, mut trans)) = q_local_player.single_mut() else {
            continue;
        };

        *loc = ev.location;
        trans.rotation = ev.rotation;

        // not removing parent in place, since we're setting the transform's rotation aboslutely
        commands.entity(entity).remove::<ChildOf>().insert(SetPosition::Transform);
    }
}

fn respawn_clicked(_trigger: On<ButtonEvent>, mut nevw_respawn: NettyMessageWriter<RequestRespawnMessage>) {
    info!("Respawn!");
    nevw_respawn.write_default();
}

fn title_screen_clicked(_trigger: On<ButtonEvent>, mut client: ResMut<RenetClient>) {
    client.disconnect();
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, (display_death_ui.before(UiSystemSet::PreDoUi), on_not_dead).chain())
        .add_systems(FixedUpdate, on_respawn.in_set(FixedUpdateSet::Main));
}
