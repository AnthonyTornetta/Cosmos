use bevy::{ecs::relationship::RelatedSpawnerCommands, picking::hover::PickingInteraction, prelude::*};
use cosmos_core::{
    netty::sync::events::client_event::NettyMessageWriter,
    prelude::{StructureSystem, StructureSystems},
    registry::Registry,
    state::GameState,
    structure::systems::{ChangeSystemSlot, StructureSystemId, StructureSystemOrdering, StructureSystemType},
};

use crate::{
    input::inputs::{CosmosInputs, InputChecker, InputHandler},
    lang::Lang,
    ui::{
        components::{
            button::{ButtonEvent, CosmosButton},
            // scrollable_container::ScrollBox,
        },
        constants::{
            CONTROL_RADIUS, PANEL_ACCENT, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW, PANEL_ROW_HOVER, PANEL_SELECTED, PANEL_TEXT,
        },
        font::DefaultFont,
        item_renderer::{CustomHoverTooltip, RenderItem},
    },
};

#[derive(Component, Debug)]
#[require(Node)]
pub struct ShipSystemsUi {
    ship_ent: Entity,
}

impl ShipSystemsUi {
    pub fn new(ship_ent: Entity) -> Self {
        Self { ship_ent }
    }
}

#[derive(Component)]
struct StructureSystemMarker {
    system_id: StructureSystemId,
    structure: Entity,
}

fn on_change_structure_systems(
    q_changed_ship_systems: Query<
        (Entity, &StructureSystems, &StructureSystemOrdering),
        Or<(Changed<StructureSystems>, Changed<StructureSystemOrdering>)>,
    >,
    q_structure_system: Query<&StructureSystem>,
    system_types: Res<Registry<StructureSystemType>>,
    mut commands: Commands,
    font: Res<DefaultFont>,
    q_system_ui: Query<(Entity, &ShipSystemsUi)>,
    lang: Res<Lang<StructureSystemType>>,
) {
    for (structure_ent, systems, ordering) in q_changed_ship_systems.iter() {
        let Some((ent, ss)) = q_system_ui.iter().find(|(_, x)| x.ship_ent == structure_ent) else {
            continue;
        };

        commands
            .entity(ent)
            .despawn_related::<Children>()
            // .remove::<ScrollBox>()
            // .insert(ScrollBox::default())
            .with_children(|p| {
                render_ui(p, &font, &q_structure_system, systems, &system_types, ss, ordering, &lang);
            });
    }
}

fn render_ui(
    p: &mut RelatedSpawnerCommands<ChildOf>,
    font: &DefaultFont,
    q_structure_system: &Query<&StructureSystem>,
    systems: &StructureSystems,
    system_types: &Registry<StructureSystemType>,
    ss: &ShipSystemsUi,
    ordering: &StructureSystemOrdering,
    lang: &Lang<StructureSystemType>,
) {
    let n_systems = systems
        .all_activatable_systems()
        .filter(|x| q_structure_system.contains(*x))
        .count();

    if n_systems == 0 {
        p.spawn((
            TextFont {
                font: font.get().into(),
                font_size: FontSize::Px(20.0),
                ..Default::default()
            },
            TextColor(PANEL_MUTED_TEXT),
            Text::new("This ship has no systems."),
        ));
        return;
    }

    for (system, system_type) in systems
        .all_activatable_systems()
        .flat_map(|x| q_structure_system.get(x))
        .map(|x| (x, system_types.from_numeric_id(x.system_type_id().into())))
    {
        p.spawn((
            CosmosButton { ..Default::default() },
            BackgroundColor(PANEL_ROW),
            BorderColor::all(Color::NONE),
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(14.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                ..Default::default()
            },
            StructureSystemMarker {
                system_id: system.id(),
                structure: ss.ship_ent,
            },
        ))
        .observe(on_system_clicked)
        .with_children(|p| {
            let system_name = lang.get_name_or_unlocalized(system_type);
            p.spawn((
                RenderItem {
                    item_id: system_type.item_icon_id(),
                },
                Node {
                    width: Val::Px(56.0),
                    height: Val::Px(56.0),
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                CustomHoverTooltip::new(system_name),
            ));

            p.spawn((
                Node {
                    flex_grow: 1.0,
                    ..Default::default()
                },
                Text::new(system_name),
                TextFont {
                    font: font.get().into(),
                    font_size: FontSize::Px(22.0),
                    ..Default::default()
                },
                TextColor(PANEL_TEXT),
                Pickable::IGNORE,
            ));

            let ordering = ordering.ordering_for(system.id());

            // The hotbar slot this system is bound to
            p.spawn((
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    width: Val::Px(40.0),
                    height: Val::Px(40.0),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                    ..Default::default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(if let Some(ordering) = ordering {
                        format!("{}", ordering + 1)
                    } else {
                        "-".into()
                    }),
                    TextFont {
                        font: font.get().into(),
                        font_size: FontSize::Px(22.0),
                        ..Default::default()
                    },
                    TextColor(if ordering.is_some() { PANEL_ACCENT } else { PANEL_MUTED_TEXT }),
                    Pickable::IGNORE,
                ));
            });
        });
    }
}

