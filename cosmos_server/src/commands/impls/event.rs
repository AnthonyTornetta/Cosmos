use bevy::prelude::*;
use cosmos_core::{entities::player::Player, universe::random_events::RandomEventCategory};

use crate::{
    commands::{CommandSender, SendCommandMessageMessage},
    settings::ServerSettings,
    universe::random_events::RandomEventTriggers,
};

use super::super::prelude::*;

enum EventCommand {
    List,
    Trigger { event: String, player: Option<String> },
}

impl CosmosCommandType for EventCommand {
    fn from_input(ev: &CosmosCommandSent) -> Result<Self, ArgumentError> {
        let Some(sub_command) = ev.args.first() else {
            return Err(ArgumentError::TooFewArguments);
        };

        match sub_command.to_lowercase().as_str() {
            "list" => {
                if ev.args.len() > 1 {
                    return Err(ArgumentError::TooManyArguments);
                }
                Ok(Self::List)
            }
            "trigger" => {
                if ev.args.len() > 3 {
                    return Err(ArgumentError::TooManyArguments);
                }
                let Some(event) = ev.args.get(1) else {
                    return Err(ArgumentError::TooFewArguments);
                };
                if ev.args.len() < 3 && matches!(ev.sender, CommandSender::Server) {
                    // The console has no player to default to
                    return Err(ArgumentError::TooFewArguments);
                }
                Ok(Self::Trigger {
                    event: event.clone(),
                    player: ev.args.get(2).cloned(),
                })
            }
            _ => Err(ArgumentError::InvalidType {
                arg_index: 0,
                type_name: "list | trigger".into(),
            }),
        }
    }
}

fn category_name(category: RandomEventCategory) -> &'static str {
    match category {
        RandomEventCategory::Hostile => "Hostile",
        RandomEventCategory::Positive => "Positive",
        RandomEventCategory::Neutral => "Neutral",
    }
}

pub(super) fn register(app: &mut App) {
    create_cosmos_command::<EventCommand, _>(
        ServerCommand::new(
            "cosmos:event",
            "[list | trigger [event] (player)]",
            "Lists every random event, or makes one happen to the specified player (or yourself) right away. Triggering skips the event's countdown and checks.",
        ),
        app,
        |mut evr_command: MessageReader<CommandMessage<EventCommand>>,
         mut evw_send_message: MessageWriter<SendCommandMessageMessage>,
         mut triggers: RandomEventTriggers,
         q_players: Query<(Entity, &Player)>,
         settings: Res<ServerSettings>| {
            for ev in evr_command.read() {
                match &ev.command {
                    EventCommand::List => {
                        ev.sender.write("=== Random Events ===", &mut evw_send_message);
                        for category in RandomEventCategory::ALL {
                            ev.sender.write(format!("{}:", category_name(category)), &mut evw_send_message);

                            let mut any = false;
                            for event in triggers.registered().iter().filter(|e| e.category == category) {
                                any = true;
                                let disabled = if event.enabled(&settings) {
                                    ""
                                } else {
                                    " (disabled on this server)"
                                };
                                ev.sender.write(
                                    format!("\t{} - {} (weight {}){disabled}", event.name, event.title, event.weight),
                                    &mut evw_send_message,
                                );
                            }
                            if !any {
                                ev.sender.write("\t(none)", &mut evw_send_message);
                            }
                        }
                    }
                    EventCommand::Trigger { event, player } => {
                        if triggers.registered().from_name(event).is_none() {
                            ev.sender.write(
                                format!("There is no random event called '{event}'. Use `event list` to see them all."),
                                &mut evw_send_message,
                            );
                            continue;
                        }

                        let target = match player {
                            Some(name) => q_players.iter().find(|(_, p)| p.name().eq_ignore_ascii_case(name)),
                            None => ev.sender.entity().and_then(|e| q_players.get(e).ok()),
                        };

                        let Some((player_ent, player)) = target else {
                            ev.sender.write("Unable to find that player!", &mut evw_send_message);
                            continue;
                        };

                        match triggers.trigger(event, player_ent) {
                            Ok(event) => ev.sender.write(
                                format!("Triggered {} ({}) for {}.", event.name, event.title, player.name()),
                                &mut evw_send_message,
                            ),
                            Err(e) => ev.sender.write(e.to_string(), &mut evw_send_message),
                        }
                    }
                }
            }
        },
    );
}
