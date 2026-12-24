use bevy::prelude::*;
use cosmos_core::physics::location::Location;

use crate::{
    commands::{
        SendCommandMessageMessage,
        parser::location_parser::{CommandLocation, LOCATION_COMMAND_HELP, RELATIVE_LOCATION_ERROR, parse_trailing_location},
    },
    persistence::loading::NeedsBlueprintLoaded,
};

use super::super::prelude::*;

struct LoadCommand {
    spawn_at: CommandLocation,
    path: String,
}

impl CosmosCommandType for LoadCommand {
    fn from_input(ev: &crate::commands::CosmosCommandSent) -> Result<Self, ArgumentError> {
        if ev.args.len() < 2 {
            return Err(ArgumentError::TooFewArguments);
        }

        let path = format!("blueprints/{}/{}.bp", ev.args[0], ev.args[1]);

        let spawn_at = parse_trailing_location(&ev.args, 2)?;

        Ok(LoadCommand { spawn_at, path })
    }
}

pub(super) fn register(app: &mut App) {
    create_cosmos_command::<LoadCommand, _>(
        ServerCommand::new(
            "cosmos:load",
            format!("[blueprint_type] [blueprint_name] {LOCATION_COMMAND_HELP}"),
            "Loads the given structure from the file for that name.",
        ),
        app,
        |mut evr_load: MessageReader<CommandMessage<LoadCommand>>,
         mut commands: Commands,
         q_loc: Query<&Location>,
         mut evw_send_message: MessageWriter<SendCommandMessageMessage>| {
            for ev in evr_load.read() {
                let Some(spawn_at) = ev.command.spawn_at.to_location(ev.sender.entity().and_then(|e| q_loc.get(e).ok())) else {
                    ev.sender.write(RELATIVE_LOCATION_ERROR, &mut evw_send_message);
                    continue;
                };

                commands.spawn((
                    spawn_at,
                    NeedsBlueprintLoaded {
                        spawn_at,
                        rotation: Quat::IDENTITY,
                        path: ev.command.path.clone(),
                    },
                ));

                ev.sender
                    .write(format!("Loading {} at {}!", ev.command.path, spawn_at), &mut evw_send_message);
            }
        },
    );
}
