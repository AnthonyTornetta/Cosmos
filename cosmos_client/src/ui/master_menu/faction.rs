use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*};
use cosmos_core::{
    ecs::{NeedsDespawned, sets::FixedUpdateSet},
    entities::player::Player,
    faction::{
        Faction, FactionId, FactionInvites, Factions,
        events::{
            PlayerAcceptFactionInvitation, PlayerCreateFactionMessage, PlayerCreateFactionMessageResponse, PlayerInviteToFactionMessage,
            PlayerLeaveFactionMessage,
        },
    },
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    state::GameState,
};

use crate::ui::{
    components::{
        button::{ButtonEvent, ButtonStyles, CosmosButton},
        modal::{
            Modal,
            confirm_modal::{ConfirmModal, ConfirmModalComplete},
            text_modal::{TextModal, TextModalComplete},
        },
        panel::{menu_button, text_font},
        text_input::InputType,
    },
    constants::{CONTROL_RADIUS, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW, PANEL_TEXT, SECTION_RADIUS},
    font::DefaultFont,
    hud::error::ShowInfoPopup,
};

/// One of the inset boxes the faction tab is split into
fn section(width: Option<f32>) -> (Node, BackgroundColor) {
    (
        Node {
            width: width.map(Val::Px).unwrap_or(Val::Auto),
            flex_grow: if width.is_some() { 0.0 } else { 1.0 },
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0),
            padding: UiRect::all(Val::Px(20.0)),
            border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
            ..Default::default()
        },
        BackgroundColor(PANEL_INSET_BACKGROUND),
    )
}

/// A row in one of the lists (members, invites)
fn list_row() -> (Node, BackgroundColor) {
    (
        Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
        BackgroundColor(PANEL_ROW),
    )
}

/// A small button that fits in a [`list_row`]
fn row_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    let (btn, node) = menu_button(font, text, styles);
    (
        CosmosButton {
            text: btn.text.map(|(text, _, color)| (text, text_font(font, 17.0), color)),
            ..btn
        },
        Node {
            width: Val::Auto,
            height: Val::Px(38.0),
            padding: UiRect::horizontal(Val::Px(14.0)),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..node
        },
    )
}

/// The muted heading of a [`section`]
fn section_label(font: &DefaultFont, text: &str) -> impl Bundle {
    (Text::new(text), text_font(font, 17.0), TextColor(PANEL_MUTED_TEXT))
}

/// Lays out the sections side by side
fn sections_row() -> Node {
    Node {
        flex_grow: 1.0,
        min_height: Val::Px(0.0),
        column_gap: Val::Px(24.0),
        padding: UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(0.0), Val::Px(24.0)),
        ..Default::default()
    }
}

#[derive(Component)]
#[require(Node)]
pub struct FactionDisplay;

fn render_with_faction(p: &mut RelatedSpawnerCommands<ChildOf>, faction: &Faction, font: &DefaultFont) {
    p.spawn(sections_row()).with_children(|p| {
        p.spawn(section(Some(320.0))).with_children(|p| {
            p.spawn((
                Text::new(faction.name()),
                text_font(font, 28.0),
                TextColor(PANEL_TEXT),
                Node {
                    margin: UiRect::bottom(Val::Px(10.0)),
                    ..Default::default()
                },
            ));

            p.spawn(menu_button(font, "Invite to Faction", ButtonStyles::subtle()))
                .observe(on_invite_to_faction);
            p.spawn(menu_button(font, "Leave Faction", ButtonStyles::subtle_danger()))
                .observe(on_leave_faction);
        });

        p.spawn(section(None)).with_children(|p| {
            p.spawn(section_label(font, "Members"));

            for player in faction.players() {
                p.spawn(list_row()).with_children(|p| {
                    p.spawn((Text::new(player.name()), text_font(font, 19.0), TextColor(PANEL_TEXT)));
                });
            }
        });
    });
}

