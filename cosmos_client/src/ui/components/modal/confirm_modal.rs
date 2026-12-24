//! A simple confirmation modal

use crate::ui::{
    components::{
        button::{ButtonEvent, ButtonStyles},
        modal::{Modal, ModalBody, modal_button, modal_button_row},
    },
    constants::PANEL_TEXT,
    font::DefaultFont,
};

use bevy::prelude::*;
use cosmos_core::ecs::NeedsDespawned;

#[derive(Default)]
/// The type of buttons that can be used on a [`ConfirmModal`]
pub enum TextModalButtons {
    #[default]
    /// A Yes + No Button combo
    YesNo,
}

#[derive(Component, Default)]
#[require(Modal)]
/// A modal where the user answers a simple yes/no prompt
pub struct ConfirmModal {
    /// The text to show the user
    pub prompt: String,
    /// The buttons the user can choose
    pub buttons: TextModalButtons,
}

#[derive(Component)]
struct ModalEntity(Entity);

fn on_add_confirm_modal(
    q_text_modal: Query<(Entity, &ConfirmModal, &ModalBody), Or<(Added<ConfirmModal>, Added<ModalBody>)>>,
    mut commands: Commands,
    font: Res<DefaultFont>,
) {
    for (modal_ent, modal, modal_body) in q_text_modal.iter() {
        commands.entity(modal_body.0).with_children(|p| {
            p.spawn((
                Text::new(modal.prompt.clone()),
                TextFont {
                    font: font.get().into(),
                    font_size: FontSize::Px(20.0),
                    ..Default::default()
                },
                TextColor(PANEL_TEXT),
            ));

            p.spawn(modal_button_row()).with_children(|p| match modal.buttons {
                TextModalButtons::YesNo => {
                    p.spawn((ModalEntity(modal_ent), modal_button(&font, "No", ButtonStyles::subtle())))
                        .observe(|ev: On<ButtonEvent>, q_value: Query<&ModalEntity>, mut commands: Commands| {
                            let modal_ent = q_value.get(ev.0).expect("Missing modal entity?");
                            commands
                                .entity(modal_ent.0)
                                .trigger(|e| ConfirmModalComplete {
                                    entity: e,
                                    confirmed: false,
                                })
                                .insert(NeedsDespawned);
                        });

                    p.spawn((ModalEntity(modal_ent), modal_button(&font, "Yes", ButtonStyles::primary())))
                        .observe(|ev: On<ButtonEvent>, q_value: Query<&ModalEntity>, mut commands: Commands| {
                            let modal_ent = q_value.get(ev.0).expect("Missing input?");
                            commands
                                .entity(modal_ent.0)
                                .trigger(|e| ConfirmModalComplete {
                                    entity: e,
                                    confirmed: true,
                                })
                                .insert(NeedsDespawned);
                        });
                }
            });
        });
    }
}

#[derive(EntityEvent, Debug)]
#[entity_event(propagate = &'static ChildOf)]
/// Sent whenever the user clicks the Yes/No modal button
pub struct ConfirmModalComplete {
    entity: Entity,
    /// If the user clicked the confirm option or not
    pub confirmed: bool,
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, on_add_confirm_modal);
}
