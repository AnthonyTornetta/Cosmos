use std::{
    fs,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*, time::common_conditions::on_real_timer};
use bevy_renet::steam::steamworks::{GameServerItem, ServerListCallbacks, ServerListRequest, ServerResponse, SteamId};
use cosmos_core::state::GameState;
use serde::{Deserialize, Serialize};

use crate::{
    netty::{connect::ConnectToConfig, steam::User},
    ui::{
        components::{
            button::{ButtonEvent, ButtonStyles},
            modal::{
                Modal,
                text_modal::{TextModal, TextModalButtons, TextModalComplete},
            },
            panel::{menu_button, panel, panel_header_with_close, text_font},
            scrollable_container::ScrollBox,
        },
        constants::{CONTROL_RADIUS, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW, PANEL_TEXT, SECTION_RADIUS},
        font::DefaultFont,
        main_menu::{MainMenuRootUiNode, MainMenuSubState, MainMenuSystemSet, in_main_menu_state},
        reactivity::{ReactableValue, add_reactable_type},
    },
};

#[derive(Debug, Clone, Component, PartialEq, Eq)]
struct ConnectionString(String);

impl ReactableValue for ConnectionString {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.to_owned();
    }
}

fn create_multiplayer_screen(
    mut commands: Commands,
    q_ui_root: Query<Entity, With<MainMenuRootUiNode>>,
    font: Res<DefaultFont>,
    client: Res<User>,
) {
    info!("creating multiplayer screen!@");
    let Ok(main_menu_root) = q_ui_root.single() else {
        warn!("No main menu UI root.");
        return;
    };

    commands.entity(main_menu_root).with_children(|p| {
        create_menu(p, &font, &client);
    });
}

enum ServerList {
    None,
    Some(Vec<GameServerItem>),
}

impl ServerList {
    fn add(&mut self, info: GameServerItem) {
        match self {
            Self::None => {
                *self = Self::Some(vec![info]);
            }
            Self::Some(v) => {
                v.push(info);
            }
        }
    }

    fn done(&mut self) {
        match self {
            Self::Some(v) => {
                if v.is_empty() {
                    *self = Self::None;
                }
            }
            Self::None => {}
        }
    }
}

#[derive(Component)]
struct Req(Arc<Mutex<ServerList>>);
const MULTIPLAYER_CONFIG: &str = ".multiplayer_menu_data.json";

#[derive(Default, Serialize, Deserialize, Clone)]
struct MultiplayerMenuData {
    last_connected_string: String,
}

