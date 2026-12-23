//! Quest-related UI menu
//!
//! A list of the player's quests, and the details of the selected one.

use bevy::{picking::hover::PickingInteraction, prelude::*};
use cosmos_core::{
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    quest::{ActiveQuest, OngoingQuest, OngoingQuestId, OngoingQuests, Quest, SetActiveQuestMessage},
    registry::Registry,
    state::GameState,
};

use crate::{
    lang::Lang,
    ui::{
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            panel::{divider, menu_button, text_font},
            scrollable_container::ScrollBox,
        },
        constants::{
            CHECK, CONTROL_RADIUS, CREDITS_COLOR, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_ROW,
            PANEL_ROW_HOVER, PANEL_SELECTED, PANEL_TEXT, POSITIVE_COLOR, SECTION_RADIUS,
        },
        font::DefaultFont,
        format::{format_credits, format_number},
    },
};

#[derive(Component)]
#[require(Node)]
/// Will render the default Quest UI on this Node entity
pub struct QuestDisplay;

#[derive(Component, Debug, Default, PartialEq, Eq)]
/// The quest whose details are shown
struct SelectedQuest(Option<OngoingQuestId>);

#[derive(Component, Debug, Default, PartialEq, Eq)]
/// The quest being tracked on the HUD, the last time the details were drawn
struct ShownActiveQuest(Option<OngoingQuestId>);

#[derive(Component)]
struct QuestRow {
    ui: Entity,
    quest: OngoingQuestId,
}

#[derive(Component)]
/// Shown on a [`QuestRow`] when that quest is tracked on the HUD
struct TrackedLabel(OngoingQuestId);

#[derive(Component)]
struct QuestDetails(Entity);

#[derive(Component)]
struct TrackButton(Entity);

/// What the active (tracked) quest should become when the track button is pressed for `selected`.
///
/// Pressing it on the tracked quest stops tracking it.
fn toggled_active_quest(selected: OngoingQuestId, active: Option<OngoingQuestId>) -> Option<OngoingQuestId> {
    if active == Some(selected) { None } else { Some(selected) }
}

/// Builds the whole display. Done when it's added, and whenever the player's quests change.
fn render_quest_display(
    mut commands: Commands,
    default_font: Res<DefaultFont>,
    q_quests: Query<(&OngoingQuests, Option<&ActiveQuest>), With<LocalPlayer>>,
    q_changed_quests: Query<(), (With<LocalPlayer>, Changed<OngoingQuests>)>,
    quests: Res<Registry<Quest>>,
    lang: Res<Lang<Quest>>,
    q_ui: Query<(Entity, Option<&SelectedQuest>, Ref<QuestDisplay>)>,
) {
    let quests_changed = !q_changed_quests.is_empty();
    let font = default_font.as_ref();

    for (ui, selected, display) in q_ui.iter() {
        if !display.is_added() && !quests_changed {
            continue;
        }

        let (ongoing_quests, active_quest) = q_quests
            .single()
            .map(|x| (x.0.iter().collect::<Vec<_>>(), x.1.map(|x| x.0)))
            .unwrap_or_default();

        // Keep the selection if that quest is still around, otherwise show the tracked quest.
        let selected = selected
            .and_then(|x| x.0)
            .filter(|id| ongoing_quests.iter().any(|q| q.ongoing_id() == *id))
            .or(active_quest)
            .or(ongoing_quests.first().map(|q| q.ongoing_id()));

        let mut ecmds = commands.entity(ui);
        ecmds
            .despawn_related::<Children>()
            .insert((
                SelectedQuest(selected),
                // Forces the details to be drawn
                ShownActiveQuest(None),
            ))
            .entry::<Node>()
            .and_modify(|mut node| {
                node.column_gap = Val::Px(24.0);
                node.padding = UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(0.0), Val::Px(24.0));
                node.min_height = Val::Px(0.0);
            });

        ecmds.with_children(|p| {
            if ongoing_quests.is_empty() {
                p.spawn((
                    Text::new("No active missions. Hopefully a merchant will give you one soon."),
                    text_font(font, 20.0),
                    TextColor(PANEL_MUTED_TEXT),
                ));
                return;
            }

            p.spawn((
                Name::new("Quest List"),
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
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
                        for ongoing in ongoing_quests.iter() {
                            quest_row(p, ui, ongoing, &quests, &lang, font);
                        }
                    });
                });
            });

            p.spawn((
                Name::new("Quest Details"),
                QuestDetails(ui),
                BackgroundColor(PANEL_INSET_BACKGROUND),
                Node {
                    width: Val::Px(440.0),
                    min_width: Val::Px(260.0),
                    flex_shrink: 1.0,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    padding: UiRect::all(Val::Px(22.0)),
                    border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                    ..Default::default()
                },
            ));
        });
    }
}

