use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*};
use cosmos_core::{
    block::{
        Block,
        data::BlockData,
        multiblock::prelude::{ClientFriendlyShipyardState, ClientSetShipyardState, SetShipyardBlueprint, ShowShipyardUi},
    },
    faction::Factions,
    inventory::Inventory,
    item::{Item, usable::blueprint::BlueprintItemData},
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    prelude::{Structure, StructureBlock},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::blueprint::{BlueprintAuthor, BlueprintType},
};

use crate::{
    inventory::InventoryNeedsDisplayed,
    lang::Lang,
    ui::{
        OpenMenu,
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            modal::{
                Modal,
                confirm_modal::{ConfirmModal, ConfirmModalComplete},
            },
            scrollable_container::ScrollBox,
            window::GuiWindow,
        },
        constants::{CONTROL_RADIUS, PANEL_ACCENT, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW, PANEL_TEXT, SECTION_RADIUS},
        font::DefaultFont,
        format::format_number,
    },
};

fn on_change_shipyard_state(
    q_shipyard_state: Query<(&ClientFriendlyShipyardState, &BlockData), Changed<ClientFriendlyShipyardState>>,
    mut removed_states: RemovedComponents<ClientFriendlyShipyardState>,
    q_block_data: Query<&BlockData>,
    q_opened_shipyard_ui: Query<(Entity, &OpenedShipyard)>,
    mut commands: Commands,
    q_inventory: Query<&Inventory, With<LocalPlayer>>,
    q_blueprint_data: Query<&BlueprintItemData>,
    items: Res<Registry<Item>>,
    font: Res<DefaultFont>,
    factions: Res<Factions>,
    blocks: Res<Registry<Block>>,
    lang: Res<Lang<Block>>,
) {
    for (state, block) in q_shipyard_state
        .iter()
        .map(|(s, b)| (Some(s), b))
        .chain(removed_states.read().flat_map(|e| {
            // TODO: This isn't picking up removedcomponents because it looks like the block data
            // is being despawned on syncing removal - idk why. Need to investigate this
            info!("{e:?}");
            let b = q_block_data.get(e).map(|d| (None, d));
            info!("{b:?}");
            b
        }))
    {
        let Ok((ent, opened)) = q_opened_shipyard_ui.single() else {
            return;
        };

        if opened.0 != block.identifier.block {
            continue;
        }

        let Some(blueprint) = items.from_id("cosmos:blueprint") else {
            continue;
        };

        let Ok(player_inv) = q_inventory.single() else {
            return;
        };

        commands.entity(ent).despawn_related::<Children>().with_children(|p| {
            create_shipyard_ui(
                p,
                state,
                block.identifier.block,
                &q_blueprint_data,
                blueprint,
                &font,
                &factions,
                &blocks,
                &lang,
                player_inv,
            );
        });
    }
}

#[derive(Component)]
struct OpenedShipyard(StructureBlock);

fn on_open_shipyard(
    q_structure: Query<&Structure>,
    mut nevr_open_shipyard: MessageReader<ShowShipyardUi>,
    q_shipyard_state: Query<&ClientFriendlyShipyardState>,
    q_inventory: Query<(Entity, &Inventory), With<LocalPlayer>>,
    q_blueprint_data: Query<&BlueprintItemData>,
    items: Res<Registry<Item>>,
    mut commands: Commands,
    font: Res<DefaultFont>,
    factions: Res<Factions>,
    blocks: Res<Registry<Block>>,
    lang: Res<Lang<Block>>,
) {
    let Some(ev) = nevr_open_shipyard.read().next() else {
        return;
    };

    let Ok(structure) = q_structure.get(ev.shipyard_block.structure()) else {
        return;
    };

    let Some(blueprint) = items.from_id("cosmos:blueprint") else {
        return;
    };

    let state = structure.query_block_data(ev.shipyard_block.coords(), &q_shipyard_state);

    let Ok((inv, inventory)) = q_inventory.single() else {
        return;
    };

    commands
        .entity(inv)
        .insert(InventoryNeedsDisplayed::Normal(crate::inventory::InventorySide::Left));

    commands
        .spawn((
            Name::new("Shipyard UI"),
            OpenMenu::new(0),
            Node {
                width: Val::Px(800.0),
                height: Val::Px(800.0),
                max_height: Val::Percent(90.0),
                margin: UiRect {
                    // Centers it vertically
                    top: Val::Auto,
                    bottom: Val::Auto,
                    // Aligns it 100px from the right
                    left: Val::Auto,
                    right: Val::Px(100.0),
                },
                ..Default::default()
            },
            GuiWindow {
                title: "Shipyard".into(),
                body_styles: Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(24.0)),
                    ..Default::default()
                },
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((
                OpenedShipyard(ev.shipyard_block),
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(16.0),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                create_shipyard_ui(
                    p,
                    state,
                    ev.shipyard_block,
                    &q_blueprint_data,
                    blueprint,
                    &font,
                    &factions,
                    &blocks,
                    &lang,
                    inventory,
                );
            });
        });
}

