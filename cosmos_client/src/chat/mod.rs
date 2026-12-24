//! Client-side chat logic

use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::InputFocus,
    prelude::*,
};
use cosmos_core::{
    chat::{ClientSendChatMessageMessage, ServerSendChatMessageMessage},
    commands::ClientCommandMessage,
    ecs::NeedsDespawned,
    netty::sync::events::client_event::{NettyMessageReceived, NettyMessageWriter},
    state::GameState,
};

use crate::{
    input::inputs::{CosmosInputs, InputChecker, InputHandler},
    ui::{
        CloseMethod, OpenMenu,
        components::{
            focus::KeepFocused,
            scrollable_container::{ScrollBox, ScrollerStyles},
            show_cursor::ShowCursor,
            text_input::{InputType, InputValue, TextInput},
        },
        constants::{CONTROL_RADIUS, PANEL_ACCENT, PANEL_TEXT, SECTION_RADIUS},
        font::DefaultFont,
        hide::DontHideOnToggleUi,
        pause::CloseMenusSet,
    },
};

#[derive(Resource, Default, Debug)]
struct ChatMessagesSent(Vec<String>);

impl ChatMessagesSent {
    fn ensure_bounds(&mut self) {
        while self.0.len() > 100 {
            self.0.pop();
        }
    }

    fn add(&mut self, msg: &str) {
        self.0.insert(0, msg.into());
    }
}

/// Where chat sits - bottom left, clear of the hotbar and the debug info
fn chat_area() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        bottom: Val::Px(160.0),
        width: Val::Px(560.0),
        max_width: Val::Vw(45.0),
        height: Val::Vh(50.0),
        ..Default::default()
    }
}

const CHAT_FONT_SIZE: f32 = 18.0;

fn chat_text_font(font: &DefaultFont) -> TextFont {
    TextFont {
        font: font.0.clone().into(),
        font_size: FontSize::Px(CHAT_FONT_SIZE),
        ..Default::default()
    }
}

/// Keeps chat readable over bright backgrounds when it isn't on a panel
const CHAT_SHADOW_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);

#[derive(Component)]
struct ChatContainer;

#[derive(Component)]
struct ReceivedMessagesContainer;

#[derive(Component)]
struct ChatScrollContainer;

#[derive(Component)]
struct SendingChatMessageBox;

#[derive(Component)]
struct ChatMessage(f32);

#[derive(Component)]
struct ChatDisplayReceivedMessagesContainer;

#[derive(Component)]
struct ChatDisplay;

fn toggle_chat_display_visibility(
    mut q_chat_display: Query<&mut Node, (Without<ChatContainer>, With<ChatDisplay>)>,
    q_chat_box: Query<&Node, (Changed<Node>, With<ChatContainer>)>,
) {
    let Ok(other_node) = q_chat_box.single() else {
        return;
    };

    let Ok(mut this_node) = q_chat_display.single_mut() else {
        return;
    };

    match other_node.display {
        Display::None => this_node.display = Display::Flex,
        _ => this_node.display = Display::None,
    };
}

fn setup_chat_display(mut commands: Commands) {
    commands
        .spawn((
            ChatDisplay,
            Name::new("Chat Display"),
            Node {
                overflow: Overflow {
                    x: OverflowAxis::Hidden,
                    y: OverflowAxis::Hidden,
                },
                flex_direction: FlexDirection::ColumnReverse,
                // Lines the messages up with where they are in the open chat box
                padding: UiRect::new(Val::Px(15.0), Val::Px(15.0), Val::Px(13.0), Val::Px(62.0)),
                ..chat_area()
            },
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                ChatDisplayReceivedMessagesContainer,
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    ..Default::default()
                },
                Pickable::IGNORE,
            ));
        });
}

const CHAT_MSG_ALIVE_SEC: f32 = 10.0;

fn fade_chat_messages(
    q_time: Res<Time>,
    mut writer: TextUiWriter,
    mut q_chat_msg: Query<(Entity, &mut ChatMessage, &mut TextShadow)>,
    mut commands: Commands,
) {
    let delta = q_time.delta_secs();
    for (ent, mut chat_msg, mut shadow) in q_chat_msg.iter_mut() {
        chat_msg.0 -= delta;

        if chat_msg.0 <= 0.0 {
            commands.entity(ent).insert(NeedsDespawned);
        } else {
            let alpha = chat_msg.0 / CHAT_MSG_ALIVE_SEC;
            writer.for_each_color(ent, |mut c| c.set_alpha(alpha));
            shadow.color = CHAT_SHADOW_COLOR.with_alpha(CHAT_SHADOW_COLOR.alpha() * alpha);
        }
    }
}