fn quest_row(
    p: &mut ChildSpawnerCommands,
    ui: Entity,
    ongoing: &OngoingQuest,
    quests: &Registry<Quest>,
    lang: &Lang<Quest>,
    font: &DefaultFont,
) {
    let Some(quest) = quests.try_from_numeric_id(ongoing.quest_id()) else {
        return;
    };

    p.spawn((
        Name::new("Quest UI Entry"),
        QuestRow {
            ui,
            quest: ongoing.ongoing_id(),
        },
        CosmosButton::default(),
        BackgroundColor(PANEL_ROW),
        BorderColor::all(Color::NONE),
        Node {
            padding: UiRect::axes(Val::Px(14.0), Val::Px(12.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
    ))
    .observe(on_click_quest_row)
    .with_children(|p| {
        // Buttons center their children, so everything goes in one full-width column
        p.spawn((
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..Default::default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    ..Default::default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(lang.get_name_or_unlocalized(quest)),
                    text_font(font, 20.0),
                    TextColor(PANEL_TEXT),
                    Pickable::IGNORE,
                ));

                p.spawn((
                    TrackedLabel(ongoing.ongoing_id()),
                    Text::new("TRACKED"),
                    text_font(font, 14.0),
                    TextColor(PANEL_ACCENT),
                    Visibility::Hidden,
                    Pickable::IGNORE,
                ));
            });

            if let Some((done, total)) = objective_progress(ongoing) {
                p.spawn((
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                    Node {
                        height: Val::Px(4.0),
                        border_radius: BorderRadius::MAX,
                        ..Default::default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|p| {
                    p.spawn((
                        BackgroundColor(PANEL_ACCENT),
                        Node {
                            width: Val::Percent(done as f32 / total as f32 * 100.0),
                            border_radius: BorderRadius::MAX,
                            ..Default::default()
                        },
                        Pickable::IGNORE,
                    ));
                });
            }
        });
    });
}

/// How many objectives (subquests) are done, out of how many there are
fn objective_progress(ongoing: &OngoingQuest) -> Option<(usize, usize)> {
    let subquests = ongoing.subquests()?;
    let total = subquests.iter().count();
    if total == 0 {
        return None;
    }
    Some((subquests.iter().filter(|x| x.completed()).count(), total))
}

fn on_click_quest_row(ev: On<ButtonEvent>, q_row: Query<&QuestRow>, mut q_selected: Query<&mut SelectedQuest>) {
    let Ok(row) = q_row.get(ev.0) else {
        return;
    };

    if let Ok(mut selected) = q_selected.get_mut(row.ui) {
        selected.set_if_neq(SelectedQuest(Some(row.quest)));
    }
}

fn on_click_track(
    ev: On<ButtonEvent>,
    q_track: Query<&TrackButton>,
    q_selected: Query<&SelectedQuest>,
    q_active: Query<Option<&ActiveQuest>, With<LocalPlayer>>,
    mut nevw_set_active: NettyMessageWriter<SetActiveQuestMessage>,
) {
    let Ok(track) = q_track.get(ev.0) else {
        return;
    };

    let Some(selected) = q_selected.get(track.0).ok().and_then(|x| x.0) else {
        return;
    };

    let active = q_active.single().ok().flatten().map(|x| x.0);
    nevw_set_active.write(SetActiveQuestMessage {
        quest: toggled_active_quest(selected, active),
    });
}

/// Redraws the details panel when the selection or tracked quest changes
fn render_quest_details(
    mut commands: Commands,
    default_font: Res<DefaultFont>,
    q_quests: Query<(&OngoingQuests, Option<&ActiveQuest>), With<LocalPlayer>>,
    quests: Res<Registry<Quest>>,
    lang: Res<Lang<Quest>>,
    mut q_ui: Query<(Ref<SelectedQuest>, &mut ShownActiveQuest)>,
    q_details: Query<(Entity, &QuestDetails)>,
    mut q_tracked_labels: Query<(&TrackedLabel, &mut Visibility)>,
) {
    let Ok((ongoing_quests, active_quest)) = q_quests.single() else {
        return;
    };
    let active_quest = active_quest.map(|x| x.0);
    let font = default_font.as_ref();

    for (details_ent, details) in q_details.iter() {
        let Ok((selected, mut shown_active)) = q_ui.get_mut(details.0) else {
            continue;
        };

        if !selected.is_changed() && shown_active.0 == active_quest {
            continue;
        }
        shown_active.0 = active_quest;

        for (label, mut visibility) in q_tracked_labels.iter_mut() {
            visibility.set_if_neq(if Some(label.0) == active_quest {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }

        let Some(ongoing) = selected.0.and_then(|id| ongoing_quests.from_id(&id)) else {
            continue;
        };
        let Some(quest) = quests.try_from_numeric_id(ongoing.quest_id()) else {
            continue;
        };
        let tracked = active_quest == Some(ongoing.ongoing_id());

        commands.entity(details_ent).despawn_related::<Children>().with_children(|p| {
            p.spawn((
                Text::new(lang.get_name_or_unlocalized(quest)),
                text_font(font, 28.0),
                TextColor(PANEL_TEXT),
            ));

            if !quest.description.is_empty() {
                p.spawn((Text::new(&quest.description), text_font(font, 17.0), TextColor(PANEL_MUTED_TEXT)));
            }

            let detail_row = |p: &mut ChildSpawnerCommands, name: &str, value: String, color: Color| {
                p.spawn(Node {
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: Val::Px(12.0),
                    ..Default::default()
                })
                .with_children(|p| {
                    p.spawn((Text::new(name), text_font(font, 18.0), TextColor(PANEL_MUTED_TEXT)));
                    p.spawn((Text::new(value), text_font(font, 18.0), TextColor(color)));
                });
            };

            if let Some(loc) = ongoing.details.location {
                detail_row(p, "Location", format!("({})", loc.sector), PANEL_TEXT);
            }
            if let Some(payout) = ongoing.details.payout {
                detail_row(p, "Reward", format_credits(payout.get() as u64), CREDITS_COLOR);
            }

            if let Some(subquests) = ongoing.subquests().filter(|x| x.iter().next().is_some()) {
                p.spawn(divider());
                p.spawn((Text::new("Objectives"), text_font(font, 17.0), TextColor(PANEL_MUTED_TEXT)));

                for sub in subquests.iter() {
                    let Some(sub_quest) = quests.try_from_numeric_id(sub.quest_id()) else {
                        continue;
                    };
                    objective_row(p, font, lang.get_name_or_unlocalized(sub_quest), sub);
                }
            } else if ongoing.max_progress() > 1 {
                detail_row(
                    p,
                    "Progress",
                    format!(
                        "{} / {}",
                        format_number(ongoing.progress() as u64),
                        format_number(ongoing.max_progress() as u64)
                    ),
                    PANEL_TEXT,
                );
            }

            p.spawn(Node {
                flex_grow: 1.0,
                ..Default::default()
            });

            let (styles, text) = if tracked {
                (ButtonStyles::subtle(), "Stop Tracking")
            } else {
                (ButtonStyles::primary(), "Track on HUD")
            };
            let (btn, node) = menu_button(font, text, styles);
            p.spawn((
                TrackButton(details.0),
                btn,
                Node {
                    height: Val::Px(52.0),
                    ..node
                },
            ))
            .observe(on_click_track);
        });
    }
}

fn objective_row(p: &mut ChildSpawnerCommands, font: &DefaultFont, name: &str, sub: &OngoingQuest) {
    let done = sub.completed();

    p.spawn(Node {
        align_items: AlignItems::Center,
        column_gap: Val::Px(12.0),
        ..Default::default()
    })
    .with_children(|p| {
        p.spawn((
            BackgroundColor(if done { POSITIVE_COLOR } else { Color::NONE }),
            BorderColor::all(if done { POSITIVE_COLOR } else { PANEL_ACCENT }),
            Node {
                width: Val::Px(24.0),
                height: Val::Px(24.0),
                flex_shrink: 0.0,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            if done {
                p.spawn((Text::new(CHECK), text_font(font, 15.0), TextColor(PANEL_BACKGROUND)));
            }
        });

        p.spawn((
            Text::new(name),
            text_font(font, 18.0),
            TextColor(if done { PANEL_MUTED_TEXT } else { PANEL_TEXT }),
        ));
    });
}

fn style_quest_rows(
    q_selected: Query<&SelectedQuest>,
    mut q_rows: Query<(&QuestRow, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor)>,
) {
    for (row, interaction, mut bg, mut border) in q_rows.iter_mut() {
        let Ok(selected) = q_selected.get(row.ui) else {
            continue;
        };
        let hovered = interaction.is_some_and(|i| *i != PickingInteraction::None);

        let (bg_color, border_color) = if selected.0 == Some(row.quest) {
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

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (render_quest_display, render_quest_details, style_quest_rows)
            .chain()
            .run_if(in_state(GameState::Playing)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_a_quest_replaces_the_tracked_one_and_pressing_again_untracks() {
        let first = OngoingQuest::new(&Quest::new("test:first", "First quest"), Default::default(), 1).ongoing_id();
        let second = OngoingQuest::new(&Quest::new("test:second", "Second quest"), Default::default(), 1).ongoing_id();

        assert_eq!(toggled_active_quest(first, None), Some(first));
        // Switching tracked quests is a single replacement, never a "stop tracking" first
        assert_eq!(toggled_active_quest(second, Some(first)), Some(second));
        assert_eq!(toggled_active_quest(first, Some(second)), Some(first));
        assert_eq!(toggled_active_quest(first, Some(first)), None);
    }
}
