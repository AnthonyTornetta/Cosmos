use bevy::picking::hover::PickingInteraction;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*};
use cosmos_core::{
    settings::{WorldGamemode, WorldSettings},
    state::GameState,
};
use derive_more::{Display, Error};
use walkdir::WalkDir;

use crate::{
    netty::connect::ConnectToConfig,
    ui::{
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            checkbox::{Checkbox, checkbox},
            modal::confirm_modal::{ConfirmModal, ConfirmModalComplete, TextModalButtons},
            panel::{menu_button, panel, panel_header_with_close, text_font},
            scrollable_container::ScrollBox,
            text_input::{InputValue, PlaceholderText, TextInput},
        },
        constants::{
            CONTROL_RADIUS, NEGATIVE_COLOR, PANEL_ACCENT, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW,
            PANEL_ROW_HOVER, PANEL_SELECTED, PANEL_TEXT, SECTION_RADIUS,
        },
        font::DefaultFont,
        main_menu::{MainMenuRootUiNode, MainMenuSubState, MainMenuSystemSet, in_main_menu_state},
        reactivity::{BindValue, BindValues, ReactableFields, ReactableValue, add_reactable_type},
    },
};

// FLAGS

#[derive(Component)]
struct CreativeWorld;

#[derive(Component)]
struct PeacefulWorld;

#[derive(Component)]
struct Asteroids;

#[derive(Component)]
struct Planets;

#[derive(Component)]
struct Merchants;

// END FLAGS

#[derive(Debug, Clone, Component, PartialEq, Eq, Default)]
struct WorldNameText(String);
impl ReactableValue for WorldNameText {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.to_owned();
    }
}

#[derive(Debug, Clone, Component, PartialEq, Eq, Default)]
struct SeedText(String);
impl ReactableValue for SeedText {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.to_owned();
    }
}

#[derive(Debug, Clone, Component, PartialEq, Eq, Default, Reflect)]
struct WorldNameErrorMessage(String);

impl ReactableValue for WorldNameErrorMessage {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.to_owned();
    }
}

#[derive(Component)]
/// The root of the singleplayer menu
struct SingleplayerMenu;

#[derive(Component, Debug, Clone, PartialEq, Eq, Default)]
/// The world that will be played or deleted
struct SelectedWorld(Option<String>);

#[derive(Component, Debug)]
struct WorldRow(String);

#[derive(Component)]
/// The play + delete buttons, hidden when no world is selected
struct WorldActions;

#[derive(Component)]
struct PlayButtonText;

fn create_singleplayer_screen(mut commands: Commands, q_ui_root: Query<Entity, With<MainMenuRootUiNode>>, font: Res<DefaultFont>) {
    let Ok(main_menu_root) = q_ui_root.single() else {
        warn!("No main menu UI root.");
        return;
    };

    commands.entity(main_menu_root).with_children(|p| {
        create_menu(p, &font);
    });
}

fn label(font: &DefaultFont, text: &str) -> impl Bundle {
    (Text::new(text), text_font(font, 16.0), TextColor(PANEL_MUTED_TEXT))
}

