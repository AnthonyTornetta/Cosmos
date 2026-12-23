//! A modal where the user enters text

use crate::ui::{
    components::{
        button::{ButtonEvent, ButtonStyles},
        modal::{Modal, ModalBody, modal_button, modal_button_row},
        text_input::{InputType, InputValue, TextInput},
    },
    constants::{CONTROL_RADIUS, PANEL_ACCENT, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT, PANEL_TEXT},
    font::DefaultFont,
};

use bevy::{input_focus::InputFocus, prelude::*};
use cosmos_core::ecs::NeedsDespawned;

#[derive(Default)]
/// The types of buttons a [`TextModal`] can have.
pub enum TextModalButtons {
    #[default]
    /// Ok + Cancel buttons
    OkCancel,
}

#[derive(Component, Default)]
#[require(Modal)]
/// A modal where the user enters text
pub struct TextModal {
    /// The prompt
    pub prompt: String,
    /// The starting value of that text
    pub starting_value: String,
    /// The buttons this will have
    pub buttons: TextModalButtons,
    /// What type of input we want
    pub input_type: InputType,
}

#[derive(Component)]
struct ModalEntity(Entity);

fn on_add_text_modal(
    q_text_modal: Query<(Entity, &TextModal, &ModalBody), Or<(Added<TextModal>, Added<ModalBody>)>>,
    mut commands: Commands,
    font: Res<DefaultFont>,
    mut focus: ResMut<InputFocus>,
) {
    for (modal_ent, modal, modal_body) in q_text_modal.iter() {
        commands.entity(modal_body.0).with_children(|p| {
            if !modal.prompt.is_empty() {
                p.spawn((
                    Text::new(modal.prompt.clone()),
                    TextFont {
                        font: font.get().into(),
                        font_size: FontSize::Px(18.0),
                        ..Default::default()
                    },
                    TextColor(PANEL_MUTED_TEXT),
                ));
            }

            let ent = p
                .spawn((
                    ModalEntity(modal_ent),
                    TextInput {
                        input_type: modal.input_type,
                        ..Default::default()
                    },
                    InputValue::new(modal.starting_value.clone()),
                    TextFont {
                        font: font.get().into(),
                        font_size: FontSize::Px(20.0),
                        ..Default::default()
                    },
                    TextColor(PANEL_TEXT),
                    BackgroundColor(PANEL_INSET_BACKGROUND),
                    BorderColor::all(PANEL_ACCENT),
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                        ..Default::default()
                    },
                ))
                .id();

            focus.set(ent, bevy::input_focus::FocusCause::Auto);

            p.spawn(modal_button_row()).with_children(|p| match modal.buttons {
                TextModalButtons::OkCancel => {
                    p.spawn((
                        TextValueEnt(ent),
                        ModalEntity(modal_ent),
                        modal_button(&font, "Cancel", ButtonStyles::subtle()),
                    ))
                    .observe(|ev: On<ButtonEvent>, q_modal_ent: Query<&ModalEntity>, mut commands: Commands| {
                        if let Ok(modal_ent) = q_modal_ent.get(ev.0) {
                            commands.entity(modal_ent.0).insert(NeedsDespawned);
                        }
                    });

                    p.spawn((TextValueEnt(ent), modal_button(&font, "Ok", ButtonStyles::primary())))
                        .observe(
                            |ev: On<ButtonEvent>,
                             q_text_ent: Query<&TextValueEnt>,
                             q_modal_value: Query<(&InputValue, &ModalEntity)>,
                             mut commands: Commands| {
                                let Ok(tv) = q_text_ent.get(ev.0) else {
                                    error!("Couldn't get text ;(");
                                    return;
                                };
                                let ent = tv.0;
                                let (text, modal_ent) = q_modal_value.get(ent).expect("Missing input?");
                                commands.entity(modal_ent.0).trigger(|e| TextModalComplete {
                                    entity: e,
                                    text: text.value().to_owned(),
                                });

                                commands.entity(modal_ent.0).insert(NeedsDespawned);
                            },
                        );
                }
            });
        });
    }
}

#[derive(Component, Debug)]
struct TextValueEnt(Entity);

#[derive(EntityEvent, Debug)]
#[entity_event(propagate = &'static ChildOf)]
/// Sent whenever a text modal has its `ok` button pressed
pub struct TextModalComplete {
    entity: Entity,
    /// The value of text the user input
    pub text: String,
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, on_add_text_modal);
}
