//! A checkbox UI element
//!
//! Use [`checkbox`] to create one.

use bevy::prelude::*;

use crate::ui::{
    UiSystemSet,
    constants::{CHECK, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_INSET_BACKGROUND},
    font::DefaultFont,
};

#[derive(Component, Default, Debug)]
#[require(Node)]
/// A checkable UI element
pub enum Checkbox {
    /// The checkbox is checked
    Enabled,
    #[default]
    /// The checkbox is not checked
    Disabled,
}

impl Checkbox {
    /// Checks whether this is checked as a true/false value
    pub fn get(&self) -> bool {
        match *self {
            Self::Enabled => true,
            Self::Disabled => false,
        }
    }

    /// Toggles this checkbox's state
    pub fn toggle(&mut self) {
        *self = match *self {
            Self::Enabled => Self::Disabled,
            Self::Disabled => Self::Enabled,
        };
    }
}

/// Creates a checkbox with this initial state
pub fn checkbox(checkbox: Checkbox) -> impl Bundle {
    (
        Node {
            width: Val::Px(24.0),
            height: Val::Px(24.0),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(6.0)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..Default::default()
        },
        BackgroundColor(PANEL_INSET_BACKGROUND),
        BorderColor::all(PANEL_DIVIDER),
        checkbox,
        Pickable::default(),
    )
}

#[derive(Component)]
/// The check mark shown inside a checked [`Checkbox`]
struct CheckMark(Entity);

fn on_add_checkbox(q_added: Query<(Entity, &Checkbox), Added<Checkbox>>, mut commands: Commands, font: Res<DefaultFont>) {
    for (e, cb) in q_added.iter() {
        let mark = commands
            .spawn((
                Name::new("Check Mark"),
                Text::new(CHECK.to_string()),
                TextFont {
                    font: font.get().into(),
                    font_size: FontSize::Px(16.0),
                    ..Default::default()
                },
                TextColor(PANEL_BACKGROUND),
                if cb.get() { Visibility::Inherited } else { Visibility::Hidden },
                Pickable::IGNORE,
                ChildOf(e),
            ))
            .id();

        commands
            .entity(e)
            .insert(CheckMark(mark))
            .observe(|on: On<PointerClick>, mut q_checkbox: Query<&mut Checkbox>| {
                let Ok(mut cb) = q_checkbox.get_mut(on.entity) else {
                    return;
                };

                cb.toggle();
            });
    }
}

fn on_change_checkbox(
    mut q_changed: Query<(&Checkbox, &mut BackgroundColor, &mut BorderColor, Option<&CheckMark>), Changed<Checkbox>>,
    mut q_visibility: Query<&mut Visibility>,
) {
    for (cb, mut bg, mut border, mark) in q_changed.iter_mut() {
        let checked = cb.get();

        if checked {
            bg.0 = PANEL_ACCENT;
            *border = BorderColor::all(PANEL_ACCENT);
        } else {
            bg.0 = PANEL_INSET_BACKGROUND;
            *border = BorderColor::all(PANEL_DIVIDER);
        }

        if let Some(mut vis) = mark.and_then(|m| q_visibility.get_mut(m.0).ok()) {
            *vis = if checked { Visibility::Inherited } else { Visibility::Hidden };
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, (on_add_checkbox, on_change_checkbox).chain().in_set(UiSystemSet::DoUi));
}