fn setup_chat_box(mut commands: Commands, default_font: Res<DefaultFont>) {
    commands
        .spawn((
            ChatContainer,
            DontHideOnToggleUi,
            Name::new("Chat Container"),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(12.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
                display: Display::None,
                ..chat_area()
            },
            BackgroundColor(Color::srgba(0.067, 0.106, 0.145, 0.8)),
            BorderColor::all(PANEL_ACCENT.with_alpha(0.18)),
            // Full-screen HUD overlays would otherwise sit above the chat and catch the mouse
            // wheel, so the messages could never be scrolled. Stays below the pause menu.
            GlobalZIndex(20),
        ))
        .with_children(|p| {
            p.spawn((
                Name::new("Received Messages"),
                ChatScrollContainer,
                Node {
                    // Only take up the space the text input leaves, rather than starting from
                    // the height of every message and shrinking the input to make room.
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    ..Default::default()
                },
                ScrollBox {
                    styles: ScrollerStyles {
                        scrollbar_color: PANEL_ACCENT.with_alpha(0.4),
                        scrollbar_background_color: Color::NONE,
                    },
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                p.spawn((
                    Name::new("Padding"),
                    Node {
                        flex_grow: 1.0,
                        ..Default::default()
                    },
                ));
            })
            .with_children(|p| {
                p.spawn((
                    ReceivedMessagesContainer,
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(4.0),
                        ..Default::default()
                    },
                ));
            });

            p.spawn((
                Name::new("Sending Messages"),
                SendingChatMessageBox,
                chat_text_font(&default_font),
                TextColor(PANEL_TEXT),
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                BorderColor::all(PANEL_ACCENT.with_alpha(0.25)),
                Node {
                    width: Val::Percent(100.0),
                    flex_shrink: 0.0,
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                    ..Default::default()
                },
                TextInput {
                    input_type: InputType::Text { max_length: Some(120) },
                    ..Default::default()
                },
                KeepFocused,
            ));
        });
}

fn display_messages(
    default_font: Res<DefaultFont>,
    mut nevr_chat_msg: MessageReader<NettyMessageReceived<ServerSendChatMessageMessage>>,
    q_chat_box: Query<Entity, With<ReceivedMessagesContainer>>,
    q_display_box: Query<Entity, With<ChatDisplayReceivedMessagesContainer>>,
    mut commands: Commands,
) {
    for ev in nevr_chat_msg.read() {
        let msg = &ev.message;

        let text_style = chat_text_font(&default_font);

        let Ok(chat_box) = q_chat_box.single() else {
            error!("No chat box?");
            return;
        };

        let Ok(display_box) = q_display_box.single() else {
            error!("No display box?");
            return;
        };

        let text = Text::new(msg.replace("\t", "  "));
        let text_layout = TextLayout {
            linebreak: LineBreak::AnyCharacter,
            ..Default::default()
        };

        commands.spawn((
            Name::new("Received chat message"),
            text.clone(),
            text_style.clone(),
            TextColor(PANEL_TEXT),
            text_layout,
            ChildOf(chat_box),
        ));

        commands.spawn((
            Name::new("Display received chat message"),
            ChatMessage(CHAT_MSG_ALIVE_SEC),
            text,
            text_style.clone(),
            TextColor(PANEL_TEXT),
            TextShadow {
                offset: Vec2::splat(2.0),
                color: CHAT_SHADOW_COLOR,
            },
            text_layout,
            ChildOf(display_box),
        ));
    }
}

/// # Must be run before [`toggle_chat_box`] or the message will get cleared before this has access
/// to it
fn send_chat_msg(
    inputs: InputChecker,
    mut q_value: Query<(Entity, &mut InputValue), With<SendingChatMessageBox>>,
    q_chat_box: Query<&Node, With<ChatContainer>>,
    mut nevw_chat: NettyMessageWriter<ClientSendChatMessageMessage>,
    mut nevw_command: NettyMessageWriter<ClientCommandMessage>,
    mut chat_history: ResMut<ChatMessagesSent>,
    mut commands: Commands,
) {
    if !inputs.check_just_pressed(CosmosInputs::SendChatMessage) {
        return;
    }

    if q_chat_box.single().map(|x| x.display == Display::None).unwrap_or(true) {
        return;
    }

    let Ok((txt_ent, mut val)) = q_value.single_mut() else {
        return;
    };

    commands.entity(txt_ent).remove::<ChatHistoryIdx>();

    let value = val.value();
    if value.is_empty() {
        return;
    }

    chat_history.add(value);
    chat_history.ensure_bounds();

    if let Some(stripped) = value.strip_prefix("/") {
        nevw_command.write(ClientCommandMessage {
            command_text: stripped.to_owned(),
        });
    } else {
        nevw_chat.write(ClientSendChatMessageMessage::Global(value.to_owned()));
    }

    // Set val to "" in case toggle chat box and send message are bound to different keys
    val.set_value("");
}