impl MultiplayerMenuData {
    pub fn load() -> Self {
        fs::read(MULTIPLAYER_CONFIG)
            .ok()
            .and_then(|d| serde_json::from_slice::<MultiplayerMenuData>(&d).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = fs::write(MULTIPLAYER_CONFIG, serde_json::to_string_pretty(self).unwrap());
    }
}

fn create_menu(p: &mut RelatedSpawnerCommands<ChildOf>, default_font: &DefaultFont, client: &User) {
    let lan = Arc::new(Mutex::new(ServerList::Some(vec![])));
    let internet = Arc::new(Mutex::new(ServerList::Some(vec![])));

    let inner_list = lan.clone();
    let inner_list_err = lan.clone();
    let inner_list_refresh_done = lan.clone();
    client.client().matchmaking_servers().lan_server_list(
        client.client().utils().app_id(),
        ServerListCallbacks::new(
            Box::new(move |req: Arc<Mutex<ServerListRequest>>, server: i32| {
                let req = req.lock().unwrap();
                let Ok(details) = req.get_server_details(server) else {
                    error!("Bad details!");
                    return;
                };

                info!(
                    "[LAN] {} - {} ({}/{})",
                    details.server_name, details.game_description, details.players, details.max_players
                );

                inner_list.lock().unwrap().add(details);
            }),
            Box::new(move |_: Arc<Mutex<ServerListRequest>>, _: i32| {
                // let req = req.lock().unwrap();
                // let details = req.get_server_details(num);
                inner_list_err.lock().unwrap().done();
            }),
            Box::new(move |_: Arc<Mutex<ServerListRequest>>, server_res: ServerResponse| {
                info!("{server_res:?}");
                inner_list_refresh_done.lock().unwrap().done();
            }),
        ),
    );

    let inner_list = internet.clone();
    let inner_list_err = internet.clone();
    let inner_list_refresh_done = internet.clone();
    // Box<(dyn std::ops::Fn(std::sync::Arc<std::sync::Mutex<ServerListRequest>>, i32)
    client
        .client()
        .matchmaking_servers()
        .internet_server_list(
            client.client().utils().app_id(),
            &Default::default(),
            ServerListCallbacks::new(
                Box::new(move |req: Arc<Mutex<ServerListRequest>>, server: i32| {
                    let req = req.lock().unwrap();
                    let Ok(details) = req.get_server_details(server) else {
                        error!("Bad details!");
                        return;
                    };

                    info!(
                        "{} - {} ({}/{})",
                        details.server_name, details.game_description, details.players, details.max_players
                    );

                    inner_list.lock().unwrap().add(details);
                }),
                Box::new(move |_: Arc<Mutex<ServerListRequest>>, _: i32| {
                    // let req = req.lock().unwrap();
                    // let details = req.get_server_details(num);
                    inner_list_err.lock().unwrap().done();
                }),
                Box::new(move |_: Arc<Mutex<ServerListRequest>>, server_res: ServerResponse| {
                    info!("{server_res:?}");
                    inner_list_refresh_done.lock().unwrap().done();
                }),
            ),
        )
        .ok();

    let (node, bg, border) = panel(1100.0);
    p.spawn((
        Name::new("Multiplayer Menu"),
        Node {
            height: Val::Px(700.0),
            ..node
        },
        bg,
        border,
    ))
    .with_children(|p| {
        panel_header_with_close(
            p,
            default_font,
            "Multiplayer",
            |_: On<ButtonEvent>, mut mms: ResMut<MainMenuSubState>| *mms = MainMenuSubState::TitleScreen,
        );

        p.spawn(Node {
            flex_grow: 1.0,
            min_height: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(16.0),
            padding: UiRect::all(Val::Px(24.0)),
            ..Default::default()
        })
        .with_children(|p| {
            p.spawn((
                Name::new("Server List"),
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(8.0)),
                    border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                p.spawn(Node {
                    padding: UiRect::new(Val::Px(16.0), Val::Px(24.0 + SERVER_JOIN_WIDTH), Val::Px(6.0), Val::Px(8.0)),
                    justify_content: JustifyContent::SpaceBetween,
                    ..Default::default()
                })
                .with_children(|p| {
                    p.spawn((Text::new("Server"), text_font(default_font, 16.0), TextColor(PANEL_MUTED_TEXT)));
                    p.spawn((Text::new("Players"), text_font(default_font, 16.0), TextColor(PANEL_MUTED_TEXT)));
                });

                p.spawn((
                    ScrollBox::default(),
                    Node {
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    p.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        padding: UiRect::right(Val::Px(8.0)),
                        ..Default::default()
                    })
                    .with_children(|p| {
                        // Only server rows can be children of these, since their children are
                        // compared to the number of servers found.
                        for list in [lan, internet] {
                            p.spawn((
                                Req(list),
                                Node {
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(4.0),
                                    ..Default::default()
                                },
                            ));
                        }
                    });
                });
            });

            p.spawn(Node {
                justify_content: JustifyContent::FlexEnd,
                flex_shrink: 0.0,
                ..Default::default()
            })
            .with_children(|p| {
                let (btn, node) = menu_button(default_font, "Direct Connect", ButtonStyles::subtle());
                p.spawn((
                    Name::new("Direct Connect"),
                    btn,
                    Node {
                        width: Val::Px(240.0),
                        height: Val::Px(52.0),
                        ..node
                    },
                ))
                .observe(|_: On<ButtonEvent>, mut commands: Commands| {
                    let multiplayer_data = MultiplayerMenuData::load();

                    commands
                        .spawn((
                            Modal {
                                title: "Direct Connect".into(),
                            },
                            TextModal {
                                prompt: "Server IP or Steam ID".into(),
                                buttons: TextModalButtons::OkCancel,
                                starting_value: multiplayer_data.last_connected_string,
                                ..Default::default()
                            },
                            Name::new("Direct Connect Modal"),
                        ))
                        .observe(trigger_connection);
                });
            });
        });
    });
}

/// Width of the join button on each server row
const SERVER_JOIN_WIDTH: f32 = 100.0;