fn render_no_faction(p: &mut RelatedSpawnerCommands<ChildOf>, font: &DefaultFont, invites: Option<&FactionInvites>, factions: &Factions) {
    p.spawn(sections_row()).with_children(|p| {
        p.spawn(section(Some(320.0))).with_children(|p| {
            p.spawn((
                Text::new("You aren't in a faction."),
                text_font(font, 20.0),
                TextColor(PANEL_MUTED_TEXT),
                Node {
                    margin: UiRect::bottom(Val::Px(10.0)),
                    ..Default::default()
                },
            ));

            p.spawn(menu_button(font, "Create Faction", ButtonStyles::primary()))
                .observe(on_create_faction_click);
        });

        p.spawn((section(None), Name::new("Invites"))).with_children(|p| {
            p.spawn(section_label(font, "Faction Invites"));

            let invites = invites.into_iter().flat_map(|x| x.iter()).collect::<Vec<_>>();

            if invites.is_empty() {
                p.spawn((Text::new("No faction invites."), text_font(font, 19.0), TextColor(PANEL_MUTED_TEXT)));
                return;
            }

            for faction_invite in invites {
                let Some(faction) = factions.from_id(&faction_invite) else {
                    continue;
                };

                p.spawn((Name::new("Invite"), list_row())).with_children(|p| {
                    p.spawn((
                        Text::new(faction.name()),
                        text_font(font, 19.0),
                        TextColor(PANEL_TEXT),
                        Node {
                            flex_grow: 1.0,
                            ..Default::default()
                        },
                    ));

                    p.spawn((faction_invite, row_button(font, "Decline", ButtonStyles::subtle_danger())))
                        .observe(on_decline_invite);
                    p.spawn((faction_invite, row_button(font, "Join", ButtonStyles::primary())))
                        .observe(on_accept_invite);
                });
            }
        });
    });
}

#[derive(Component)]
struct RerenderFactionDisplay;

fn render_faction_display(
    mut commands: Commands,
    q_added_fac_display: Query<Entity, Or<(Added<RerenderFactionDisplay>, Added<FactionDisplay>)>>,
    q_faction: Query<&FactionId, With<LocalPlayer>>,
    q_invites: Query<&FactionInvites, With<LocalPlayer>>,
    font: Res<DefaultFont>,
    factions: Res<Factions>,
) {
    for ent in q_added_fac_display.iter() {
        commands
            .entity(ent)
            .remove::<RerenderFactionDisplay>()
            .despawn_related::<Children>()
            .insert((Name::new("Faction Display"),))
            .with_children(|p| {
                if let Ok(fac_id) = q_faction.single() {
                    let Some(fac) = factions.from_id(fac_id) else {
                        render_no_faction(p, &font, q_invites.single().ok(), &factions);
                        error!("Missing faction for faction id {fac_id:?}!");
                        return;
                    };

                    render_with_faction(p, fac, &font);
                } else {
                    render_no_faction(p, &font, q_invites.single().ok(), &factions);
                }
            });
    }
}

#[derive(Component)]
struct FactionNameBox;

fn on_create_faction_click(_trigger: On<ButtonEvent>, q_faction_box: Query<Entity, With<FactionNameBox>>, mut commands: Commands) {
    if q_faction_box.iter().next().is_some() {
        return;
    }

    commands
        .spawn((
            FactionNameBox,
            Name::new("Faction Name Box"),
            Modal {
                title: "Faction Name".into(),
            },
            TextModal {
                input_type: InputType::Text { max_length: Some(30) },
                ..Default::default()
            },
        ))
        .observe(
            |ev: On<TextModalComplete>, mut nevw_create_faction: NettyMessageWriter<PlayerCreateFactionMessage>| {
                nevw_create_faction.write(PlayerCreateFactionMessage {
                    faction_name: ev.text.clone(),
                });

                info!("Sending create for {ev:?}");
            },
        );
}

fn get_faction_response(
    mut nevr_create_response: MessageReader<PlayerCreateFactionMessageResponse>,
    q_faction_name_box: Query<Entity, With<FactionNameBox>>,
    mut errors: MessageWriter<ShowInfoPopup>,
    mut commands: Commands,
) {
    for ev in nevr_create_response.read() {
        match ev {
            PlayerCreateFactionMessageResponse::NameTaken => {
                errors.write(ShowInfoPopup::error("Faction name already taken."));
            }
            PlayerCreateFactionMessageResponse::ServerError => {
                errors.write(ShowInfoPopup::error("Something bad happened - check server logs."));
            }
            PlayerCreateFactionMessageResponse::NameTooLong => {
                errors.write(ShowInfoPopup::error("Faction name too long."));
            }
            PlayerCreateFactionMessageResponse::AlreadyInFaction => {
                errors.write(ShowInfoPopup::error("You cannot create a faction while being in one."));
            }
            PlayerCreateFactionMessageResponse::Success => {
                let Ok(modal) = q_faction_name_box.single() else {
                    return;
                };

                commands.entity(modal).insert(NeedsDespawned);
            }
        }
    }
}

