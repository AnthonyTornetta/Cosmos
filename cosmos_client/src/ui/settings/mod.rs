//! Handles the rendering of the settings UI

use bevy::{platform::collections::HashMap, prelude::*};
use cosmos_core::registry::{Registry, identifiable::Identifiable};

use crate::{
    input::inputs::{ControlType, CosmosInputHandler, CosmosInputs, InputChecker, InputHandler},
    lang::Lang,
    settings::{Setting, SettingCategory, SettingConstraint, SettingData},
    ui::{
        components::{
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            panel::{panel, panel_header_with_close, text_font},
            scrollable_container::ScrollBox,
            text_input::{InputType, InputValue, TextInput},
        },
        constants::{CONTROL_RADIUS, PANEL_ACCENT, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_TEXT, SECTION_RADIUS},
        reactivity::{BindValue, BindValues, ReactableFields, ReactableValue},
    },
};

use super::{
    UiSystemSet,
    components::{
        slider::{Slider, SliderValue},
        tabbed_view::{Tab, TabbedView},
    },
    font::DefaultFont,
    reactivity::add_reactable_type,
};

/// Width of the name column of a setting
const LABEL_WIDTH: f32 = 220.0;
/// Width of the box showing a slider's value
const VALUE_WIDTH: f32 = 64.0;

#[derive(Component)]
/// Add this to a UI NodeBundle when you need a settings screen added to it
pub struct NeedsSettingsAdded;

#[derive(Debug, Reflect, Clone, Component)]
struct SettingControlValue {
    input: CosmosInputs,
    value: Option<ControlType>,
}

#[derive(Debug, Reflect, Clone, PartialEq, Eq, Component)]
struct WrittenSetting {
    value: String,
    setting_id: u16,
}

impl ReactableValue for WrittenSetting {
    fn as_value(&self) -> String {
        self.value.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.value = new_value.to_owned()
    }
}

#[derive(Component)]
struct SettingsMenu;

#[derive(Component)]
struct ListeningNextInput(bool);

fn create_settings_screen(
    mut commands: Commands,
    q_ui_root: Query<Entity, (Without<SettingsMenu>, With<NeedsSettingsAdded>)>,
    settings: Res<Registry<Setting>>,
    lang: Res<Lang<Setting>>,
    mut q_style: Query<&mut Node, With<NeedsSettingsAdded>>,
    default_font: Res<DefaultFont>,
    controls: Res<CosmosInputHandler>,
) {
    let Ok(main_menu_root) = q_ui_root.single() else {
        return;
    };

    q_style
        .get_mut(main_menu_root)
        .expect("Attempted to insert settings menu into non-UI element")
        .flex_direction = FlexDirection::Column;

    let font = default_font.as_ref();

    commands.entity(main_menu_root).insert(SettingsMenu).with_children(|p| {
        let (node, bg, border) = panel(860.0);
        p.spawn((
            Name::new("Settings Panel"),
            Node {
                height: Val::Px(700.0),
                ..node
            },
            bg,
            border,
        ))
        .with_children(|p| {
            panel_header_with_close(
                p,
                font,
                "Settings",
                |ev: On<ButtonEvent>, mut evw_settings_cancel: MessageWriter<SettingsCancelButtonMessage>| {
                    evw_settings_cancel.write(SettingsCancelButtonMessage(ev.0));
                },
            );

            p.spawn((
                TabbedView {
                    body_styles: Node {
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                create_general_tab(&settings, &lang, font, p);
                create_controls_tab(&controls, font, p);
            });

            p.spawn((
                Name::new("Footer"),
                Node {
                    justify_content: JustifyContent::FlexEnd,
                    column_gap: Val::Px(10.0),
                    flex_shrink: 0.0,
                    padding: UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(18.0), Val::Px(22.0)),
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                p.spawn(footer_button(font, "Cancel", ButtonStyles::subtle())).observe(
                    |ev: On<ButtonEvent>, mut evw_settings_cancel: MessageWriter<SettingsCancelButtonMessage>| {
                        evw_settings_cancel.write(SettingsCancelButtonMessage(ev.0));
                    },
                );

                p.spawn(footer_button(font, "Done", ButtonStyles::primary())).observe(done_clicked);
            });
        });
    });
}

fn footer_button(font: &DefaultFont, text: &str, styles: ButtonStyles) -> (CosmosButton, Node) {
    (
        CosmosButton {
            text: Some((text.into(), text_font(font, 20.0), TextColor(PANEL_TEXT))),
            button_styles: Some(styles),
            ..Default::default()
        },
        Node {
            height: Val::Px(50.0),
            min_width: Val::Px(130.0),
            padding: UiRect::horizontal(Val::Px(28.0)),
            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
            ..Default::default()
        },
    )
}

/// The inset, scrollable area a tab's contents go in. `contents` builds the contents.
fn spawn_tab(p: &mut ChildSpawnerCommands, name: &str, contents: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn((
        Tab::new(name),
        BackgroundColor(PANEL_INSET_BACKGROUND),
        Node {
            flex_grow: 1.0,
            min_height: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            margin: UiRect::horizontal(Val::Px(24.0)),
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
                row_gap: Val::Px(14.0),
                padding: UiRect::axes(Val::Px(16.0), Val::Px(12.0)),
                ..Default::default()
            })
            .with_children(contents);
        });
    });
}