fn trigger_connection(on_complete: On<TextModalComplete>, mut state: ResMut<NextState<GameState>>, mut commands: Commands) {
    let mut data = MultiplayerMenuData::load();
    data.last_connected_string = on_complete.text.clone();
    data.save();

    let con_str = on_complete.text.replace("localhost", "127.0.0.1");
    let con_str = con_str.trim();

    info!("Trying to connect to {con_str}");

    let host_cfg = if con_str.is_empty() {
        ConnectToConfig::Ip("127.0.0.1:1337".parse().unwrap())
    } else if let Ok(hc) = con_str.parse::<u64>().map(|s_id| ConnectToConfig::SteamId(SteamId::from_raw(s_id))) {
        hc
    } else {
        let mut con_str = con_str.to_owned();
        if !con_str.contains(":") {
            con_str.push_str(":1337");
        }
        if let Ok(hc) = con_str.parse::<SocketAddr>().map(ConnectToConfig::Ip) {
            hc
        } else {
            let message = "Must be steam id or ip address";
            // em.0 = message.into();
            info!("{}", message);
            return;
        }
    };

    info!("Successful parsing of host! Starting connection process for {host_cfg:?}");

    commands.insert_resource(host_cfg);
    state.set(GameState::Connecting);
}

#[derive(Component)]
struct GameInfo {
    players: u32,
}

fn update_list_requests(q_reqs: Query<(Entity, &Req, Option<&Children>)>, mut commands: Commands, default_font: Res<DefaultFont>) {
    for (ent, req, children) in q_reqs.iter() {
        let list = req.0.lock().unwrap();
        match &*list {
            ServerList::None => {
                continue;
            }
            ServerList::Some(items) => {
                let len = items.len();
                let existing_len = if let Some(children) = children { children.len() } else { 0 };

                if existing_len == len {
                    continue;
                }

                commands.entity(ent).with_children(|p| {
                    for entry in items.iter().skip(existing_len) {
                        p.spawn((
                            BackgroundColor(PANEL_ROW),
                            Node {
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(16.0),
                                padding: UiRect::new(Val::Px(16.0), Val::Px(8.0), Val::Px(8.0), Val::Px(8.0)),
                                border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                ..Default::default()
                            },
                            GameInfo {
                                players: entry.players.max(0) as u32,
                            },
                        ))
                        .with_children(|p| {
                            let port = entry.connection_port;
                            let address = entry.addr;

                            p.spawn((
                                Text::new(&entry.server_name),
                                text_font(&default_font, 21.0),
                                TextColor(PANEL_TEXT),
                                Node {
                                    flex_grow: 1.0,
                                    min_width: Val::Px(0.0),
                                    ..Default::default()
                                },
                            ));

                            p.spawn((
                                Text::new(format!("{} / {}", entry.players, entry.max_players)),
                                text_font(&default_font, 19.0),
                                TextColor(PANEL_MUTED_TEXT),
                            ));

                            let (btn, node) = menu_button(&default_font, "Join", ButtonStyles::subtle());
                            p.spawn((
                                btn,
                                Node {
                                    width: Val::Px(SERVER_JOIN_WIDTH),
                                    height: Val::Px(44.0),
                                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                    ..node
                                },
                            ))
                            .observe(
                                move |_: On<ButtonEvent>, mut commands: Commands, mut state: ResMut<NextState<GameState>>| {
                                    let socket_addr = SocketAddr::new(IpAddr::V4(address), port);
                                    let host_cfg = ConnectToConfig::Ip(socket_addr);

                                    info!("Successful parsing of host! Starting connection process for {host_cfg:?}");

                                    commands.insert_resource(host_cfg);
                                    state.set(GameState::Connecting);
                                },
                            );
                        });
                    }
                });
            }
        }
    }
}

fn sort_list(mut q_reqs: Query<&mut Children, With<Req>>, q_game_info: Query<&GameInfo>) {
    for mut children in q_reqs.iter_mut() {
        children.sort_by_cached_key(|x| u32::MAX - q_game_info.get(*x).expect("Missing game info ;(").players);
    }
}

pub(super) fn register(app: &mut App) {
    add_reactable_type::<ConnectionString>(app);

    app.add_systems(
        Update,
        create_multiplayer_screen
            .run_if(in_main_menu_state(MainMenuSubState::Multiplayer))
            .run_if(resource_exists_and_changed::<MainMenuSubState>)
            .in_set(MainMenuSystemSet::InitializeMenu),
    )
    .add_systems(
        Update,
        (update_list_requests, sort_list)
            .chain()
            .run_if(on_real_timer(Duration::from_millis(500))),
    );
}
