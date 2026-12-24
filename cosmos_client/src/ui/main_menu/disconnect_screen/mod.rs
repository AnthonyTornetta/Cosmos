use bevy::{app::App, prelude::*};
use renet::DisconnectReason;

use crate::{
    netty::connect::ClientDisconnectReason,
    ui::{
        components::{
            button::{ButtonEvent, ButtonStyles},
            panel::{menu_button, panel, panel_header, text_font},
        },
        constants::PANEL_MUTED_TEXT,
        font::DefaultFont,
        settings::SettingsMenuSet,
    },
};

use super::{MainMenuRootUiNode, MainMenuSubState, MainMenuSystemSet, in_main_menu_state, title_screen::TitleScreenSet};

fn create_disconnect_screen(
    mut commands: Commands,
    q_ui_root: Query<Entity, With<MainMenuRootUiNode>>,
    dc_reason: Option<Res<ClientDisconnectReason>>,
    default_font: Res<DefaultFont>,
) {
    let Ok(main_menu_root) = q_ui_root.single() else {
        warn!("No main menu UI root.");
        return;
    };

    commands.entity(main_menu_root).with_children(|p| {
        let dc_reason = dc_reason.as_ref().map(|x| &x.0);

        info!("Disconnected: {dc_reason:?}");

        let reason_text = match dc_reason {
            None => "Unknown Reason".to_owned(),
            Some(DisconnectReason::DisconnectedByClient) => "You Quit".into(),
            Some(DisconnectReason::DisconnectedByServer) => "Disconneced by Server".into(),
            Some(DisconnectReason::PacketDeserialization(se)) => format!("Deserialization Error: {se:?}"),
            Some(DisconnectReason::PacketSerialization(se)) => format!("Serialization Error: {se:?}"),
            Some(DisconnectReason::ReceiveChannelError { channel_id, error }) => {
                format!("Recieve Channel Error (channel: {channel_id}, error: {error:?})")
            }
            Some(DisconnectReason::ReceivedInvalidChannelId(channel_id)) => format!("Got invalid channel id: {channel_id}"),
            Some(DisconnectReason::SendChannelError { channel_id, error }) => {
                format!("Send Channel Error (channel: {channel_id}, error: {error:?}")
            }
            Some(DisconnectReason::Transport) => "Unable to Establish Connection".into(),
        };

        p.spawn((Name::new("Disconnected Panel"), panel(520.0))).with_children(|p| {
            panel_header(p, &default_font, "Disconnected");

            p.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(24.0),
                padding: UiRect::all(Val::Px(24.0)),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn((Text::new(reason_text), text_font(&default_font, 20.0), TextColor(PANEL_MUTED_TEXT)));
                p.spawn(menu_button(&default_font, "OK", ButtonStyles::primary()))
                    .observe(ok_clicked);
            });
        });
    });
}

fn ok_clicked(_trigger: On<ButtonEvent>, mut mms: ResMut<MainMenuSubState>) {
    *mms = MainMenuSubState::TitleScreen;
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub(super) enum DisconnectMenuSet {
    DisconnectMenuInteractions,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        DisconnectMenuSet::DisconnectMenuInteractions
            .ambiguous_with(SettingsMenuSet::SettingsMenuInteractions)
            .ambiguous_with(TitleScreenSet::TitleScreenInteractions),
    );

    app.add_systems(
        Update,
        (create_disconnect_screen
            .run_if(in_main_menu_state(MainMenuSubState::Disconnect))
            .run_if(resource_exists_and_changed::<MainMenuSubState>)
            .in_set(MainMenuSystemSet::InitializeMenu),)
            .in_set(DisconnectMenuSet::DisconnectMenuInteractions)
            .chain(),
    );
}