fn text_font(font: &DefaultFont, size: f32) -> TextFont {
    TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

fn shipyard_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    (
        CosmosButton {
            text: Some((text.into(), text_font(font, 20.0), TextColor(PANEL_TEXT))),
            button_styles: Some(styles),
            ..Default::default()
        },
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            height: Val::Px(52.0),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            ..Default::default()
        },
    )
}

/// The status of an ongoing construction, and the list of blocks it still needs
fn construction_progress(
    p: &mut RelatedSpawnerCommands<ChildOf>,
    font: &DefaultFont,
    status: &str,
    status_color: Color,
    remaining_blocks: impl Iterator<Item = (u16, u32)>,
    blocks: &Registry<Block>,
    lang: &Lang<Block>,
) {
    p.spawn((Text::new(status), text_font(font, 14.0), TextColor(status_color)));

    p.spawn((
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
            padding: UiRect::new(Val::Px(12.0), Val::Px(28.0), Val::Px(6.0), Val::Px(8.0)),
            justify_content: JustifyContent::SpaceBetween,
            ..Default::default()
        })
        .with_children(|p| {
            p.spawn((Text::new("Block"), text_font(font, 16.0), TextColor(PANEL_MUTED_TEXT)));
            p.spawn((Text::new("Still needed"), text_font(font, 16.0), TextColor(PANEL_MUTED_TEXT)));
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
                // Sort by amt required
                let mut items_needed = remaining_blocks.map(|(a, b)| (blocks.from_numeric_id(a), b)).collect::<Vec<_>>();
                items_needed.sort_unstable_by_key(|x| !x.1);

                for (block, qty) in items_needed {
                    p.spawn((
                        BackgroundColor(PANEL_ROW),
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        p.spawn((
                            Text::new(lang.get_name_or_unlocalized(block)),
                            text_font(font, 20.0),
                            TextColor(PANEL_TEXT),
                        ));
                        p.spawn((
                            Text::new(format_number(qty as u64)),
                            text_font(font, 20.0),
                            TextColor(PANEL_MUTED_TEXT),
                        ));
                    });
                }
            });
        });
    });
}

fn confirm_stop(block: StructureBlock) -> impl Fn(On<ButtonEvent>, Commands) {
    move |_trigger: On<ButtonEvent>, mut commands: Commands| {
        commands
            .spawn((
                Modal {
                    title: "Stop Shipyard".into(),
                },
                ConfirmModal {
                    prompt: "Are you sure you want stop this construction?".into(),
                    ..Default::default()
                },
            ))
            .observe(
                move |ev: On<ConfirmModalComplete>, mut nevw_change_shipyard_state: NettyMessageWriter<ClientSetShipyardState>| {
                    if !ev.confirmed {
                        return;
                    }

                    info!("Stop shipyard!");
                    nevw_change_shipyard_state.write(ClientSetShipyardState::Stop { controller: block });
                },
            );
    }
}