fn text_field(font: &DefaultFont) -> impl Bundle {
    (
        text_font(font, 19.0),
        TextColor(PANEL_TEXT),
        BackgroundColor(PANEL_INSET_BACKGROUND),
        BorderColor::all(PANEL_DIVIDER),
        Node {
            width: Val::Percent(100.0),
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
    )
}

fn create_menu(p: &mut RelatedSpawnerCommands<ChildOf>, font: &DefaultFont) {
    let mut existing_worlds = WalkDir::new("./worlds/")
        .max_depth(1)
        .into_iter()
        .flatten()
        .skip(1) // The first is always the root "worlds" folder
        .filter(|x| x.file_type().is_dir())
        .map(|x| x.file_name().to_string_lossy().to_string())
        .collect::<Vec<_>>();
    existing_worlds.sort_by_key(|w| w.to_lowercase());

    let (node, bg, border) = panel(1100.0);
    let mut ecmds = p.spawn((
        Name::new("Singleplayer Menu"),
        SingleplayerMenu,
        Node {
            height: Val::Px(700.0),
            ..node
        },
        bg,
        border,
        SelectedWorld(existing_worlds.first().cloned()),
        WorldNameErrorMessage::default(),
        WorldNameText("".into()),
        SeedText("".into()),
    ));
    let ui_ent = ecmds.id();

    ecmds.with_children(|p| {
        panel_header_with_close(p, font, "Select World", |_: On<ButtonEvent>, mut mms: ResMut<MainMenuSubState>| {
            *mms = MainMenuSubState::TitleScreen
        });

        p.spawn(Node {
            flex_grow: 1.0,
            min_height: Val::Px(0.0),
            column_gap: Val::Px(24.0),
            padding: UiRect::all(Val::Px(24.0)),
            ..Default::default()
        })
        .with_children(|p| {
            // World list
            p.spawn((
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(8.0)),
                    border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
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
                        if existing_worlds.is_empty() {
                            p.spawn((
                                Text::new("You don't have any worlds yet."),
                                text_font(font, 20.0),
                                TextColor(PANEL_MUTED_TEXT),
                                Node {
                                    margin: UiRect::all(Val::Px(16.0)),
                                    ..Default::default()
                                },
                            ));
                        }

                        for world in existing_worlds.iter() {
                            p.spawn((
                                Name::new(format!("World ({world})")),
                                WorldRow(world.clone()),
                                CosmosButton::default(),
                                BackgroundColor(PANEL_ROW),
                                BorderColor::all(Color::NONE),
                                Node {
                                    padding: UiRect::axes(Val::Px(16.0), Val::Px(16.0)),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                    ..Default::default()
                                },
                            ))
                            .observe(on_click_world_row)
                            .with_children(|p| {
                                p.spawn((
                                    Text::new(world.replace("_", " ")),
                                    text_font(font, 21.0),
                                    TextColor(PANEL_TEXT),
                                    Pickable::IGNORE,
                                ));
                            });
                        }
                    });
                });

                p.spawn((
                    WorldActions,
                    Node {
                        column_gap: Val::Px(10.0),
                        padding: UiRect::all(Val::Px(8.0)),
                        flex_shrink: 0.0,
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    let (btn, node) = menu_button(font, "Delete", ButtonStyles::subtle_danger());
                    p.spawn((
                        btn,
                        Node {
                            width: Val::Px(150.0),
                            height: Val::Px(56.0),
                            ..node
                        },
                    ))
                    .observe(on_delete_world);

                    p.spawn((
                        CosmosButton {
                            button_styles: Some(ButtonStyles::primary()),
                            ..Default::default()
                        },
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(56.0),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            ..Default::default()
                        },
                    ))
                    .observe(on_play_world)
                    .with_children(|p| {
                        p.spawn((
                            PlayButtonText,
                            Text::new(""),
                            text_font(font, 24.0),
                            TextColor(PANEL_TEXT),
                            Pickable::IGNORE,
                        ));
                    });
                });
            });

            // Create world
            p.spawn((
                Name::new("Create World"),
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    width: Val::Px(380.0),
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    padding: UiRect::all(Val::Px(22.0)),
                    border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new("Create World"),
                    text_font(font, 24.0),
                    TextColor(PANEL_TEXT),
                    Node {
                        margin: UiRect::bottom(Val::Px(8.0)),
                        ..Default::default()
                    },
                ));

                p.spawn(label(font, "World Name"));
                p.spawn((
                    BindValues::<WorldNameText>::new(vec![BindValue::new(ui_ent, ReactableFields::Value)]),
                    PlaceholderText::from("World Name"),
                    TextInput::default(),
                    InputValue::new(""),
                    text_field(font),
                ));

                p.spawn((
                    BindValues::<WorldNameErrorMessage>::new(vec![
                        BindValue::new(ui_ent, ReactableFields::Text { section: 0 }),
                        BindValue::new(
                            ui_ent,
                            ReactableFields::Visibility {
                                hidden_value: "".into(),
                                visibile_value: Display::Flex,
                            },
                        ),
                    ]),
                    Text::new(""),
                    text_font(font, 15.0),
                    TextColor(NEGATIVE_COLOR),
                ));

                p.spawn((
                    label(font, "Seed"),
                    Node {
                        margin: UiRect::top(Val::Px(6.0)),
                        ..Default::default()
                    },
                ));
                p.spawn((
                    BindValues::<SeedText>::new(vec![BindValue::new(ui_ent, ReactableFields::Value)]),
                    PlaceholderText::from("Random"),
                    TextInput::default(),
                    InputValue::new(""),
                    text_field(font),
                ));

                p.spawn((
                    label(font, "World Settings"),
                    Node {
                        margin: UiRect::top(Val::Px(6.0)),
                        ..Default::default()
                    },
                ));

                fn world_setting<T: Component>(
                    p: &mut RelatedSpawnerCommands<'_, ChildOf>,
                    font: &DefaultFont,
                    text: &str,
                    comp: T,
                    cb: Checkbox,
                ) {
                    p.spawn(Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        ..Default::default()
                    })
                    .with_children(|p| {
                        p.spawn((comp, checkbox(cb)));
                        p.spawn((Text::new(text), text_font(font, 18.0), TextColor(PANEL_TEXT)));
                    });
                }

                world_setting(p, font, "Creative", CreativeWorld, Checkbox::Disabled);
                world_setting(p, font, "Peaceful", PeacefulWorld, Checkbox::Disabled);
                world_setting(p, font, "Planets", Planets, Checkbox::Enabled);
                world_setting(p, font, "Asteroids", Asteroids, Checkbox::Enabled);
                world_setting(p, font, "Merchants", Merchants, Checkbox::Enabled);

                p.spawn(Node {
                    flex_grow: 1.0,
                    ..Default::default()
                });

                let (btn, node) = menu_button(font, "Create", ButtonStyles::subtle());
                p.spawn((
                    btn,
                    Node {
                        height: Val::Px(52.0),
                        ..node
                    },
                ))
                .observe(on_create_world);
            });
        });
    });
}