pub(super) fn attach_ui(
    q_ship_systems: Query<(&StructureSystems, &StructureSystemOrdering)>,
    q_structure_system: Query<&StructureSystem>,
    system_types: Res<Registry<StructureSystemType>>,
    mut commands: Commands,
    q_needs_ship_systems_ui: Query<(Entity, &ShipSystemsUi), Added<ShipSystemsUi>>,
    font: Res<DefaultFont>,
    lang: Res<Lang<StructureSystemType>>,
) {
    for (ent, ss) in q_needs_ship_systems_ui.iter() {
        let Ok((systems, ordering)) = q_ship_systems.get(ss.ship_ent) else {
            continue;
        };

        commands
            .entity(ent)
            .insert((
                Name::new("Ship Systems"),
                // ScrollBox { ..Default::default() },
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    padding: UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(0.0), Val::Px(24.0)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                render_ui(p, &font, &q_structure_system, systems, &system_types, ss, ordering, &lang);
            });
    }
}

/// Highlights the selected system, and the one being hovered
fn style_system_rows(
    mut q_rows: Query<
        (Has<ActiveSystem>, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor),
        With<StructureSystemMarker>,
    >,
) {
    for (active, interaction, mut bg, mut border) in q_rows.iter_mut() {
        let hovered = interaction.is_some_and(|i| *i != PickingInteraction::None);

        let (bg_color, border_color) = if active {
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

#[derive(Component)]
struct ActiveSystem;

fn on_system_clicked(ev: On<ButtonEvent>, mut commands: Commands, q_active: Query<Entity, With<ActiveSystem>>) {
    if let Ok(active) = q_active.single() {
        commands.entity(active).remove::<ActiveSystem>();

        if active != ev.0 {
            commands.entity(ev.0).insert(ActiveSystem);
        }

        return;
    }
    commands.entity(ev.0).insert(ActiveSystem);
}

fn listen_button_inputs(
    q_systems: Query<&StructureSystemOrdering>,
    input_handler: InputChecker,
    q_active_system: Query<(Entity, &StructureSystemMarker), With<ActiveSystem>>,
    mut nevw_change_system_slot: NettyMessageWriter<ChangeSystemSlot>,
    mut commands: Commands,
) {
    let Ok((ent, active)) = q_active_system.single() else {
        return;
    };

    let Ok(ordering) = q_systems.get(active.structure) else {
        return;
    };

    if input_handler.check_just_pressed(CosmosInputs::Pause) {
        if let Some((slot, _)) = ordering.iter().enumerate().find(|(_, x)| *x == Some(active.system_id)) {
            nevw_change_system_slot.write(ChangeSystemSlot {
                slot: slot as u32,
                system_id: None,
                structure: active.structure,
            });
        }
        commands.entity(ent).remove::<ActiveSystem>();
        return;
    }

    let slot = if input_handler.check_just_pressed(CosmosInputs::HotbarSlot1) {
        Some(0)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot2) {
        Some(1)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot3) {
        Some(2)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot4) {
        Some(3)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot5) {
        Some(4)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot6) {
        Some(5)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot7) {
        Some(6)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot8) {
        Some(7)
    } else if input_handler.check_just_pressed(CosmosInputs::HotbarSlot9) {
        Some(8)
    } else {
        None
    };

    let Some(slot) = slot else {
        return;
    };

    commands.entity(ent).remove::<ActiveSystem>();

    info!("Sending Message!");
    nevw_change_system_slot.write(ChangeSystemSlot {
        slot,
        system_id: Some(active.system_id),
        structure: active.structure,
    });
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (
            attach_ui,
            on_change_structure_systems,
            listen_button_inputs,
            style_system_rows,
        )
            .run_if(in_state(GameState::Playing)),
    );
}
