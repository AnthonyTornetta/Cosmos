use bevy::{
    app::{App, AppExit},
    prelude::*,
};

use crate::ui::components::button::CosmosButton;

use crate::ui::{
    components::{
        button::{ButtonEvent, ButtonStyles},
        panel::{divider, menu_button, text_font},
    },
    constants::{PANEL_ACCENT, PANEL_RADIUS, PANEL_TEXT},
    font::DefaultFont,
    settings::SettingsMenuSet,
};

use super::{MainMenuRootUiNode, MainMenuSubState, MainMenuSystemSet, disconnect_screen::DisconnectMenuSet, in_main_menu_state};

fn create_main_menu(mut commands: Commands, font: Res<DefaultFont>, q_ui_root: Query<Entity, With<MainMenuRootUiNode>>) {
    let Ok(main_menu_root) = q_ui_root.single() else {
        warn!("No main menu UI root.");
        return;
    };

    let title_button = |text: &str, styles: ButtonStyles| {
        let (btn, mut node) = menu_button(&font, text, styles);
        node.height = Val::Px(60.0);
        let btn = CosmosButton {
            text: btn.text.map(|(text, _, color)| (text, text_font(&font, 24.0), color)),
            ..btn
        };
        (btn, node)
    };

    commands.entity(main_menu_root).with_children(|p| {
        p.spawn((
            Name::new("Title Screen"),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(96.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(40.0),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((Text::new("COSMOS"), text_font(&font, 96.0), TextColor(PANEL_TEXT)));

            p.spawn((
                Name::new("Main Menu Buttons"),
                Node {
                    width: Val::Px(340.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    padding: UiRect::all(Val::Px(14.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(PANEL_RADIUS)),
                    ..Default::default()
                },
                // Lets the spinning background show through a bit
                BackgroundColor(Color::srgba(0.067, 0.106, 0.145, 0.82)),
                BorderColor::all(PANEL_ACCENT.with_alpha(0.45)),
            ))
            .with_children(|p| {
                p.spawn(title_button("Singleplayer", ButtonStyles::subtle()))
                    .observe(goto_state(MainMenuSubState::Singleplayer));
                p.spawn(title_button("Multiplayer", ButtonStyles::subtle()))
                    .observe(goto_state(MainMenuSubState::Multiplayer));
                p.spawn(title_button("Settings", ButtonStyles::subtle()))
                    .observe(goto_state(MainMenuSubState::Settings));
                p.spawn(divider());
                p.spawn(title_button("Quit", ButtonStyles::muted())).observe(quit_game);
            });
        });
    });
}

fn goto_state(s: MainMenuSubState) -> impl Fn(On<ButtonEvent>, ResMut<MainMenuSubState>) {
    move |_on: On<ButtonEvent>, mut mms: ResMut<MainMenuSubState>| {
        *mms = s;
    }
}

fn quit_game(_trigger: On<ButtonEvent>, mut evw_app_exit: MessageWriter<AppExit>) {
    info!("Triggering quit game!");
    evw_app_exit.write(AppExit::Success);
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub(super) enum TitleScreenSet {
    TitleScreenInteractions,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        TitleScreenSet::TitleScreenInteractions
            .ambiguous_with(DisconnectMenuSet::DisconnectMenuInteractions)
            .ambiguous_with(SettingsMenuSet::SettingsMenuInteractions),
    );

    app.add_systems(
        Update,
        (create_main_menu
            .run_if(in_main_menu_state(MainMenuSubState::TitleScreen))
            .run_if(resource_exists_and_changed::<MainMenuSubState>)
            .in_set(MainMenuSystemSet::InitializeMenu),)
            .in_set(TitleScreenSet::TitleScreenInteractions)
            .chain(),
    );
}