fn on_click_world_row(ev: On<ButtonEvent>, q_row: Query<&WorldRow>, mut q_selected: Query<&mut SelectedWorld>) {
    let Ok(row) = q_row.get(ev.0) else {
        return;
    };

    for mut selected in q_selected.iter_mut() {
        selected.set_if_neq(SelectedWorld(Some(row.0.clone())));
    }
}

fn on_play_world(_: On<ButtonEvent>, q_selected: Query<&SelectedWorld>, commands: Commands, state: ResMut<NextState<GameState>>) {
    let Some(world) = q_selected.single().ok().and_then(|x| x.0.as_ref()) else {
        return;
    };

    let port = start_server_for_world(world, WorldStart::Load).expect("Couldn't start existing world?");
    trigger_connection(port, state, commands);
}

fn on_delete_world(_: On<ButtonEvent>, q_selected: Query<&SelectedWorld>, mut commands: Commands) {
    let Some(world) = q_selected.single().ok().and_then(|x| x.0.clone()) else {
        return;
    };

    let prompt = format!("Are you sure you want to delete {}?", world.replace("_", " "));
    commands
        .spawn(ConfirmModal {
            prompt,
            buttons: TextModalButtons::YesNo,
        })
        .observe(move |e: On<ConfirmModalComplete>, mut mms: ResMut<MainMenuSubState>| {
            if !e.confirmed {
                return;
            }

            if let Err(e) = trash::delete(format!("worlds/{world}")) {
                error!("Error deleting world {world} - {e:?}");
            }

            // Rebuilds the menu, so the deleted world is gone
            mms.set_changed();
        });
}

#[allow(clippy::too_many_arguments)]
fn on_create_world(
    _: On<ButtonEvent>,
    state: ResMut<NextState<GameState>>,
    commands: Commands,
    mut q_error_message: Query<&mut WorldNameErrorMessage>,
    q_seed_text: Query<&SeedText>,
    q_world_name_text: Query<&WorldNameText>,
    q_creative: Query<&Checkbox, With<CreativeWorld>>,
    q_peaceful: Query<&Checkbox, With<PeacefulWorld>>,
    q_planets: Query<&Checkbox, With<Planets>>,
    q_merchants: Query<&Checkbox, With<Merchants>>,
    q_asteroids: Query<&Checkbox, With<Asteroids>>,
) {
    let seed = q_seed_text.single().cloned().unwrap_or_default();
    let world_name = q_world_name_text.single().cloned().unwrap_or_default();

    let settings = WorldCreateSettings {
        settings: WorldSettings {
            gamemode: if q_creative.single().unwrap().get() {
                WorldGamemode::Creative
            } else {
                WorldGamemode::Survival
            },
            asteroids: q_asteroids.single().unwrap().get(),
            planets: q_planets.single().unwrap().get(),
            peaceful: q_peaceful.single().unwrap().get(),
            merchant_ships: q_merchants.single().unwrap().get(),
            storyteller: Default::default(),
        },
        seed: if seed.0.is_empty() { None } else { Some(seed.0.as_str()) },
    };

    match start_server_for_world(&world_name.0, WorldStart::Create(settings)) {
        Err(e) => {
            for mut msg in q_error_message.iter_mut() {
                msg.0 = match e {
                    WorldStartError::EmptyWorldName => "World name cannot be empty".to_string(),
                    WorldStartError::WorldNameTooLong => "World name cannot exceed 40 characters".to_string(),
                    WorldStartError::InvalidName(c) => format!("World name cannot contain '{c}'"),
                    WorldStartError::CouldNotFindPort => "Error starting server (port error). Please try again".into(),
                    WorldStartError::MissingServerExecutable => {
                        "Could not find server executable file. Please verify your installation".into()
                    }
                    WorldStartError::AlreadyExists => "A world with this name already exists".into(),
                    WorldStartError::Misc => "Something unexpected happened. Please check logs".into(),
                };
            }
            error!("{e:?}");
        }
        Ok(port) => {
            trigger_connection(port, state, commands);
        }
    }
}

