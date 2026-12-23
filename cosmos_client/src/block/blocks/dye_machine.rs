use bevy::prelude::*;
use cosmos_core::{
    block::{
        blocks::COLOR_VALUES,
        specific_blocks::dye_machine::{DyeBlock, OpenDyeMachine},
    },
    netty::{
        client::LocalPlayer,
        sync::{
            events::client_event::NettyMessageWriter,
            mapping::{Mappable, NetworkMapping},
        },
    },
    prelude::{Structure, StructureBlock},
    state::GameState,
};

use crate::{
    inventory::{CustomInventoryRender, InventoryNeedsDisplayed, InventorySide},
    ui::{
        OpenMenu, UiSystemSet,
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            window::GuiWindow,
        },
        constants::PANEL_DIVIDER,
    },
};

/// Size of a color swatch button
const SWATCH_SIZE: f32 = 36.0;
const SWATCH_GAP: f32 = 8.0;
const SWATCHES_PER_ROW: f32 = 9.0;

#[derive(Component)]
struct OpenDyeUi;

fn open_dye_ui(
    q_local_player: Query<Entity, With<LocalPlayer>>,
    mut commands: Commands,
    mut evr_open_ui: MessageReader<OpenDyeMachine>,
    q_structure: Query<&Structure>,
) {
    let Some(ev) = evr_open_ui.read().next() else {
        return;
    };

    let Ok(structure) = q_structure.get(ev.0.structure()) else {
        return;
    };

    let Ok(lp) = q_local_player.single() else {
        return;
    };

    commands.entity(lp).insert(InventoryNeedsDisplayed::Normal(InventorySide::Left));

    let mut slot_entity = None;

    commands
        .spawn((
            OpenDyeUi,
            OpenMenu::new(0),
            Name::new("Dye Machine Ui"),
            GuiWindow {
                title: "Dye Machine".into(),
                body_styles: Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(20.0),
                    padding: UiRect::all(Val::Px(22.0)),
                    ..Default::default()
                },
                ..Default::default()
            },
            Node {
                right: Val::Px(200.0),
                left: Val::Auto,
                top: Val::Px(100.0),
                width: Val::Px(SWATCHES_PER_ROW * SWATCH_SIZE + (SWATCHES_PER_ROW - 1.0) * SWATCH_GAP + 22.0 * 2.0 + 4.0),
                position_type: PositionType::Absolute,
                ..Default::default()
            },
        ))
        .with_children(|p| {
            slot_entity = Some(p.spawn((CustomInventoryRender::slot_frame(), Name::new("Dye Slot"))).id());

            p.spawn((
                Name::new("Color Buttons"),
                Node {
                    width: Val::Percent(100.0),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::Center,
                    column_gap: Val::Px(SWATCH_GAP),
                    row_gap: Val::Px(SWATCH_GAP),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                for c in COLOR_VALUES {
                    let color = Color::from(c);
                    p.spawn((
                        BtnColor(c, ev.0),
                        Node {
                            width: Val::Px(SWATCH_SIZE),
                            height: Val::Px(SWATCH_SIZE),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(8.0)),
                            ..Default::default()
                        },
                        BorderColor::all(PANEL_DIVIDER),
                        CosmosButton {
                            button_styles: Some(ButtonStyles {
                                background_color: color,
                                hover_background_color: color.lighter(0.1),
                                press_background_color: color.darker(0.1),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    ))
                    .observe(click_color_btn);
                }
            });
        });

    if let Some(ent) = structure.block_data(ev.0.coords()) {
        commands
            .entity(ent)
            .insert(InventoryNeedsDisplayed::Custom(CustomInventoryRender::new(vec![(
                0,
                slot_entity.expect("Set above"),
            )])));
    }
}

fn click_color_btn(
    ev: On<ButtonEvent>,
    netty_mapping: Res<NetworkMapping>,
    q_btn_color: Query<&BtnColor>,
    mut nevw_dye_block: NettyMessageWriter<DyeBlock>,
) {
    let Ok(btn_color) = q_btn_color.get(ev.0) else {
        error!("No button color componnet!");
        return;
    };

    if let Ok(b) = btn_color.1.map_to_server(&netty_mapping) {
        nevw_dye_block.write(DyeBlock {
            block: b,
            color: btn_color.0,
        });
    }
}

#[derive(Component, Reflect, Debug)]
struct BtnColor(Srgba, StructureBlock);

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (open_dye_ui.in_set(UiSystemSet::PreDoUi),)
            .chain()
            .run_if(in_state(GameState::Playing)),
    )
    .register_type::<BtnColor>();
}
