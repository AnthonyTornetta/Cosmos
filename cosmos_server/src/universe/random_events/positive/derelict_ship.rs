//! A derelict ship is found drifting near the players, with loot left aboard.

use bevy::prelude::*;
use cosmos_core::{
    entities::player::Player,
    netty::sync::{IdentifiableComponent, events::server_event::NettyMessageWriter},
    notifications::Notification,
    physics::location::{Location, SECTOR_DIMENSIONS},
    registry::Registry,
    utils::{quat_math::random_quat, random::random_range},
};
use rand::rng;
use serde::{Deserialize, Serialize};

use crate::{
    loot::{LootTable, NeedsLootGenerated},
    persistence::{
        loading::NeedsBlueprintLoaded,
        make_persistent::{DefaultPersistentComponent, make_persistent},
    },
    universe::random_events::{
        RandomEvent, RandomEventCategory, RandomEventContext, RandomEventSet, RandomEventTriggered, add_random_event,
    },
};

/// TODO: Make a proper derelict blueprint. This borrows the tutorial's abandoned stash for now.
const DERELICT_BLUEPRINT: &str = "default_blueprints/quests/tutorial/abandon_stash.bp";

/// Fills the derelict's loot blocks. See `assets/cosmos/loot/derelict_ship.json`.
const DERELICT_LOOT_TABLE: &str = "cosmos:derelict_ship";

/// A new derelict won't be found if another one is within this distance.
const NEARBY_DISTANCE: f32 = SECTOR_DIMENSIONS;

/// The derelict is placed between these distances from one of the players.
const MIN_DISTANCE: f32 = 2_000.0;
const MAX_DISTANCE: f32 = 4_000.0;

#[derive(Component, Serialize, Deserialize, Debug, Reflect)]
/// A ship spawned by the [`DerelictShipSighting`] event.
pub struct DerelictShip;

impl IdentifiableComponent for DerelictShip {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:derelict_ship"
    }
}

impl DefaultPersistentComponent for DerelictShip {}

#[derive(Reflect)]
/// The players' scanners pick up an abandoned ship nearby, with loot left aboard.
pub struct DerelictShipSighting;

impl RandomEvent for DerelictShipSighting {
    const CATEGORY: RandomEventCategory = RandomEventCategory::Positive;
    const WEIGHT: f32 = 1.0;

    type Param = Query<'static, 'static, &'static Location, With<DerelictShip>>;

    fn can_fire(context: &RandomEventContext, q_derelicts: &mut Query<&Location, With<DerelictShip>>) -> bool {
        !q_derelicts.iter().any(|loc| context.is_near(loc, NEARBY_DISTANCE))
    }
}

fn spawn_derelict(
    mut commands: Commands,
    mut mr_triggered: MessageReader<RandomEventTriggered<DerelictShipSighting>>,
    q_players: Query<(&Location, &Player)>,
    loot: Res<Registry<LootTable>>,
    mut nevw_notification: NettyMessageWriter<Notification>,
) {
    for ev in mr_triggered.read() {
        let context = &ev.context;

        // Place it near a random player in the group, so someone is close enough to notice it
        let Some(&near) = context.players.get(rand::random_range(0..context.players.len().max(1))) else {
            continue;
        };
        let Ok((near_loc, _)) = q_players.get(near) else {
            continue;
        };

        let Some(needs_loot) = NeedsLootGenerated::from_loot_id(DERELICT_LOOT_TABLE, &loot) else {
            error!("Missing loot table {DERELICT_LOOT_TABLE} - cannot spawn derelict ship.");
            continue;
        };

        let distance = random_range(MIN_DISTANCE, MAX_DISTANCE);

        commands.spawn((
            Name::new("Derelict Ship"),
            NeedsBlueprintLoaded {
                path: DERELICT_BLUEPRINT.into(),
                spawn_at: *near_loc + random_quat(&mut rng()) * Vec3::new(0.0, 0.0, distance),
                rotation: random_quat(&mut rng()),
            },
            needs_loot,
            DerelictShip,
        ));

        for (_, player) in context.players.iter().filter_map(|&p| q_players.get(p).ok()) {
            nevw_notification.write(
                Notification::info("Your scanners picked up a derelict ship nearby. There may be something left aboard."),
                player.client_id(),
            );
        }
    }
}

pub(super) fn register(app: &mut App) {
    make_persistent::<DerelictShip>(app);
    add_random_event::<DerelictShipSighting>(app);

    app.add_systems(FixedUpdate, spawn_derelict.in_set(RandomEventSet::HandleEvents))
        .register_type::<DerelictShip>();
}
