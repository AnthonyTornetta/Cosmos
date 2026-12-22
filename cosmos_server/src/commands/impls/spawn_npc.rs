use bevy::prelude::*;
use bevy_rapier3d::prelude::Velocity;
use cosmos_core::{
    entities::{npc::person::PersonNPC, player::Player},
    physics::location::{Location, SetPosition},
};

use crate::{commands::SendCommandMessageMessage, entities::player::PlayerLooking};

use super::super::prelude::*;

/// How far in front of the player the NPC will be spawned
const SPAWN_DISTANCE: f32 = 2.0;

struct SpawnNpcCommand {
    name: Option<String>,
}

impl CosmosCommandType for SpawnNpcCommand {
    fn from_input(ev: &CosmosCommandSent) -> Result<Self, ArgumentError> {
        Ok(Self {
            name: (!ev.args.is_empty()).then(|| ev.args.join(" ")),
        })
    }
}

pub(super) fn register(app: &mut App) {
    create_cosmos_command::<SpawnNpcCommand, _>(
        ServerCommand::new(
            "cosmos:spawn-npc",
            "(name)",
            "Spawns a person NPC with the given name in front of you.",
        ),
        app,
        |mut evr_command: MessageReader<CommandMessage<SpawnNpcCommand>>,
         mut evw_send_message: MessageWriter<SendCommandMessageMessage>,
         q_players: Query<(&Location, &GlobalTransform, &PlayerLooking), With<Player>>,
         mut commands: Commands| {
            for ev in evr_command.read() {
                let Some((location, g_trans, looking)) = ev.sender.entity().and_then(|e| q_players.get(e).ok()) else {
                    ev.sender.write("This command can only be used by a player!", &mut evw_send_message);
                    continue;
                };

                // Spawn the NPC level with the player, in the direction they're looking
                let mut forward = looking.rotation * Vec3::NEG_Z;
                forward.y = 0.0;
                let forward = forward.normalize_or(Vec3::NEG_Z);

                let rotation = g_trans.rotation();
                let spawn_loc = *location + rotation * (forward * SPAWN_DISTANCE);

                let name = ev.command.name.clone().unwrap_or_else(|| "Person".into());

                commands.spawn((
                    PersonNPC::new(name.clone()),
                    spawn_loc,
                    Transform::from_rotation(rotation),
                    SetPosition::Transform,
                    Velocity::default(),
                ));

                ev.sender.write(format!("Spawned NPC {name}."), &mut evw_send_message);
            }
        },
    );
}