fn on_leave_faction(_trigger: On<ButtonEvent>, mut commands: Commands) {
    commands
        .spawn((
            Modal {
                title: "Leave Faction".into(),
            },
            ConfirmModal {
                prompt: "Are you sure you want to leave your faction?".into(),
                ..Default::default()
            },
        ))
        .observe(
            |ev: On<ConfirmModalComplete>, mut nevw_leave_faction: NettyMessageWriter<PlayerLeaveFactionMessage>| {
                if !ev.confirmed {
                    return;
                }

                nevw_leave_faction.write_default();
            },
        );
}

/*
on_create_faction,
on_leave_faction,
on_invite_player,
on_accept_invite,
* */

fn on_change_faction(
    mut removed_comps: RemovedComponents<FactionId>,
    q_local_player: Query<(), With<LocalPlayer>>,
    q_local_faction_changed: Query<(), (With<LocalPlayer>, Changed<FactionId>)>,
    q_rendered_ui: Query<Entity, With<FactionDisplay>>,
    factions: Res<Factions>,
    mut commands: Commands,
) {
    let re_render =
        // WARNING: By re-rendering on all [`Factions`] changes, we can cause issues if multiple
        // players are editing unrelated (and related) factions. I don't feel like fixing this rn,
        // so too bad.
        factions.is_changed() || !q_local_faction_changed.is_empty() || removed_comps.read().any(|x| q_local_player.contains(x));

    if re_render {
        let Ok(render_ui) = q_rendered_ui.single() else {
            return;
        };

        commands.entity(render_ui).insert(RerenderFactionDisplay);
    }
}

fn on_invite_to_faction(_trigger: On<ButtonEvent>, mut commands: Commands) {
    commands
        .spawn((
            Name::new("Faction Name Box"),
            Modal {
                title: "Invite to Faction".into(),
            },
            TextModal {
                input_type: InputType::Text { max_length: Some(30) },
                prompt: "Enter Player Name".into(),
                ..Default::default()
            },
        ))
        .observe(
            |trigger: On<TextModalComplete>,
             q_players: Query<(Entity, &Player, Has<FactionId>), Without<LocalPlayer>>,
             mut nevw_invite: NettyMessageWriter<PlayerInviteToFactionMessage>,
             mut popups: MessageWriter<ShowInfoPopup>| {
                let player_name = trigger.text.trim();
                let lower = player_name.to_lowercase();

                if let Some((ent, _, in_fac)) = q_players.iter().find(|(_, p, _)| p.name().to_lowercase().trim() == lower) {
                    if in_fac {
                        popups.write(ShowInfoPopup::error(format!("Player {player_name} is already in a faction.")));
                    } else {
                        nevw_invite.write(PlayerInviteToFactionMessage { inviting: ent });
                        popups.write(ShowInfoPopup::success(format!("Sent faction invite to {player_name}!")));
                    }
                } else {
                    popups.write(ShowInfoPopup::error(format!("Player {player_name} not found.")));
                }
            },
        );
}

fn on_accept_invite(
    ev: On<ButtonEvent>,
    q_fac_id: Query<&FactionId>,
    mut nevw_accept_invite: NettyMessageWriter<PlayerAcceptFactionInvitation>,
) {
    let Ok(fac) = q_fac_id.get(ev.0) else {
        return;
    };

    nevw_accept_invite.write(PlayerAcceptFactionInvitation { faction_id: *fac });
}

fn on_decline_invite(
    ev: On<ButtonEvent>,
    q_fac_id: Query<&FactionId>,
    mut nevw_accept_invite: NettyMessageWriter<PlayerAcceptFactionInvitation>,
) {
    let Ok(fac) = q_fac_id.get(ev.0) else {
        return;
    };

    nevw_accept_invite.write(PlayerAcceptFactionInvitation { faction_id: *fac });
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        on_change_faction.run_if(in_state(GameState::Playing)).in_set(FixedUpdateSet::Main),
    )
    .add_systems(
        Update,
        (render_faction_display, get_faction_response)
            .chain()
            .run_if(in_state(GameState::Playing)),
    );
}