/// The small label above a group of settings
fn group_label(p: &mut ChildSpawnerCommands, font: &DefaultFont, text: &str, first: bool) {
    p.spawn((
        Text::new(text.to_uppercase()),
        text_font(font, 14.0),
        TextColor(PANEL_ACCENT),
        Node {
            margin: UiRect::top(Val::Px(if first { 0.0 } else { 10.0 })),
            ..Default::default()
        },
    ));
}

/// "OpenShipConfiguration" -> "Open Ship Configuration"
fn input_display_name(input: CosmosInputs) -> String {
    let debug_name = format!("{input:?}");
    let mut result = String::new();
    let mut prev: Option<char> = None;

    for c in debug_name.chars() {
        let starts_word =
            prev.is_some_and(|prev| (c.is_uppercase() && !prev.is_uppercase()) || (c.is_ascii_digit() && !prev.is_ascii_digit()));
        if starts_word {
            result.push(' ');
        }
        result.push(c);
        prev = Some(c);
    }

    result
}

fn create_general_tab(settings: &Registry<Setting>, lang: &Lang<Setting>, font: &DefaultFont, p: &mut ChildSpawnerCommands) {
    let mut categorized_settings: HashMap<SettingCategory, Vec<(&Setting, &str)>> = HashMap::default();
    for setting in settings.iter() {
        let unlocalized_name = setting.unlocalized_name();

        categorized_settings
            .entry(setting.setting_category)
            .or_default()
            .push((setting, lang.get_name_from_id(unlocalized_name).unwrap_or(unlocalized_name)));
    }

    let mut categorized_settings = categorized_settings
        .into_iter()
        .collect::<Vec<(SettingCategory, Vec<(&Setting, &str)>)>>();

    categorized_settings.sort_by_key(|a| a.0);

    spawn_tab(p, "General", |p| {
        for (i, (category, mut settings)) in categorized_settings.into_iter().enumerate() {
            let category_display_name = match category {
                SettingCategory::Graphics => "Graphics",
                SettingCategory::Mouse => "Mouse",
                SettingCategory::Audio => "Audio",
            };

            group_label(p, font, category_display_name, i == 0);

            settings.sort_by_key(|(_, x)| x.to_lowercase());

            for (setting, display_name) in settings {
                p.spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(20.0),
                    ..Default::default()
                })
                .with_children(|p| {
                    let input_value = match &setting.data {
                        SettingData::I32(f) => format!("{f}"),
                        SettingData::String(s) => s.to_owned(),
                    };

                    let data_ent = p
                        .spawn((
                            WrittenSetting {
                                setting_id: setting.id(),
                                value: input_value.clone(),
                            },
                            Text::new(display_name),
                            text_font(font, 19.0),
                            TextColor(PANEL_TEXT),
                            Node {
                                width: Val::Px(LABEL_WIDTH),
                                flex_shrink: 0.0,
                                ..Default::default()
                            },
                        ))
                        .id();

                    match setting.constraint {
                        None => {
                            p.spawn((
                                BindValues::single(BindValue::<WrittenSetting>::new(data_ent, ReactableFields::Value)),
                                text_font(font, 19.0),
                                TextColor(PANEL_TEXT),
                                TextInput {
                                    input_type: match &setting.data {
                                        SettingData::I32(_) => InputType::Integer {
                                            min: i32::MIN as i64,
                                            max: i32::MAX as i64,
                                        },
                                        SettingData::String(_) => InputType::Text { max_length: None },
                                    },
                                    ..Default::default()
                                },
                                InputValue::new(input_value),
                                BorderColor::all(PANEL_DIVIDER),
                                BackgroundColor(PANEL_INSET_BACKGROUND),
                                Node {
                                    flex_grow: 1.0,
                                    border: UiRect::all(Val::Px(1.0)),
                                    padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                    ..Default::default()
                                },
                            ));
                        }
                        Some(SettingConstraint::I32 { min, max }) => {
                            let SettingData::I32(value) = setting.data else {
                                panic!("Cannot have f32 constraint for non-f32 value!");
                            };

                            p.spawn((
                                BindValues::single(BindValue::<WrittenSetting>::new(data_ent, ReactableFields::Value)),
                                SliderValue::new(value as i64),
                                Slider {
                                    min: min as i64,
                                    max: max as i64,
                                    ..Default::default()
                                },
                                Node {
                                    flex_grow: 1.0,
                                    ..Default::default()
                                },
                            ));

                            p.spawn((
                                BackgroundColor(PANEL_INSET_BACKGROUND),
                                Node {
                                    width: Val::Px(VALUE_WIDTH),
                                    flex_shrink: 0.0,
                                    justify_content: JustifyContent::FlexEnd,
                                    padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                                    border_radius: BorderRadius::all(Val::Px(6.0)),
                                    ..Default::default()
                                },
                            ))
                            .with_children(|p| {
                                p.spawn((
                                    BindValues::single(BindValue::<WrittenSetting>::new(data_ent, ReactableFields::Text { section: 0 })),
                                    Text::new(format!("{value}")),
                                    text_font(font, 19.0),
                                    TextColor(PANEL_TEXT),
                                ));
                            });
                        }
                    }
                });
            }
        }
    });
}

