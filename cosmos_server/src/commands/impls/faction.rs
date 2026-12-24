use crate::commands::{CommandSender, SendCommandMessageMessage};

use super::super::prelude::*;
use bevy::prelude::*;
use cosmos_core::{
    entities::{EntityId, player::Player},
    faction::{Faction, FactionId, FactionInvites, FactionPlayer, Factions},
};

/// Matches the limit players have when creating a faction through the UI
const MAX_FACTION_NAME_LEN: usize = 30;

#[derive(Debug)]
enum Receiver {
    Entity(Entity),
    Name(String),
}

enum FactionCommand {
    List,
    Create { name: String },
    Delete { name: String },
    Set { receiver: Receiver, faction: String },
    Remove { receiver: Receiver },
}

impl CosmosCommandType for FactionCommand {
    fn from_input(ev: &CosmosCommandSent) -> Result<Self, ArgumentError> {
        let Some(sub_command) = ev.args.first() else {
            return Err(ArgumentError::TooFewArguments);
        };

        // Faction names may contain spaces, so they consume the rest of the arguments
        let rest = |from: usize| -> Result<String, ArgumentError> {
            if ev.args.len() <= from {
                Err(ArgumentError::TooFewArguments)
            } else {
                Ok(ev.args[from..].join(" "))
            }
        };

        match sub_command.to_lowercase().as_str() {
            "list" => {
                if ev.args.len() > 1 {
                    return Err(ArgumentError::TooManyArguments);
                }
                Ok(Self::List)
            }
            "create" => Ok(Self::Create { name: rest(1)? }),
            "delete" => Ok(Self::Delete { name: rest(1)? }),
            "set" => {
                let Some(player) = ev.args.get(1) else {
                    return Err(ArgumentError::TooFewArguments);
                };
                Ok(Self::Set {
                    receiver: Receiver::Name(player.clone()),
                    faction: rest(2)?,
                })
            }
            "remove" => {
                if ev.args.len() > 2 {
                    return Err(ArgumentError::TooManyArguments);
                }
                let receiver = match ev.args.get(1) {
                    Some(name) => Receiver::Name(name.clone()),
                    None => match ev.sender {
                        CommandSender::Server => return Err(ArgumentError::TooFewArguments),
                        CommandSender::Player(e) => Receiver::Entity(e),
                    },
                };
                Ok(Self::Remove { receiver })
            }
            _ => Err(ArgumentError::InvalidType {
                arg_index: 0,
                type_name: "list | create | delete | set | remove".into(),
            }),
        }
    }
}

/// Finds a faction by name, ignoring case
fn find_faction<'a>(factions: &'a Factions, name: &str) -> Option<&'a Faction> {
    factions.from_name(name).or_else(|| {
        let lower = name.to_lowercase();
        factions.iter().find(|f| f.name().to_lowercase() == lower)
    })
}

