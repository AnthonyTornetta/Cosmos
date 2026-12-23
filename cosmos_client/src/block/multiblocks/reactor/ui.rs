use bevy::prelude::*;
use cosmos_core::{
    block::multiblock::reactor::{
        ClientRequestChangeReactorStatus, OpenReactorMessage, Reactor, ReactorActive, ReactorFuel, ReactorFuelConsumption,
    },
    inventory::Inventory,
    netty::{
        client::LocalPlayer,
        sync::{
            events::client_event::NettyMessageWriter,
            mapping::{Mappable, NetworkMapping},
        },
    },
    prelude::{Structure, StructureBlock},
    registry::Registry,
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
        constants::{NEGATIVE_COLOR, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_TEXT, POSITIVE_COLOR, SECTION_RADIUS},
        font::DefaultFont,
        format::format_number,
    },
};

#[derive(Component)]
struct ActiveText(StructureBlock);

#[derive(Component)]
struct ReactorBlockReference(StructureBlock);

fn status_color(active: bool) -> Color {
    if active { POSITIVE_COLOR } else { PANEL_MUTED_TEXT }
}

fn toggle_label(active: bool) -> &'static str {
    if active { "Deactivate" } else { "Activate" }
}

/// Turning the reactor on is the main action, so it stands out. Turning it off doesn't.
fn toggle_styles(active: bool) -> ButtonStyles {
    if active { ButtonStyles::subtle() } else { ButtonStyles::primary() }
}

#[derive(Component)]
pub struct ReactorPowerGenStats;