fn create_controls_tab(controls: &CosmosInputHandler, font: &DefaultFont, p: &mut ChildSpawnerCommands) {
    let mut inputs = controls.iter().filter(|(x, _)| **x != CosmosInputs::Pause).collect::<Vec<_>>();
    inputs.sort_by_key(|x| *x.0);

    spawn_tab(p, "Controls", |p| {
        for (input, mapping) in inputs {
            p.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(20.0),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn((
                    Text::new(input_display_name(*input)),
                    text_font(font, 19.0),
                    TextColor(PANEL_TEXT),
                    Node {
                        flex_grow: 1.0,
                        ..Default::default()
                    },
                ));

                p.spawn((
                    CosmosButton {
                        text: Some(("".to_owned(), text_font(font, 18.0), TextColor(PANEL_TEXT))),
                        button_styles: Some(ButtonStyles::subtle()),
                        ..Default::default()
                    },
                    SettingControlValue {
                        input: *input,
                        value: *mapping,
                    },
                    Node {
                        width: Val::Px(220.0),
                        height: Val::Px(42.0),
                        flex_shrink: 0.0,
                        border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                        ..Default::default()
                    },
                ))
                .observe(click_settings_button);
            });
        }
    });
}

fn click_settings_button(
    ev: On<ButtonEvent>,
    mut commands: Commands,
    q_next_input: Query<(), With<ListeningNextInput>>,
    mut q_button: Query<&mut CosmosButton>,
    mut clicked_this_frame: RemovedComponents<ListeningNextInput>,
) {
    if !q_next_input.is_empty() {
        return;
    }

    if clicked_this_frame.read().any(|x| x == ev.0) {
        // This means that setting the control to `mouse 1` won't immediately try to re-set it.
        return;
    }

    if let Ok(mut btn) = q_button.get_mut(ev.0) {
        let cur_val = btn.text.as_mut().unwrap();
        cur_val.0 = format!("> {} <", cur_val.0);
    }
    commands.entity(ev.0).insert(ListeningNextInput(false));
}