fn toggle_chat_box(
    mut q_input_value: Query<&mut InputValue, With<SendingChatMessageBox>>,
    mut q_chat_box: Query<(Entity, &mut Node), With<ChatContainer>>,
    mut q_scroll_box: Query<&mut ScrollBox, With<ChatScrollContainer>>,
    inputs: InputChecker,
    mut commands: Commands,
    mut focus: ResMut<InputFocus>,
    q_open_menus: Query<(), With<OpenMenu>>,
) {
    if inputs.check_just_pressed(CosmosInputs::ToggleChat) {
        let Ok((chat_box_ent, mut cb)) = q_chat_box.single_mut() else {
            return;
        };

        cb.display = if cb.display == Display::None {
            if !q_open_menus.is_empty() {
                return;
            }

            let Ok(mut input_value) = q_input_value.single_mut() else {
                return;
            };
            input_value.set_value("");

            commands
                .entity(chat_box_ent)
                .insert(ShowCursor)
                .insert(OpenMenu::with_close_method(0, CloseMethod::Display));
            if let Ok(mut scrollbox) = q_scroll_box.single_mut() {
                // Start them at the bottom of the chat messages
                scrollbox.scroll_amount = Val::Percent(100.0);
            }
            Display::Flex
        } else {
            commands.entity(chat_box_ent).remove::<ShowCursor>().remove::<OpenMenu>();
            focus.clear();
            Display::None
        };
    }
}

fn on_cycle_chat_messages(
    q_child: Query<&ChildOf>,
    mut q_chat_box: Query<(&mut InputValue, Option<&mut ChatHistoryIdx>), With<SendingChatMessageBox>>,
    mut chat_history: ResMut<ChatMessagesSent>,
    focused: Res<InputFocus>,
    mut commands: Commands,
    mut evr_keyboard: MessageReader<KeyboardInput>,
) {
    for ev in evr_keyboard.read().filter(|ev| ev.state == ButtonState::Pressed) {
        let Some(focused) = focused.get() else {
            return;
        };

        let Ok(text_input_entity) = q_child.get(focused).map(|x| x.parent()) else {
            return;
        };

        let Ok((mut iv, mut idx)) = q_chat_box.get_mut(text_input_entity) else {
            return;
        };

        if ev.key_code == KeyCode::ArrowDown
            && let Some(idx) = &mut idx
        {
            if idx.0 != 0 {
                idx.0 -= 1;
                iv.set_value(&chat_history.0[idx.0]);
            } else {
                commands.entity(text_input_entity).remove::<ChatHistoryIdx>();
                iv.set_value("");
            }
        }

        if ev.key_code == KeyCode::ArrowUp {
            if let Some(idx) = &mut idx {
                if idx.0 + 1 != chat_history.0.len() {
                    idx.0 += 1;
                    iv.set_value(&chat_history.0[idx.0]);
                }
            } else if !chat_history.0.is_empty() {
                let val = iv.value();

                let idx = if !val.is_empty() {
                    chat_history.add(val);
                    chat_history.ensure_bounds();
                    1
                } else {
                    0
                };
                commands.entity(text_input_entity).insert(ChatHistoryIdx(idx));
                iv.set_value(&chat_history.0[idx]);
            }
        }
    }
}

#[derive(Component, Reflect, Debug)]
struct ChatHistoryIdx(usize);

/// The maximum number of chat messages that can be stored in the chat box history.
const MAX_MESSAGES: usize = 100;

fn remove_very_old_messages(mut commands: Commands, q_children: Query<&Children, With<ReceivedMessagesContainer>>) {
    let Ok(children) = q_children.single() else {
        return;
    };

    for ent in children.iter().take(children.len().max(MAX_MESSAGES) - MAX_MESSAGES) {
        commands.entity(ent).insert(NeedsDespawned);
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(OnEnter(GameState::Playing), (setup_chat_display, setup_chat_box));

    app.add_systems(
        Update,
        (
            on_cycle_chat_messages,
            display_messages,
            send_chat_msg,
            toggle_chat_box,
            fade_chat_messages,
            remove_very_old_messages,
            toggle_chat_display_visibility,
        )
            .chain()
            .run_if(in_state(GameState::Playing))
            .after(CloseMenusSet::CloseMenus),
    )
    .init_resource::<ChatMessagesSent>();
}
