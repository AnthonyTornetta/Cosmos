//! Displays any messages the player needs to see

use std::time::Duration;

use bevy::prelude::*;
use cosmos_core::state::GameState;

use super::{
    components::toast::{ToastColors, ToastKind, set_toast_alpha, spawn_toast},
    constants::PANEL_TEXT,
    font::DefaultFont,
};

const HUD_DISPLAY_DURATION: Duration = Duration::from_secs(7);
const FADE_DURATION: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Reflect)]
/// A way of describing colored text used in the HUD message
pub struct RichText {
    /// The color this text should be (default is white)
    pub color: Color,
    /// The text to display
    pub text: String,
}

impl RichText {
    /// Creates a new rich text with these fields
    pub fn new(text: String, color: Color) -> Self {
        Self { color, text }
    }
}

impl Default for RichText {
    fn default() -> Self {
        Self {
            color: PANEL_TEXT,
            text: "".to_owned(),
        }
    }
}

impl From<String> for RichText {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Reflect)]
/// A message that can be displayed in the HUD
pub struct HudMessage {
    text: Vec<RichText>,
    kind: ToastKind,
}

impl From<String> for HudMessage {
    fn from(value: String) -> Self {
        Self::with_string(value)
    }
}

impl HudMessage {
    /// The text will be displayed in the order it is given
    ///
    /// Useful for creating multicolored strings
    pub fn new(text: Vec<RichText>) -> Self {
        Self {
            text,
            kind: ToastKind::Info,
        }
    }

    /// Creates this from a string - same as `HudMessage::from(String)`
    pub fn with_string(text: impl Into<String>) -> Self {
        Self::new(vec![text.into().into()])
    }

    /// Creates this from a colored string
    pub fn with_colored_string(text: impl Into<String>, color: Color) -> Self {
        Self::new(vec![RichText { text: text.into(), color }])
    }

    /// A message telling the player something went wrong
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Error,
            ..Self::with_string(text)
        }
    }

    /// Iterates over all the richtext present in this hud message
    pub fn iter(&self) -> impl Iterator<Item = &'_ RichText> {
        self.text.iter()
    }
}

#[derive(Resource, Debug, Default)]
/// Used to interact with messages shown to the user in the above-hotbar dislay area.
pub struct HudMessages(Option<HudMessage>);

impl HudMessages {
    /// Adds this HUD message to the queue of messages to be displayed, and will display it when it is ready.
    ///
    /// Note that this will check for hud messages with the same text and prevent duplicate entries
    pub fn display_message(&mut self, message: HudMessage) {
        self.0 = Some(message);
    }
}

#[derive(Component, Debug, Clone, Copy)]
struct ShownHudMessage {
    time_created: f32,
    toast: Entity,
}

fn display_hud_messages(
    default_font: Res<DefaultFont>,
    mut commands: Commands,
    q_shown_hud_message: Query<(Entity, &ShownHudMessage)>,
    mut hud_messages: ResMut<HudMessages>,
    mut q_toast_parts: Query<(&ToastColors, &mut BackgroundColor, Option<&mut BorderColor>)>,
    q_children: Query<&Children>,
    mut writer: TextUiWriter,
    time: Res<Time>,
) {
    if let Ok((entity, shown_hud_message)) = q_shown_hud_message.single() {
        let time_remaining = HUD_DISPLAY_DURATION.as_secs_f32() - (time.elapsed_secs() - shown_hud_message.time_created);

        if hud_messages.0.is_some() || time_remaining <= 0.0 {
            commands.entity(entity).despawn();
        } else {
            let alpha = (time_remaining / FADE_DURATION.as_secs_f32()).min(1.0);
            set_toast_alpha(shown_hud_message.toast, alpha, &mut q_toast_parts, &q_children, &mut writer);
        }
    }

    let Some(hud_message) = std::mem::take(&mut hud_messages.0) else {
        return;
    };

    let mut ecmds = commands.spawn((
        Name::new("HUD Message"),
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            // Just above the hotbar
            bottom: Val::Px(120.0),
            justify_content: JustifyContent::Center,
            ..Default::default()
        },
        Pickable::IGNORE,
    ));

    let mut toast = None;
    ecmds.with_children(|p| {
        toast = Some(spawn_toast(
            p,
            &default_font,
            hud_message.kind,
            hud_message.text.into_iter().map(|x| (x.text, x.color)),
            Node {
                max_width: Val::Percent(60.0),
                ..Default::default()
            },
            (),
        ));
    });

    ecmds.insert(ShownHudMessage {
        time_created: time.elapsed_secs(),
        toast: toast.expect("Set above"),
    });
}

pub(super) fn register(app: &mut App) {
    app.init_resource::<HudMessages>()
        .add_systems(Update, display_hud_messages.run_if(in_state(GameState::Playing)));
}