/// Shows the selected world, and what the play button will do
fn update_selected_world(
    q_selected: Query<&SelectedWorld, Changed<SelectedWorld>>,
    mut q_actions: Query<&mut Node, With<WorldActions>>,
    mut q_play_text: Query<&mut Text, With<PlayButtonText>>,
) {
    let Ok(selected) = q_selected.single() else {
        return;
    };

    for mut node in q_actions.iter_mut() {
        node.display = if selected.0.is_some() { Display::Flex } else { Display::None };
    }

    if let Some(world) = &selected.0 {
        for mut text in q_play_text.iter_mut() {
            text.0 = format!("Play {}", world.replace("_", " "));
        }
    }
}

fn style_world_rows(
    q_selected: Query<&SelectedWorld>,
    mut q_rows: Query<(&WorldRow, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor)>,
) {
    let Ok(selected) = q_selected.single() else {
        return;
    };

    for (row, interaction, mut bg, mut border) in q_rows.iter_mut() {
        let hovered = interaction.is_some_and(|i| *i != PickingInteraction::None);

        let (bg_color, border_color) = if selected.0.as_ref() == Some(&row.0) {
            (PANEL_SELECTED, PANEL_ACCENT)
        } else if hovered {
            (PANEL_ROW_HOVER, Color::NONE)
        } else {
            (PANEL_ROW, Color::NONE)
        };

        bg.set_if_neq(BackgroundColor(bg_color));
        border.set_if_neq(BorderColor::all(border_color));
    }
}

#[derive(Debug, Error, Display)]
enum WorldStartError {
    Misc,
    EmptyWorldName,
    WorldNameTooLong,
    InvalidName(#[error(not(source))] char),
    MissingServerExecutable,
    CouldNotFindPort,
    AlreadyExists,
}

fn find_invalid_char(s: &str) -> Option<char> {
    s.chars().find(|&c| !c.is_alphanumeric() && c != '-' && c != '_')
}

struct WorldCreateSettings<'a> {
    settings: WorldSettings,
    seed: Option<&'a str>,
}

enum WorldStart<'a> {
    Create(WorldCreateSettings<'a>),
    Load,
}

