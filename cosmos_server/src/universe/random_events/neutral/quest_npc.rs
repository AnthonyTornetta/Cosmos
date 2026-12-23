//! A merchant ship with a quest to offer approaches the players.

use bevy::prelude::*;
use cosmos_core::{
    physics::location::{Location, SECTOR_DIMENSIONS},
    structure::shared::MeltingDown,
};

use crate::{
    ai::quest_npc::MerchantFederation,
    settings::ServerSettings,
    universe::{
        random_events::{
            RandomEvent, RandomEventCategory, RandomEventContext, RandomEventSet, RandomEventTriggered, add_random_event,
            fleet::escalating_fleet,
        },
        spawners::{
            pirate::Pirate,
            quest_npc::{MerchantNeedsSpawned, MerchantSpawningSet},
        },
    },
};

/// The maximum difficulty of merchant ship we can spawn. This is NOT the total difficulty.
const MAX_MERCHANT_DIFFICULTY: u32 = 0;

/// Merchants won't approach if another merchant, or any pirate, is within this distance.
const NEARBY_DISTANCE: f32 = SECTOR_DIMENSIONS * 2.0;

#[derive(Reflect)]
/// A merchant ship approaches the players, offering them a quest.
pub struct QuestNpcEncounter;

type ShipsQuery<T> = Query<'static, 'static, &'static Location, (With<T>, Without<MeltingDown>)>;

impl RandomEvent for QuestNpcEncounter {
    const CATEGORY: RandomEventCategory = RandomEventCategory::Neutral;
    const WEIGHT: f32 = 1.0;

    type Param = (ShipsQuery<MerchantFederation>, ShipsQuery<Pirate>);

    fn enabled(settings: &ServerSettings) -> bool {
        settings.spawn_merchant_ships
    }

    fn can_fire(
        context: &RandomEventContext,
        (q_merchants, q_pirates): &mut (
            Query<&Location, (With<MerchantFederation>, Without<MeltingDown>)>,
            Query<&Location, (With<Pirate>, Without<MeltingDown>)>,
        ),
    ) -> bool {
        context.budget > 0
            && !q_merchants
                .iter()
                .chain(q_pirates.iter())
                .any(|loc| context.is_near(loc, NEARBY_DISTANCE))
    }
}

fn spawn_merchant_fleet(mut commands: Commands, mut mr_triggered: MessageReader<RandomEventTriggered<QuestNpcEncounter>>) {
    for ev in mr_triggered.read() {
        let context = &ev.context;

        for ship in escalating_fleet(context.spawn_origin, context.budget, MAX_MERCHANT_DIFFICULTY) {
            commands.spawn((
                Name::new("Loading Merchant Ship"),
                MerchantNeedsSpawned {
                    location: ship.location,
                    difficulty: ship.difficulty,
                    heading_towards: context.center(),
                },
            ));
        }
    }
}

pub(super) fn register(app: &mut App) {
    add_random_event::<QuestNpcEncounter>(app);

    app.add_systems(
        FixedUpdate,
        spawn_merchant_fleet
            .in_set(RandomEventSet::HandleEvents)
            .before(MerchantSpawningSet::MerchantSpawningLogic),
    );
}
