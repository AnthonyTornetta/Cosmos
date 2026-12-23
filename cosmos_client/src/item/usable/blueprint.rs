use std::fs;

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task},
};
use cosmos_core::{
    ecs::sets::FixedUpdateSet,
    entities::player::creative::Creative,
    inventory::{Inventory, held_item_slot::HeldItemSlot},
    item::{
        Item,
        usable::{
            UseHeldItemMessage,
            blueprint::{
                BlueprintItemData, ClearBlueprint, CopyBlueprint, DownloadBlueprint, DownloadBlueprintResponse, RequestLoadBlueprint,
                UploadBlueprint,
            },
        },
    },
    netty::{client::LocalPlayer, cosmos_encoder, sync::events::client_event::NettyMessageWriter},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::blueprint::Blueprint,
};
use futures_lite::future;
use rfd::AsyncFileDialog;

use crate::{
    interactions::block_interactions::LookingAt,
    ui::{
        OpenMenu,
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            window::GuiWindow,
        },
        constants::{CONTROL_RADIUS, PANEL_MUTED_TEXT, PANEL_TEXT},
        font::DefaultFont,
    },
};

fn text_font(font: &DefaultFont, size: f32) -> TextFont {
    TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

fn blueprint_window() -> (Name, GuiWindow, Node, OpenMenu) {
    (
        Name::new("Blueprint Window"),
        GuiWindow {
            title: "Blueprint".into(),
            body_styles: Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(14.0),
                padding: UiRect::all(Val::Px(22.0)),
                ..Default::default()
            },
            ..Default::default()
        },
        Node {
            margin: UiRect::all(Val::Auto),
            position_type: PositionType::Absolute,
            width: Val::Px(420.0),
            ..Default::default()
        },
        OpenMenu::new(0),
    )
}

fn blueprint_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    (
        CosmosButton {
            text: Some((text.into(), text_font(font, 20.0), TextColor(PANEL_TEXT))),
            button_styles: Some(styles),
            ..Default::default()
        },
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            height: Val::Px(48.0),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
    )
}

#[derive(Component)]
struct OpenedBp(BlueprintItemData);

fn on_use_blueprint(
    items: Res<Registry<Item>>,
    mut evr_use_item: MessageReader<UseHeldItemMessage>,
    q_player: Query<(&Inventory, &LookingAt, Has<Creative>), With<LocalPlayer>>,
    q_blueprint_data: Query<&BlueprintItemData>,
    mut commands: Commands,
    font: Res<DefaultFont>,
) {
    for ev in evr_use_item.read() {
        let Some(id) = ev.item else {
            continue;
        };

        let Some(bp_item) = items.from_id("cosmos:blueprint") else {
            continue;
        };

        if bp_item.id() != id {
            continue;
        };

        let Ok((inv, looking_at, creative)) = q_player.get(ev.player) else {
            continue;
        };

        if inv.itemstack_at(ev.held_slot).map(|x| x.item_id() != id).unwrap_or(false) {
            continue;
        }

        let Some(data) = inv.query_itemstack_data(ev.held_slot, &q_blueprint_data) else {
            if looking_at.looking_at_block.is_some() {
                // Server handles this
                continue;
            }

            commands.spawn(blueprint_window()).with_children(|p| {
                p.spawn((
                    Text::new("Right click a ship or station core to create a blueprint of it."),
                    text_font(&font, 20.0),
                    TextColor(PANEL_MUTED_TEXT),
                ));

                p.spawn(Node {
                    margin: UiRect::top(Val::Px(8.0)),
                    ..Default::default()
                })
                .with_children(|p| {
                    p.spawn(blueprint_button(&font, "Load from file", ButtonStyles::subtle()))
                        .observe(on_load);
                });
            });
            break;
        };

        commands.spawn(blueprint_window()).with_children(|p| {
            p.spawn((Text::new(data.name.clone()), text_font(&font, 26.0), TextColor(PANEL_TEXT)));

            p.spawn(Node {
                column_gap: Val::Px(10.0),
                margin: UiRect::top(Val::Px(8.0)),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn(blueprint_button(&font, "Copy", ButtonStyles::subtle())).observe(on_copy);
                p.spawn((OpenedBp(data.clone()), blueprint_button(&font, "Download", ButtonStyles::subtle())))
                    .observe(on_export);
            });

            if creative {
                p.spawn(Node::default()).with_children(|p| {
                    p.spawn(blueprint_button(&font, "Load", ButtonStyles::primary()))
                        .observe(load_clicked);
                });
            }

            p.spawn(Node::default()).with_children(|p| {
                p.spawn(blueprint_button(&font, "Clear", ButtonStyles::danger())).observe(on_clear);
            });
        });
        break;
    }
}