fn listen_for_inputs(
    mut q_listening: Query<(Entity, &mut SettingControlValue, &mut ListeningNextInput)>,
    mut commands: Commands,
    inputs: InputChecker,
) {
    if inputs.check_pressed(CosmosInputs::Pause) {
        for (ent, mut settings_val, _) in q_listening.iter_mut() {
            settings_val.value = None;
            commands.entity(ent).remove::<ListeningNextInput>();
        }
        return;
    }
    for (ent, mut settings_val, mut next_input) in q_listening.iter_mut() {
        if !next_input.0 {
            next_input.0 = true;
            continue;
        }
        if let Some(key) = inputs.any_key_released() {
            settings_val.value = Some(ControlType::Key(key));
            commands.entity(ent).remove::<ListeningNextInput>();
        } else if let Some(mouse) = inputs.any_mouse_released() {
            settings_val.value = Some(ControlType::Mouse(mouse));
            commands.entity(ent).remove::<ListeningNextInput>();
        }
    }
}

fn on_change_setting_value(mut q_changed_setting: Query<(&mut CosmosButton, &SettingControlValue), Changed<SettingControlValue>>) {
    for (mut btn, value) in q_changed_setting.iter_mut() {
        btn.text.as_mut().unwrap().0 = match value.value {
            None => "[None]".to_owned(),
            Some(c) => c.to_string(),
        }
    }
}

fn done_clicked(
    ev: On<ButtonEvent>,
    mut settings: ResMut<Registry<Setting>>,
    q_written_settings: Query<&WrittenSetting>,
    q_setting: Query<&SettingControlValue>,
    mut inputs: ResMut<CosmosInputHandler>,
    mut evw_done: MessageWriter<SettingsDoneButtonMessage>,
) {
    for written_setting in q_written_settings.iter() {
        let setting = settings.from_numeric_id_mut(written_setting.setting_id);

        match setting.data {
            SettingData::I32(_) => {
                let Ok(parsed) = written_setting.value.parse::<i32>() else {
                    warn!("Invalid i32 - {}", written_setting.value);
                    continue;
                };

                setting.data = SettingData::I32(parsed);
            }
            SettingData::String(_) => {
                setting.data = SettingData::String(written_setting.value.clone());
            }
        }
    }

    for control in q_setting.iter() {
        match control.value {
            None => {
                inputs.remove_control(control.input);
            }
            Some(ControlType::Mouse(m)) => {
                inputs.set_mouse_button(control.input, m);
            }
            Some(ControlType::Key(k)) => {
                inputs.set_keycode(control.input, k);
            }
        }
    }

    evw_done.write(SettingsDoneButtonMessage(ev.0));
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub(super) enum SettingsMenuSet {
    SettingsMenuInteractions,
}

#[derive(Message, Debug)]
/// Sent when the Settings Cancel button is clicked
pub struct SettingsCancelButtonMessage(pub Entity);
#[derive(Message, Debug)]
/// Sent when the Settings Done button is clicked
pub struct SettingsDoneButtonMessage(pub Entity);

pub(super) fn register(app: &mut App) {
    add_reactable_type::<WrittenSetting>(app);

    app.add_systems(
        Update,
        (
            create_settings_screen
                .in_set(UiSystemSet::DoUi)
                .before(SettingsMenuSet::SettingsMenuInteractions),
            (listen_for_inputs, on_change_setting_value)
                .chain()
                .in_set(SettingsMenuSet::SettingsMenuInteractions),
        ),
    )
    .register_type::<WrittenSetting>()
    .add_message::<SettingsDoneButtonMessage>()
    .add_message::<SettingsCancelButtonMessage>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_names_are_split_into_words() {
        assert_eq!(input_display_name(CosmosInputs::OpenShipConfiguration), "Open Ship Configuration");
        assert_eq!(input_display_name(CosmosInputs::HotbarSlot1), "Hotbar Slot 1");
    }
}
