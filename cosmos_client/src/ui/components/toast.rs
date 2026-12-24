//! Small cards used to briefly tell the player something (errors, confirmations, info)

use bevy::{ecs::relationship::RelatedSpawnerCommands, prelude::*};

use crate::ui::{
    constants::{CHECK, NEGATIVE_COLOR, PANEL_ACCENT, POSITIVE_COLOR, SECTION_RADIUS},
    font::DefaultFont,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Reflect)]
/// What kind of thing a toast is telling the player - changes its border and badge
pub enum ToastKind {
    #[default]
    /// Plain information
    Info,
    /// Something worked
    Success,
    /// Something went wrong
    Error,
}

impl ToastKind {
    fn border_color(self) -> Color {
        match self {
            Self::Info => PANEL_ACCENT.with_alpha(0.35),
            Self::Success => POSITIVE_COLOR.with_alpha(0.6),
            Self::Error => NEGATIVE_COLOR.with_alpha(0.6),
        }
    }

    fn badge(self) -> Option<(char, Color)> {
        match self {
            Self::Info => None,
            Self::Success => Some((CHECK, POSITIVE_COLOR)),
            Self::Error => Some(('!', NEGATIVE_COLOR)),
        }
    }
}

/// The toast's background - slightly see-through so it doesn't hide too much of the world
const TOAST_BACKGROUND: Color = Color::srgba(0.067, 0.106, 0.145, 0.9);

#[derive(Component, Debug, Clone, Copy)]
/// The full-opacity colors of part of a toast, so [`set_toast_alpha`] can fade it
pub struct ToastColors {
    background: Color,
    border: Option<Color>,
}

/// Spawns a toast card as a child of `p` and returns its entity.
///
/// `text` is the toast's message as (text, color) spans, shown in order on one line (wrapping if needed).
///
/// `layout` is for sizing/positioning the toast - its padding, border, and child layout are set here.
pub fn spawn_toast(
    p: &mut RelatedSpawnerCommands<ChildOf>,
    font: &DefaultFont,
    kind: ToastKind,
    text: impl IntoIterator<Item = (String, Color)>,
    layout: Node,
    extra: impl Bundle,
) -> Entity {
    let border = kind.border_color();
    let text_font = TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(19.0),
        ..Default::default()
    };

    p.spawn((
        Name::new("Toast"),
        ToastColors {
            background: TOAST_BACKGROUND,
            border: Some(border),
        },
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            padding: UiRect::axes(Val::Px(16.0), Val::Px(12.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
            ..layout
        },
        BackgroundColor(TOAST_BACKGROUND),
        BorderColor::all(border),
        Pickable::IGNORE,
        extra,
    ))
    .with_children(|p| {
        if let Some((glyph, color)) = kind.badge() {
            p.spawn((
                Node {
                    width: Val::Px(26.0),
                    height: Val::Px(26.0),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::MAX,
                    ..Default::default()
                },
                BackgroundColor(color.with_alpha(0.18)),
                ToastColors {
                    background: color.with_alpha(0.18),
                    border: None,
                },
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(glyph.to_string()),
                    TextFont {
                        font_size: FontSize::Px(16.0),
                        ..text_font.clone()
                    },
                    TextColor(color),
                    Pickable::IGNORE,
                ));
            });
        }

        let mut spans = text.into_iter();
        let (first, first_color) = spans.next().unwrap_or_default();
        p.spawn((
            Text::new(first),
            text_font.clone(),
            TextColor(first_color),
            Node {
                flex_shrink: 1.0,
                ..Default::default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            for (text, color) in spans {
                p.spawn((TextSpan::new(text), text_font.clone(), TextColor(color)));
            }
        });
    })
    .id()
}

/// Fades a toast (and everything in it) to this alpha, from 0.0 (invisible) to 1.0
pub fn set_toast_alpha(
    toast: Entity,
    alpha: f32,
    q_toast_parts: &mut Query<(&ToastColors, &mut BackgroundColor, Option<&mut BorderColor>)>,
    q_children: &Query<&Children>,
    writer: &mut TextUiWriter,
) {
    let fade = |c: Color| c.with_alpha(c.alpha() * alpha);

    for part in std::iter::once(toast).chain(q_children.iter_descendants(toast)) {
        if let Ok((colors, mut bg, border)) = q_toast_parts.get_mut(part) {
            bg.0 = fade(colors.background);
            if let (Some(mut border), Some(color)) = (border, colors.border) {
                *border = BorderColor::all(fade(color));
            }
        }

        writer.for_each_color(part, |mut c| c.set_alpha(alpha));
    }
}