fn start_server_for_world(world_name: &str, world_start: WorldStart<'_>) -> Result<u16, WorldStartError> {
    let world_name = world_name.replace(" ", "_");

    if world_name.is_empty() {
        return Err(WorldStartError::EmptyWorldName);
    }

    if world_name.len() > 40 {
        return Err(WorldStartError::WorldNameTooLong);
    }

    if let Some(c) = find_invalid_char(&world_name) {
        return Err(WorldStartError::InvalidName(c));
    }

    // find server bin
    use std::process::{Command, Stdio};

    // Determine the correct executable name.
    let server_executable = if cfg!(target_os = "windows") {
        "cosmos_server.exe"
    } else {
        "cosmos_server"
    };

    let working_dir = env::current_dir().unwrap();

    let mut server_path = working_dir.clone();
    server_path.pop();
    server_path.push("cosmos_server/");
    server_path.push(server_executable);

    if !server_path.exists() {
        info!("Could not find server at {server_path:?}");
        // Also check for build files
        #[cfg(debug_assertions)]
        {
            server_path = working_dir.clone();
            server_path.pop();
            server_path.push("target/debug");
        }
        #[cfg(not(debug_assertions))]
        {
            server_path = working_dir.clone();
            server_path.pop();
            server_path.push("target/release");
            info!("{server_path:?}");
        }
        server_path.push(server_executable);
        info!("{server_path:?}");
    }

    if !server_path.exists() {
        error!("{server_path:?}");
        return Err(WorldStartError::MissingServerExecutable);
    }

    info!("Server path: {server_path:?}");
    let mut cmd = Command::new(server_path);
    let mut dir = working_dir.clone();
    dir.pop();
    dir.push("cosmos_server/");
    info!("Server working dir: {dir:?}");
    cmd.current_dir(dir);

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::inherit());

    let mut world_path = env::current_dir().unwrap();
    world_path.push("worlds/");
    world_path.push(world_name);

    cmd.arg("--world").arg(world_path.to_str().unwrap()).arg("--local");

    match world_start {
        WorldStart::Create(settings) => {
            if fs::exists(&world_path).unwrap_or(true) {
                return Err(WorldStartError::AlreadyExists);
            }

            if let Some(seed) = settings.seed {
                cmd.arg("--seed").arg(seed);
            }

            let world_settings = settings.settings;

            if let Err(e) = fs::create_dir_all(&world_path) {
                error!("{e:?}");
                return Err(WorldStartError::Misc);
            }

            if let Err(e) = fs::write(
                format!("{}/world_settings.toml", world_path.to_str().unwrap()),
                toml::to_string_pretty(&world_settings).unwrap(),
            ) {
                error!("{e:?}");
                return Err(WorldStartError::Misc);
            }
        }
        WorldStart::Load => {}
    }

    let mut child = match cmd.spawn() {
        Err(e) => {
            error!("{e:?}");
            return Err(WorldStartError::MissingServerExecutable);
        }
        Ok(c) => {
            info!("Starting server - pid = {}", c.id());
            c
        }
    };

    let child_stdout = child.stdout.take().expect("Failed to open stdin");
    let child_stderr = child.stderr.take().expect("Failed to open stdin");

    let port_mutex: Arc<Mutex<Option<u16>>> = Arc::new(Mutex::new(None));

    std::thread::spawn(move || {
        for line in BufReader::new(child_stderr).lines() {
            let Ok(line) = line else {
                break;
            };

            println!("<server> {line}");
        }
    });

    let moved_mutex = port_mutex.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(child_stdout).lines() {
            let Ok(line) = line else {
                break;
            };

            println!("<server> {line}");

            if line.contains("Port: ") {
                let mut splt = line.split("Port: ");
                splt.next();
                let port = splt.next().expect("Checked about").trim();
                match port.parse::<u16>() {
                    Err(e) => {
                        error!("Bad port message from server! {e:?}");
                    }
                    Ok(p) => {
                        *moved_mutex.lock().unwrap() = Some(p);
                    }
                }
            }
        }
    });

    // ~2sec of waiting
    const MAX_TRIED: u32 = 200;
    let mut count = 0;
    info!("Waiting on port from server...");
    while port_mutex.lock().unwrap().is_none() {
        count += 1;
        std::thread::sleep(Duration::from_millis(10));

        if count >= MAX_TRIED {
            break;
        }
    }

    if let Some(port) = *port_mutex.lock().unwrap() {
        info!("Got port {port}");
        Ok(port)
    } else {
        info!("Timed out waiting for port -- killing server.");
        let _ = child.kill();
        Err(WorldStartError::CouldNotFindPort)
    }
}

fn trigger_connection(port: u16, mut state: ResMut<NextState<GameState>>, mut commands: Commands) {
    let con_str = format!("127.0.0.1:{port}");

    let host_cfg = con_str.parse::<SocketAddr>().map(ConnectToConfig::Ip).unwrap();

    info!("Successful parsing of host! Starting connection process for {host_cfg:?}");

    commands.insert_resource(host_cfg);
    state.set(GameState::Connecting);
}

pub(super) fn register(app: &mut App) {
    add_reactable_type::<WorldNameErrorMessage>(app);
    add_reactable_type::<WorldNameText>(app);
    add_reactable_type::<SeedText>(app);

    app.add_systems(
        Update,
        create_singleplayer_screen
            .run_if(in_main_menu_state(MainMenuSubState::Singleplayer))
            .run_if(resource_exists_and_changed::<MainMenuSubState>)
            .in_set(MainMenuSystemSet::InitializeMenu),
    )
    .add_systems(
        Update,
        (update_selected_world, style_world_rows)
            .run_if(in_main_menu_state(MainMenuSubState::Singleplayer))
            .in_set(MainMenuSystemSet::UpdateMenu),
    );
}