fn on_export(ev: On<ButtonEvent>, mut nevw_download_bp: NettyMessageWriter<DownloadBlueprint>, q_item_data: Query<&OpenedBp>) {
    let Ok(blueprint_data) = q_item_data.get(ev.0) else {
        return;
    };

    nevw_download_bp.write(DownloadBlueprint {
        blueprint_id: blueprint_data.0.blueprint_id,
        blueprint_type: blueprint_data.0.blueprint_type,
    });
}

#[derive(Resource)]
struct LoadTask(Task<Option<(u32, Vec<u8>)>>);

fn on_load(
    _trigger: On<ButtonEvent>,
    q_held_item: Query<&HeldItemSlot, With<LocalPlayer>>,
    mut commands: Commands,
    loading_already: Option<Res<LoadTask>>,
) {
    if loading_already.is_some() {
        return;
    }

    let Ok(held_item) = q_held_item.single() else {
        return;
    };

    let bp_slot = held_item.slot();

    let task = AsyncComputeTaskPool::get().spawn(async move {
        let _ = fs::create_dir_all("./blueprints");
        let cur_dir = std::env::current_dir().unwrap_or_default();
        let file = AsyncFileDialog::new()
            .add_filter("Blueprints", &["bp"])
            .set_directory(cur_dir.join("./blueprints/"))
            .set_title("Save Blueprint")
            .set_can_create_directories(true)
            .pick_file()
            .await;

        let handle = file?;
        fs::read(handle.path()).ok().map(|data| (bp_slot, data))
    });

    commands.insert_resource(LoadTask(task));

    // nevw_upload_bp.write(UploadBlueprint{
    //     name: "Blueprint".into(),
    //     data:
    //     blueprint_id: blueprint_data.0.blueprint_id,
    //     blueprint_type: blueprint_data.0.blueprint_type,
    // });
}

fn upload_selected_blueprint(
    mut commands: Commands,
    mut load_task: ResMut<LoadTask>,
    mut nevw_upload_bp: NettyMessageWriter<UploadBlueprint>,
) {
    let Some(data) = future::block_on(future::poll_once(&mut load_task.0)) else {
        return;
    };

    commands.remove_resource::<LoadTask>();

    let Some((slot, data)) = data else {
        return;
    };

    let Ok(blueprint) = cosmos_encoder::deserialize::<Blueprint>(&data) else {
        error!("Invalid blueprint data!");
        return;
    };

    nevw_upload_bp.write(UploadBlueprint { blueprint, slot });
}

fn on_receive_download(mut nevr_download: MessageReader<DownloadBlueprintResponse>) {
    for ev in nevr_download.read() {
        let thread_pool = AsyncComputeTaskPool::get();

        let data = cosmos_encoder::serialize(&ev.blueprint);

        let task = thread_pool.spawn(async move {
            let _ = fs::create_dir_all("./blueprints");
            let cur_dir = std::env::current_dir().unwrap_or_default();
            let file = AsyncFileDialog::new()
                .add_filter("Blueprints", &["bp"])
                .set_directory(cur_dir.join("./blueprints/"))
                .set_title("Save Blueprint")
                .set_file_name("blueprint.bp")
                .set_can_create_directories(true)
                .save_file()
                .await;

            if let Some(handle) = file {
                if let Err(e) = fs::write(handle.path(), data) {
                    error!("Error saving blueprint - {e:?}");
                } else {
                    info!("Successfully saved blueprint to {}", handle.path().to_string_lossy());
                }
            }
        });

        task.detach();
    }
}

fn on_clear(
    _trigger: On<ButtonEvent>,
    mut nevw_clear: NettyMessageWriter<ClearBlueprint>,
    q_held_item: Query<&HeldItemSlot, With<LocalPlayer>>,
) {
    let Ok(held_item) = q_held_item.single() else {
        return;
    };

    nevw_clear.write(ClearBlueprint { slot: held_item.slot() });
}

fn on_copy(
    _trigger: On<ButtonEvent>,
    mut nevw_copy: NettyMessageWriter<CopyBlueprint>,
    q_held_item: Query<&HeldItemSlot, With<LocalPlayer>>,
) {
    let Ok(held_item) = q_held_item.single() else {
        return;
    };

    nevw_copy.write(CopyBlueprint { slot: held_item.slot() });
}

fn load_clicked(
    _trigger: On<ButtonEvent>,
    mut nevw_load_bp: NettyMessageWriter<RequestLoadBlueprint>,
    q_held_item: Query<&HeldItemSlot, With<LocalPlayer>>,
) {
    let Ok(held_item) = q_held_item.single() else {
        return;
    };

    nevw_load_bp.write(RequestLoadBlueprint { slot: held_item.slot() });
}

pub(super) fn register(app: &mut App) {
    app.add_systems(FixedUpdate, on_use_blueprint.in_set(FixedUpdateSet::Main))
        .add_systems(
            Update,
            (on_receive_download, upload_selected_blueprint.run_if(resource_exists::<LoadTask>)).run_if(in_state(GameState::Playing)),
        );
}
