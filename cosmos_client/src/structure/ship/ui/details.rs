use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*};
use cosmos_core::{
    faction::{
        Faction, FactionId, Factions,
        events::{FactionSwapAction, SwapToPlayerFactionMessage},
    },
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    prelude::Ship,
    state::GameState,
};

use crate::ui::{
    components::button::{ButtonEvent, ButtonStyles, CosmosButton},
    constants::{CONTROL_RADIUS, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_TEXT, SECTION_RADIUS},
    font::DefaultFont,
};

#[derive(Component)]
#[require(Node)]
pub(super) struct ShipDetailsUi(Entity);

impl ShipDetailsUi {
    pub fn new(ship_ent: Entity) -> Self {
        Self(ship_ent)
    }
}

#[derive(Component)]
struct FactionButton {
    ship_ent: Entity,
}

fn render_ui(
    p: &mut RelatedSpawnerCommands<ChildOf>,
    q_faction: &Query<&FactionId>,
    factions: &Factions,
    font: &DefaultFont,
    ship_ent: Entity,
    local_faction: Option<&Faction>,
) {
    let faction = q_faction.get(ship_ent).ok().and_then(|x| factions.from_id(x));

    let text_font = |size: f32| TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    };

    p.spawn(Node {
        flex_direction: FlexDirection::Column,
        padding: UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(0.0), Val::Px(24.0)),
        ..Default::default()
    })
    .with_children(|p| {
        p.spawn((
            Name::new("Faction"),
            BackgroundColor(PANEL_INSET_BACKGROUND),
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(16.0),
                padding: UiRect::all(Val::Px(16.0)),
                border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn(Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn((Text::new("Faction"), text_font(16.0), TextColor(PANEL_MUTED_TEXT)));
                p.spawn((
                    Name::new("Faction Text"),
                    Text::new(faction.map(|f| f.name().to_owned()).unwrap_or_else(|| "None".to_owned())),
                    text_font(22.0),
                    TextColor(if faction.is_some() { PANEL_TEXT } else { PANEL_MUTED_TEXT }),
                ));
            });

            if let Some(local_faction) = local_faction {
                let in_local_faction = faction.map(|x| x.id() == local_faction.id()).unwrap_or(false);

                p.spawn((
                    Name::new("Faction Button"),
                    CosmosButton {
                        text: Some((
                            if in_local_faction { "Remove Faction" } else { "Set Faction" }.into(),
                            text_font(18.0),
                            TextColor(PANEL_TEXT),
                        )),
                        button_styles: Some(if in_local_faction {
                            ButtonStyles::subtle()
                        } else {
                            ButtonStyles::primary()
                        }),
                        ..Default::default()
                    },
                    Node {
                        height: Val::Px(44.0),
                        padding: UiRect::horizontal(Val::Px(18.0)),
                        flex_shrink: 0.0,
                        border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                        ..Default::default()
                    },
                    FactionButton { ship_ent },
                ))
                .observe(on_change_faction);
            }
        });
    });
}

pub(super) fn attach_ui(
    mut commands: Commands,
    mut q_needs_ship_systems_ui: Query<(Entity, &ShipDetailsUi, &mut Node), Changed<ShipDetailsUi>>,
    q_faction: Query<&FactionId>,
    factions: Res<Factions>,
    font: Res<DefaultFont>,
    q_local_faction: Query<&FactionId, With<LocalPlayer>>,
) {
    for (ent, ui, mut node) in q_needs_ship_systems_ui.iter_mut() {
        let local_fac = q_local_faction.single().ok().and_then(|x| factions.from_id(x));

        node.flex_direction = FlexDirection::Column;

        commands
            .entity(ent)
            .insert((Name::new("Ship Details"),))
            .despawn_related::<Children>()
            .with_children(|p| render_ui(p, &q_faction, &factions, &font, ui.0, local_fac));
    }
}

fn on_change_faction(
    ev: On<ButtonEvent>,
    q_faction_id: Query<(), With<FactionId>>,
    mut nevw_set_faction: NettyMessageWriter<SwapToPlayerFactionMessage>,
    q_faction_button: Query<&FactionButton>,
) {
    let fac_button = q_faction_button.get(ev.0).unwrap();
    let action = if q_faction_id.contains(fac_button.ship_ent) {
        FactionSwapAction::RemoveFaction
    } else {
        FactionSwapAction::AssignToSelfFaction
    };

    info!("Change faction for {:?} ({action:?})", fac_button.ship_ent);

    nevw_set_faction.write(SwapToPlayerFactionMessage {
        action,
        to_swap: fac_button.ship_ent,
    });
}

fn change_ship_faction_id(
    mut removed_faction_id: RemovedComponents<FactionId>,
    q_changed_faction: Query<Entity, (Changed<FactionId>, With<Ship>)>,
    mut q_active_ui: Query<&mut ShipDetailsUi>,
) {
    for ship_ent in q_changed_faction.iter().chain(removed_faction_id.read()) {
        let Some(mut details) = q_active_ui.iter_mut().find(|x| x.0 == ship_ent) else {
            continue;
        };

        // Triggers re-render
        details.set_changed();
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (change_ship_faction_id, attach_ui).chain().run_if(in_state(GameState::Playing)),
    );
}
