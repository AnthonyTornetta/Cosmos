use bevy::prelude::*;
use cosmos_core::physics::location::Location;
use walkdir::WalkDir;

use crate::{
    commands::{
        SendCommandMessageMessage,
        parser::location_parser::{CommandLocation, RELATIVE_LOCATION_ERROR, parse_trailing_location},
    },
    persistence::{
        loading::{NeedsBlueprintLoaded, load_blueprint},
        saving::NeedsBlueprinted,
    },
};

use super::super::prelude::*;

struct ResaveAllBpsCommand {
    spawn_at: CommandLocation,
    root: String,
}

impl CosmosCommandType for ResaveAllBpsCommand {
    fn from_input(ev: &crate::commands::CosmosCommandSent) -> Result<Self, ArgumentError> {
        if ev.args.is_empty() {
            return Err(ArgumentError::TooFewArguments);
        }

        let root = ev.args[0].to_owned();

        let spawn_at = parse_trailing_location(&ev.args, 1)?;

        Ok(ResaveAllBpsCommand { spawn_at, root })
    }
}

pub(super) fn register(app: &mut App) {
    create_cosmos_command::<ResaveAllBpsCommand, _>(
        ServerCommand::new(
            "cosmos:resave-all-blueprints",
            "[root] ([sx] [sy] [sz] ([x] [y] [z]))",
            "Resaves every blueprint by loading them in and triggering a save. For updating the game only.",
        ),
        app,
        |mut evr_load: MessageReader<CommandMessage<ResaveAllBpsCommand>>,
         mut commands: Commands,
         q_loc: Query<&Location>,
         mut evw_send_message: MessageWriter<SendCommandMessageMessage>| {
            for ev in evr_load.read() {
                let Some(spawn_at) = ev.command.spawn_at.to_location(ev.sender.entity().and_then(|e| q_loc.get(e).ok())) else {
                    ev.sender.write(RELATIVE_LOCATION_ERROR, &mut evw_send_message);
                    continue;
                };

                for entry in WalkDir::new(&ev.command.root)
                    .into_iter()
                    .flatten()
                    .filter(|entry| entry.path().is_file())
                    .filter(|entry| entry.file_name().to_str().map(|x| x.ends_with(".bp")).unwrap_or(false))
                {
                    const SCATTER: f32 = 10_000.0;
                    let offset = Vec3::new(
                        rand::random::<f32>() * SCATTER - SCATTER / 2.0,
                        rand::random::<f32>() * SCATTER - SCATTER / 2.0,
                        rand::random::<f32>() * SCATTER - SCATTER / 2.0,
                    );

                    let mut end_name = entry.file_name().to_str().unwrap();
                    end_name = &end_name[..end_name.len() - ".bp".len()];

                    let Ok(bp) = load_blueprint(entry.path().to_str().unwrap()) else {
                        error!("Failed to read bp {:?}", entry.path());
                        continue;
                    };

                    commands.spawn((
                        spawn_at + offset,
                        NeedsBlueprintLoaded {
                            spawn_at: spawn_at + offset,
                            rotation: Quat::IDENTITY,
                            path: entry.path().to_str().unwrap().to_owned(),
                        },
                        NeedsBlueprinted {
                            name: bp.name().to_owned(),
                            blueprint_name: end_name.to_owned(),
                            blueprint_type: None,
                            override_path: Some(entry.path().to_str().unwrap().to_owned()),
                        },
                    ));
                }

                ev.sender
                    .write(format!("Resaving all bps @ {}", ev.command.root), &mut evw_send_message);
            }
        },
    );
}
