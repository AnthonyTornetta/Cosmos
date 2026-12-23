//! The dialogue menu shown when talking to a shop NPC.
//!
//! From here, the player can open the NPC's shop or view the open bounties.

use bevy::prelude::*;
use cosmos_core::{
    ecs::NeedsDespawned,
    entities::npc::{
        person::PersonNPC,
        shop::{OpenShopNpcMenuMessage, ShopNPC},
    },
    netty::sync::events::client_event::NettyMessageReceived,
    state::GameState,
};

use crate::{
    entities::npc::interact::TalkingToNpc,
    shop::OpenShopUiMessage,
    ui::{
        OpenMenu, UiSystemSet,
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            show_cursor::ShowCursor,
        },
        constants::{PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_MUTED_TEXT, PANEL_TEXT},
        font::DefaultFont,
    },
};

mod bounties;

const GREETING_LINE: &str = "Welcome, traveler. Looking to trade, or after some work?";
const NO_SHOP_GREETING_LINE: &str = "Welcome, traveler. I've got nothing to sell right now, but I might have some work for you.";

#[derive(Component, Debug)]
/// The root of the dialogue menu for a shop NPC
struct ShopNpcMenu {
    /// The NPC being talked to
    npc: Entity,
    /// The entity with the [`cosmos_core::shop::Shop`] this NPC sells from (the station's shop
    /// block data), if it has one.
    shop: Option<Entity>,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Which part of the conversation is being shown
enum DialoguePage {
    #[default]
    Greeting,
    Bounties,
}

#[derive(Component, Debug)]
/// Holds the content that changes based on the [`DialoguePage`]
struct DialogueBody(Entity);

#[derive(Debug, Clone, Copy)]
enum DialogueAction {
    Trade,
    ViewBounties,
    Back,
    Leave,
}

#[derive(Component, Debug)]
struct DialogueOption {
    menu: Entity,
    action: DialogueAction,
}

fn open_shop_npc_menu(
    mut commands: Commands,
    mut nevr_open: MessageReader<NettyMessageReceived<OpenShopNpcMenuMessage>>,
    q_open_menus: Query<Entity, With<ShopNpcMenu>>,
) {
    let Some(ev) = nevr_open.read().last() else {
        return;
    };

    for ent in q_open_menus.iter() {
        commands.entity(ent).insert(NeedsDespawned);
    }

    commands.spawn((
        Name::new("Shop NPC Menu"),
        ShopNpcMenu {
            npc: ev.npc,
            shop: ev.shop,
        },
        TalkingToNpc(ev.npc),
        DialoguePage::default(),
    ));
}

fn build_shop_npc_menu(
    mut commands: Commands,
    q_added: Query<(Entity, &ShopNpcMenu), Added<ShopNpcMenu>>,
    q_person: Query<&PersonNPC>,
    font: Res<DefaultFont>,
) {
    for (menu_ent, menu) in q_added.iter() {
        let npc_name = q_person.get(menu.npc).map(|p| p.name.as_str()).unwrap_or("???");

        commands
            .entity(menu_ent)
            .insert((
                OpenMenu::new(0),
                ShowCursor,
                GlobalZIndex(5),
                // Fills the screen so the dialogue box can be positioned at the bottom-center.
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::End,
                    padding: UiRect::bottom(Val::Percent(8.0)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                p.spawn((
                    Name::new("Dialogue Box"),
                    BackgroundColor(PANEL_BACKGROUND),
                    BorderColor::all(PANEL_ACCENT),
                    Pickable::default(),
                    Node {
                        width: Val::Px(860.0),
                        max_width: Val::Percent(90.0),
                        flex_direction: FlexDirection::Column,
                        border: UiRect::all(Val::Px(2.0)),
                        border_radius: BorderRadius::all(Val::Px(16.0)),
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    p.spawn((
                        Name::new("Speaker"),
                        BorderColor::all(PANEL_DIVIDER),
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            padding: UiRect::axes(Val::Px(24.0), Val::Px(14.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        p.spawn((
                            Text::new(npc_name),
                            TextFont {
                                font: font.get().into(),
                                font_size: FontSize::Px(28.0),
                                ..Default::default()
                            },
                            TextColor(PANEL_ACCENT),
                        ));
                        p.spawn((
                            Text::new("MERCHANT"),
                            TextFont {
                                font: font.get().into(),
                                font_size: FontSize::Px(16.0),
                                ..Default::default()
                            },
                            TextColor(PANEL_MUTED_TEXT),
                        ));
                    });

                    p.spawn((
                        Name::new("Dialogue Body"),
                        DialogueBody(menu_ent),
                        Node {
                            flex_direction: FlexDirection::Column,
                            padding: UiRect::all(Val::Px(24.0)),
                            row_gap: Val::Px(16.0),
                            ..Default::default()
                        },
                    ));
                });
            });
    }
}

fn populate_dialogue_body(
    mut commands: Commands,
    q_menu: Query<(&ShopNpcMenu, &DialoguePage), Changed<DialoguePage>>,
    q_body: Query<(Entity, &DialogueBody)>,
    font: Res<DefaultFont>,
) {
    for (body_ent, body) in q_body.iter() {
        let Ok((menu_data, &page)) = q_menu.get(body.0) else {
            continue;
        };

        let menu = body.0;
        let has_shop = menu_data.shop.is_some();

        commands.entity(body_ent).despawn_related::<Children>().with_children(|p| {
            let line = match page {
                DialoguePage::Greeting if has_shop => GREETING_LINE,
                DialoguePage::Greeting => NO_SHOP_GREETING_LINE,
                DialoguePage::Bounties => bounties::BOUNTY_BOARD_LINE,
            };

            p.spawn((
                Name::new("NPC Line"),
                Text::new(format!("\"{line}\"")),
                TextFont {
                    font: font.get().into(),
                    font_size: FontSize::Px(22.0),
                    ..Default::default()
                },
                TextColor(PANEL_TEXT),
            ));

            if page == DialoguePage::Bounties {
                bounties::spawn_bounty_board(p, &font);
            }

            p.spawn((
                Name::new("Options"),
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                let options: &[(&str, DialogueAction)] = match page {
                    DialoguePage::Greeting if has_shop => &[
                        ("Let's trade.", DialogueAction::Trade),
                        ("Any bounties posted?", DialogueAction::ViewBounties),
                        ("Goodbye.", DialogueAction::Leave),
                    ],
                    DialoguePage::Greeting => &[
                        ("Any bounties posted?", DialogueAction::ViewBounties),
                        ("Goodbye.", DialogueAction::Leave),
                    ],
                    DialoguePage::Bounties => &[("Back.", DialogueAction::Back), ("Goodbye.", DialogueAction::Leave)],
                };

                for &(text, action) in options {
                    spawn_option(p, menu, text, action, &font);
                }
            });
        });
    }
}

fn spawn_option(p: &mut ChildSpawnerCommands, menu: Entity, text: &str, action: DialogueAction, font: &DefaultFont) {
    let text_font = TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(20.0),
        ..Default::default()
    };

    p.spawn((
        Name::new(format!("Option: {text}")),
        DialogueOption { menu, action },
        Node {
            padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            ..Default::default()
        },
        CosmosButton {
            button_styles: Some(ButtonStyles {
                background_color: Color::NONE,
                foreground_color: PANEL_TEXT,
                hover_background_color: Color::srgba(0.478, 0.827, 0.863, 0.15),
                hover_foreground_color: PANEL_TEXT,
                press_background_color: Color::srgba(0.478, 0.827, 0.863, 0.25),
                press_foreground_color: PANEL_TEXT,
            }),
            ..Default::default()
        },
    ))
    .observe(on_choose_option)
    .with_children(|p| {
        // CosmosButton centers its children, so this row stretches across to left-align the text.
        p.spawn((
            Pickable::IGNORE,
            Node {
                width: Val::Percent(100.0),
                column_gap: Val::Px(12.0),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((Text::new(">"), text_font.clone(), TextColor(PANEL_ACCENT), Pickable::IGNORE));
            p.spawn((Text::new(text), text_font, TextColor(PANEL_TEXT), Pickable::IGNORE));
        });
    });
}

fn on_choose_option(
    ev: On<ButtonEvent>,
    mut commands: Commands,
    q_option: Query<&DialogueOption>,
    mut q_menu: Query<(&ShopNpcMenu, &mut DialoguePage)>,
    mut evw_open_shop: MessageWriter<OpenShopUiMessage>,
) {
    let Ok(option) = q_option.get(ev.0) else {
        return;
    };

    let Ok((menu, mut page)) = q_menu.get_mut(option.menu) else {
        return;
    };

    match option.action {
        DialogueAction::Trade => {
            let Some(shop) = menu.shop else {
                return;
            };

            evw_open_shop.write(OpenShopUiMessage { shop, npc: Some(menu.npc) });
            commands.entity(option.menu).insert(NeedsDespawned);
        }
        DialogueAction::ViewBounties => {
            page.set_if_neq(DialoguePage::Bounties);
        }
        DialogueAction::Back => {
            page.set_if_neq(DialoguePage::Greeting);
        }
        DialogueAction::Leave => {
            commands.entity(option.menu).insert(NeedsDespawned);
        }
    }
}

/// Closes the dialogue if the NPC goes away (despawned, unloaded, etc).
fn close_if_npc_gone(mut commands: Commands, q_menu: Query<(Entity, &ShopNpcMenu)>, q_shop_npc: Query<(), With<ShopNPC>>) {
    for (ent, menu) in q_menu.iter() {
        if !q_shop_npc.contains(menu.npc) {
            commands.entity(ent).insert(NeedsDespawned);
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (open_shop_npc_menu, build_shop_npc_menu, populate_dialogue_body, close_if_npc_gone)
            .chain()
            .before(UiSystemSet::PreDoUi)
            .run_if(in_state(GameState::Playing)),
    );
}