fn create_shipyard_ui(
    p: &mut RelatedSpawnerCommands<ChildOf>,
    state: Option<&ClientFriendlyShipyardState>,
    block: StructureBlock,
    q_blueprint_data: &Query<&BlueprintItemData>,
    blueprint: &Item,
    font: &DefaultFont,
    factions: &Factions,
    blocks: &Registry<Block>,
    lang: &Lang<Block>,
    player_inv: &Inventory,
) {
    match state {
        None => {
            p.spawn((
                Text::new("Select a blueprint to build"),
                text_font(font, 18.0),
                TextColor(PANEL_MUTED_TEXT),
            ));

            let ship_blueprints = player_inv
                .iter()
                .enumerate()
                .flat_map(|(slot, item)| item.as_ref().map(|item| (slot, item)))
                .filter(|(_, i)| i.item_id() == blueprint.id())
                .flat_map(|(slot, i)| i.data_entity().and_then(|e| q_blueprint_data.get(e).ok().map(|d| (slot, d))))
                .filter(|(_, bp)| bp.blueprint_type == BlueprintType::Ship)
                .collect::<Vec<_>>();

            if ship_blueprints.is_empty() {
                p.spawn((
                    Text::new("You don't have any ship blueprints in your inventory."),
                    text_font(font, 18.0),
                    TextColor(PANEL_MUTED_TEXT),
                ));
                return;
            }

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
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::flex(3, 1.0),
                    column_gap: Val::Px(12.0),
                    row_gap: Val::Px(12.0),
                    padding: UiRect::right(Val::Px(8.0)),
                    ..Default::default()
                })
                .with_children(|p| {
                    for (slot, bp) in ship_blueprints {
                        let creator = match &bp.author {
                            BlueprintAuthor::Player { name, id: _ } => Some(name.clone()),
                            BlueprintAuthor::Faction(f) => factions.from_id(f).map(|fac| fac.name().to_owned()),
                            BlueprintAuthor::Server => None,
                        };

                        p.spawn((
                            BackgroundColor(PANEL_INSET_BACKGROUND),
                            Node {
                                flex_direction: FlexDirection::Column,
                                row_gap: Val::Px(6.0),
                                min_height: Val::Px(180.0),
                                padding: UiRect::all(Val::Px(16.0)),
                                border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                                ..Default::default()
                            },
                        ))
                        .with_children(|p| {
                            p.spawn((Text::new(bp.name.clone()), text_font(font, 22.0), TextColor(PANEL_TEXT)));

                            if let Some(creator) = creator {
                                p.spawn((
                                    Text::new(format!("By {creator}")),
                                    text_font(font, 16.0),
                                    TextColor(PANEL_MUTED_TEXT),
                                ));
                            }

                            p.spawn((
                                Name::new("Blueprint btn"),
                                CosmosButton {
                                    text: Some(("Construct".into(), text_font(font, 18.0), TextColor(PANEL_TEXT))),
                                    button_styles: Some(ButtonStyles::primary()),
                                    ..Default::default()
                                },
                                Node {
                                    width: Val::Percent(100.0),
                                    height: Val::Px(44.0),
                                    margin: UiRect::top(Val::Auto),
                                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                    ..Default::default()
                                },
                            ))
                            .observe(
                                move |ev: On<ButtonEvent>, mut nevw_set_blueprint: NettyMessageWriter<SetShipyardBlueprint>| {
                                    info!("Setting shipyard blueprint ({ev:?})");
                                    nevw_set_blueprint.write(SetShipyardBlueprint {
                                        shipyard_block: block,
                                        blueprint_slot: slot as u32,
                                    });
                                },
                            );
                        });
                    }
                });
            });
        }
        Some(ClientFriendlyShipyardState::Paused(d)) => {
            construction_progress(
                p,
                font,
                "PAUSED",
                PANEL_MUTED_TEXT,
                d.remaining_blocks.iter().map(|(a, b)| (*a, *b)),
                blocks,
                lang,
            );

            p.spawn(Node {
                column_gap: Val::Px(10.0),
                flex_shrink: 0.0,
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn(shipyard_button(font, "Stop", ButtonStyles::danger()))
                    .observe(confirm_stop(block));

                p.spawn(shipyard_button(font, "Resume", ButtonStyles::primary())).observe(
                    move |_trigger: On<ButtonEvent>, mut nevw_change_shipyard_state: NettyMessageWriter<ClientSetShipyardState>| {
                        info!("Resume shipyard!");
                        nevw_change_shipyard_state.write(ClientSetShipyardState::Unpause { controller: block });
                    },
                );
            });
        }
        Some(ClientFriendlyShipyardState::Building(b)) => {
            construction_progress(
                p,
                font,
                "BUILDING",
                PANEL_ACCENT,
                b.remaining_blocks.iter().map(|(a, b)| (*a, *b)),
                blocks,
                lang,
            );

            p.spawn(Node {
                column_gap: Val::Px(10.0),
                flex_shrink: 0.0,
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn(shipyard_button(font, "Stop", ButtonStyles::danger()))
                    .observe(confirm_stop(block));

                p.spawn(shipyard_button(font, "Pause", ButtonStyles::subtle())).observe(
                    move |_trigger: On<ButtonEvent>, mut nevw_change_shipyard_state: NettyMessageWriter<ClientSetShipyardState>| {
                        info!("Pause shipyard!");
                        nevw_change_shipyard_state.write(ClientSetShipyardState::Pause { controller: block });
                    },
                );
            });
        }
        Some(ClientFriendlyShipyardState::Deconstructing(e)) => {
            p.spawn((
                Text::new(format!("DECONSTRUCTING TODO {e:?}")),
                text_font(font, 18.0),
                TextColor(PANEL_TEXT),
            ));
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (on_open_shipyard, on_change_shipyard_state).run_if(in_state(GameState::Playing)),
    );
}