pub(super) fn register(app: &mut App) {
    create_cosmos_command::<FactionCommand, _>(
        ServerCommand::new(
            "cosmos:faction",
            "[list | create [name] | delete [name] | set [player] [faction] | remove (player)]",
            "Lists, creates, and deletes factions, and sets or removes a player's faction.",
        ),
        app,
        |q_players: Query<(Entity, &EntityId, &Player, Option<&FactionId>)>,
         q_faction_members: Query<(Entity, &FactionId)>,
         mut factions: ResMut<Factions>,
         mut commands: Commands,
         mut evw_send_message: MessageWriter<SendCommandMessageMessage>,
         mut evr_command: MessageReader<CommandMessage<FactionCommand>>| {
            for ev in evr_command.read() {
                let find_player = |receiver: &Receiver| match receiver {
                    Receiver::Name(name) => q_players.iter().find(|x| x.2.name() == name),
                    Receiver::Entity(e) => q_players.get(*e).ok(),
                };

                match &ev.command {
                    FactionCommand::List => {
                        let mut all = factions.iter().collect::<Vec<_>>();
                        if all.is_empty() {
                            ev.sender.write("There are no factions.", &mut evw_send_message);
                            continue;
                        }
                        all.sort_by(|a, b| a.name().cmp(b.name()));

                        ev.sender.write(format!("=== Factions ({}) ===", all.len()), &mut evw_send_message);
                        for faction in all {
                            let players = faction.players().map(|p| p.name()).collect::<Vec<_>>();
                            let players = if players.is_empty() {
                                "no players".to_owned()
                            } else {
                                players.join(", ")
                            };
                            ev.sender.write(format!("{} - {}", faction.name(), players), &mut evw_send_message);
                        }
                    }
                    FactionCommand::Create { name } => {
                        if name.len() > MAX_FACTION_NAME_LEN {
                            ev.sender.write(
                                format!("Faction name must be at most {MAX_FACTION_NAME_LEN} characters."),
                                &mut evw_send_message,
                            );
                            continue;
                        }

                        if !factions.is_name_unique(name) {
                            ev.sender
                                .write(format!("A faction named {name} already exists."), &mut evw_send_message);
                            continue;
                        }

                        let faction = Faction::new(name.clone(), vec![], Default::default(), Default::default());
                        info!("Creating faction {faction:?}");
                        factions.add_new_faction(faction);
                        ev.sender.write(format!("Created faction {name}."), &mut evw_send_message);
                    }
                    FactionCommand::Delete { name } => {
                        let Some(fac_id) = find_faction(&factions, name).map(|f| f.id()) else {
                            ev.sender.write(format!("Unable to find faction {name}."), &mut evw_send_message);
                            continue;
                        };

                        let Some(faction) = factions.remove_faction(&fac_id) else {
                            continue;
                        };

                        // Unloaded entities will keep a dangling FactionId, which is an expected state
                        // (see FactionId docs).
                        for (ent, _) in q_faction_members.iter().filter(|(_, id)| **id == fac_id) {
                            commands.entity(ent).remove::<FactionId>();
                        }

                        ev.sender
                            .write(format!("Deleted faction {}.", faction.name()), &mut evw_send_message);
                    }
                    FactionCommand::Set { receiver, faction } => {
                        let Some((player_ent, ent_id, player, cur_fac)) = find_player(receiver) else {
                            ev.sender
                                .write(format!("Unable to find player {receiver:?}"), &mut evw_send_message);
                            continue;
                        };

                        let Some(new_fac_id) = find_faction(&factions, faction).map(|f| f.id()) else {
                            ev.sender.write(format!("Unable to find faction {faction}."), &mut evw_send_message);
                            continue;
                        };

                        if cur_fac == Some(&new_fac_id) {
                            ev.sender
                                .write(format!("{} is already in that faction.", player.name()), &mut evw_send_message);
                            continue;
                        }

                        if let Some(old) = cur_fac.and_then(|id| factions.from_id_mut(id)) {
                            old.remove_player(*ent_id);
                        }

                        let new_fac = factions.from_id_mut(&new_fac_id).expect("Checked above");
                        new_fac.add_player(FactionPlayer::new(*ent_id, player));
                        commands.entity(player_ent).insert(new_fac_id).remove::<FactionInvites>();

                        ev.sender.write(
                            format!("Set {}'s faction to {}.", player.name(), new_fac.name()),
                            &mut evw_send_message,
                        );
                    }
                    FactionCommand::Remove { receiver } => {
                        let Some((player_ent, ent_id, player, cur_fac)) = find_player(receiver) else {
                            ev.sender
                                .write(format!("Unable to find player {receiver:?}"), &mut evw_send_message);
                            continue;
                        };

                        let Some(cur_fac) = cur_fac else {
                            ev.sender
                                .write(format!("{} is not in a faction.", player.name()), &mut evw_send_message);
                            continue;
                        };

                        if let Some(faction) = factions.from_id_mut(cur_fac) {
                            faction.remove_player(*ent_id);
                        }
                        commands.entity(player_ent).remove::<FactionId>();

                        ev.sender
                            .write(format!("Removed {} from their faction.", player.name()), &mut evw_send_message);
                    }
                }
            }
        },
    );
}