fn create_ui(
    mut commands: Commands,
    mut evr_open_reactor: MessageReader<OpenReactorMessage>,
    q_structure: Query<&Structure>,
    q_reactor_active: Query<&ReactorActive>,
    q_inventory: Query<Entity, (With<LocalPlayer>, With<Inventory>)>,
    font: Res<DefaultFont>,
) {
    for ev in evr_open_reactor.read() {
        let block = ev.block;
        let Ok(structure) = q_structure.get(block.structure()) else {
            error!("No structure!");
            continue;
        };
        let Some(bd_ent) = structure.block_data(block.coords()) else {
            error!("No block data ent!");
            continue;
        };

        let Ok(lp) = q_inventory.single() else {
            error!("No block inventory data!");
            continue;
        };

        commands.entity(lp).insert(InventoryNeedsDisplayed::Normal(InventorySide::Left));

        let active = structure.query_block_data(block.coords(), &q_reactor_active).is_some();

        let mut fuel_slot_ent = None;

        let font = TextFont {
            font: font.0.clone().into(),
            font_size: FontSize::Px(24.0),
            ..Default::default()
        };

        let label_font = TextFont {
            font_size: FontSize::Px(14.0),
            ..font.clone()
        };

        commands
            .spawn((
                Name::new("Reactor UI"),
                OpenMenu::new(0),
                GuiWindow {
                    title: "Reactor".into(),
                    body_styles: Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(16.0),
                        padding: UiRect::all(Val::Px(22.0)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Node {
                    right: Val::Px(200.0),
                    left: Val::Auto,
                    top: Val::Px(100.0),
                    width: Val::Px(380.0),
                    position_type: PositionType::Absolute,
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                // Status
                p.spawn((
                    Name::new("Status"),
                    BackgroundColor(PANEL_INSET_BACKGROUND),
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(8.0),
                        padding: UiRect::all(Val::Px(18.0)),
                        border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    if let Some(reason) = &ev.invalid_reason {
                        p.spawn((label_font.clone(), TextColor(NEGATIVE_COLOR), Text::new("INVALID")));

                        p.spawn((
                            Text::new(reason),
                            TextFont {
                                font_size: FontSize::Px(19.0),
                                ..font.clone()
                            },
                            TextColor(PANEL_TEXT),
                        ));
                        return;
                    }

                    p.spawn((
                        ActiveText(block),
                        label_font.clone(),
                        TextColor(status_color(active)),
                        Text::new(if active { "ACTIVE" } else { "IDLE" }),
                    ));

                    p.spawn((
                        ReactorPowerGenStats,
                        ReactorBlockReference(block),
                        Text::new(""),
                        TextFont {
                            font_size: FontSize::Px(34.0),
                            ..font.clone()
                        },
                        TextColor(PANEL_TEXT),
                    ));
                });

                // Fuel
                p.spawn((
                    Name::new("Fuel"),
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(14.0),
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    fuel_slot_ent = Some(p.spawn((CustomInventoryRender::slot_frame(), Name::new("Fuel Slot"))).id());

                    p.spawn(Node {
                        flex_grow: 1.0,
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(8.0),
                        ..Default::default()
                    })
                    .with_children(|p| {
                        p.spawn((Text::new("FUEL"), label_font.clone(), TextColor(PANEL_MUTED_TEXT)));

                        p.spawn((
                            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.4)),
                            Node {
                                width: Val::Percent(100.0),
                                height: Val::Px(8.0),
                                border_radius: BorderRadius::MAX,
                                ..Default::default()
                            },
                        ))
                        .with_children(|p| {
                            p.spawn((
                                ReactorFuelStatusBar,
                                ReactorBlockReference(block),
                                Node {
                                    width: Val::Percent(0.0),
                                    height: Val::Percent(100.0),
                                    border_radius: BorderRadius::MAX,
                                    ..Default::default()
                                },
                                BackgroundColor(POSITIVE_COLOR),
                            ));
                        });
                    });
                });

                // An invalid reactor can't be turned on
                if ev.invalid_reason.is_some() {
                    return;
                }

                p.spawn((
                    ReactorBlockReference(block),
                    ToggleReactorBtn,
                    CosmosButton {
                        text: Some((
                            toggle_label(active).into(),
                            TextFont {
                                font_size: FontSize::Px(21.0),
                                ..font.clone()
                            },
                            TextColor(PANEL_TEXT),
                        )),
                        button_styles: Some(toggle_styles(active)),
                        ..Default::default()
                    },
                    Node {
                        height: Val::Px(52.0),
                        margin: UiRect::top(Val::Px(4.0)),
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        ..Default::default()
                    },
                ))
                .observe(on_click_toggle);
            });

        commands
            .entity(bd_ent)
            .insert(InventoryNeedsDisplayed::Custom(CustomInventoryRender::new(vec![(
                0,
                fuel_slot_ent.expect("Set above"),
            )])));

        break;
    }
}

fn on_click_toggle(
    ev: On<ButtonEvent>,
    q_active: Query<(), With<ReactorActive>>,
    q_structure: Query<&Structure>,
    q_ref: Query<&ReactorBlockReference>,
    mut nevw: NettyMessageWriter<ClientRequestChangeReactorStatus>,
    mapping: Res<NetworkMapping>,
) {
    let Ok(reference) = q_ref.get(ev.0) else {
        return;
    };

    let Ok(structure) = q_structure.get(reference.0.structure()) else {
        return;
    };

    let active = structure.query_block_data(reference.0.coords(), &q_active).is_none();

    let Ok(mapped_sb) = reference.0.map_to_server(&mapping) else {
        return;
    };

    nevw.write(ClientRequestChangeReactorStatus { active, block: mapped_sb });
}

#[derive(Component, Debug)]
struct ToggleReactorBtn;

#[derive(Component)]
struct ReactorFuelStatusBar;

fn maintain_active_text(
    q_active: Query<(), With<ReactorActive>>,
    q_structure: Query<&Structure>,
    mut q_active_text: Query<(&mut Text, &mut TextColor, &ActiveText)>,
    mut q_btn: Query<&mut CosmosButton, With<ToggleReactorBtn>>,
) {
    for (mut txt, mut color, active_text) in q_active_text.iter_mut() {
        let Ok(s) = q_structure.get(active_text.0.structure()) else {
            continue;
        };

        let active = s.query_block_data(active_text.0.coords(), &q_active).is_some();
        let status = if active { "ACTIVE" } else { "IDLE" };

        if txt.0 == status {
            continue;
        }

        txt.0 = status.into();
        color.0 = status_color(active);

        if let Ok(mut btn) = q_btn.single_mut() {
            btn.text.as_mut().expect("No text?").0 = toggle_label(active).into();
            btn.button_styles = Some(toggle_styles(active));
        }
    }
}

fn update_status_bar(
    mut q_status_bar: Query<(&mut Node, &ReactorBlockReference), With<ReactorFuelStatusBar>>,
    q_structure: Query<&Structure>,
    q_fuel_consumption: Query<&ReactorFuelConsumption>,
    fuels: Res<Registry<ReactorFuel>>,
) {
    for (mut node, reactor_ref) in q_status_bar.iter_mut() {
        let Ok(structure) = q_structure.get(reactor_ref.0.structure()) else {
            continue;
        };

        let Some(fuel_cons) = structure.query_block_data(reactor_ref.0.coords(), &q_fuel_consumption) else {
            node.width = Val::Px(0.0);
            continue;
        };

        let fuel = fuels.from_numeric_id(fuel_cons.fuel_id);
        node.width = Val::Percent(100.0 - (fuel_cons.secs_spent / fuel.lasts_for.as_secs_f32()).min(1.0) * 100.0);
    }
}

fn update_generation_stats(
    mut q_status_bar: Query<(&mut Text, &ReactorBlockReference), With<ReactorPowerGenStats>>,
    q_structure: Query<&Structure>,
    q_fuel_consumption: Query<(&Reactor, &ReactorFuelConsumption), With<ReactorActive>>,
    fuels: Res<Registry<ReactorFuel>>,
) {
    for (mut txt, reactor_ref) in q_status_bar.iter_mut() {
        let Ok(structure) = q_structure.get(reactor_ref.0.structure()) else {
            continue;
        };

        let Some((reactor, fuel_cons)) = structure.query_block_data(reactor_ref.0.coords(), &q_fuel_consumption) else {
            let text = "0 kW";
            if txt.0 != text {
                txt.0 = text.into();
            }
            continue;
        };

        let fuel = fuels.from_numeric_id(fuel_cons.fuel_id);
        let text = format!("{} kW", format_number((fuel.multiplier * reactor.power_per_second()).round() as u64));
        if txt.0 != text {
            txt.0 = text;
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            create_ui.before(UiSystemSet::PreDoUi),
            maintain_active_text,
            update_status_bar,
            update_generation_stats,
        )
            .run_if(in_state(GameState::Playing)),
    );
}
