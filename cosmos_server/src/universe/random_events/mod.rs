//! Random events are things that happen to players at random intervals as they explore the
//! universe, such as being ambushed by pirates or being approached by a merchant offering a quest.
//!
//! Events are hostile, positive or neutral ([`RandomEventCategory`]), and each category is paced
//! separately.
//!
//! # How an event happens
//!
//! Every 10 seconds ([`RandomEventSet::Pace`]):
//! 1. Each player has a countdown per [`RandomEventCategory`] ([`EventPacing`]). The
//!    [`Storyteller`] decides how fast it runs in their sector's danger level.
//! 2. Nearby players are grouped together, and a group's countdown is its lowest player's. Once
//!    it runs out (and the group is not in a quiet period after a previous event), the group is
//!    due for an event of that category.
//!
//! Then, for each due group:
//! 3. [`RandomEventSet::Evaluate`] - Every event of that category is asked if it can happen
//!    right now ([`RandomEvent::can_fire`]).
//! 4. [`RandomEventSet::Choose`] - One of the events that can happen is picked by
//!    [`RandomEvent::WEIGHT`]. If none can, the group stays due and tries again next time. A
//!    player can only have one event chosen per tick; if they are due for several categories,
//!    the first in [`RandomEventCategory::ALL`] that has an event able to happen wins.
//! 5. [`RandomEventSet::HandleEvents`] - The chosen event receives a [`RandomEventTriggered`]
//!    message, and makes itself happen.
//!
//! # Adding a new event
//! 1. Create a type that implements [`RandomEvent`]
//! 2. Register it with [`add_random_event`]
//! 3. Read [`RandomEventTriggered`] messages for that type in [`RandomEventSet::HandleEvents`]

use std::{marker::PhantomData, time::Duration};

use bevy::{
    ecs::system::{StaticSystemParam, SystemParam, SystemParamItem},
    platform::collections::HashSet,
    prelude::*,
    time::common_conditions::on_timer,
};
use cosmos_core::{
    entities::player::Player,
    physics::location::{Location, SECTOR_DIMENSIONS, Sector, SectorUnit},
    state::GameState,
    universe::SectorDangerRange,
    utils::random::random_range,
};

use crate::{
    entities::player::strength::{PlayerStrength, TotalTimePlayed},
    persistence::loading::LoadingBlueprintSystemSet,
    settings::ServerSettings,
    universe::UniverseSystems,
};

pub mod fleet;
pub mod hostile;
pub mod neutral;
pub mod positive;
pub mod storyteller;

use storyteller::{Storyteller, weighted_choice};

/// TODO: Load this from config
///
/// Total playtime (sec) is divided by this to calculate an event's difficulty budget.
const TIME_DIFFICULTY_CONSTANT: f32 = 80_000.0;

/// TODO: Load this from config
///
/// How much one player's strength will increase an event's difficulty budget.
const PLAYER_STRENGTH_INCREASE_FACTOR: f32 = 1.0;

/// How often the random event countdowns are advanced & checked
const RANDOM_EVENT_TICK: Duration = Duration::from_secs(10);

/// Players within this distance of each other will experience the same event together
const GROUP_DISTANCE: f32 = SECTOR_DIMENSIONS * 2.0 + 20.0;

/// Events will never be started closer than this to any player
const MIN_SPAWN_DISTANCE: f32 = 5000.0;

/// How many random locations are tried before giving up on finding a place to start an event
const MAX_SPAWN_TRIES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect)]
/// The general disposition of a random event towards the players.
///
/// Each category has its own countdown, so events in the same category are paced together.
pub enum RandomEventCategory {
    /// Events that put the player in danger (such as pirate ambushes).
    ///
    /// These never occur on peaceful servers.
    Hostile,
    /// Events that help the player (for example, a supply drop or a friendly escort).
    Positive,
    /// Events that are neither for nor against the player (such as a merchant offering a quest).
    Neutral,
}

impl RandomEventCategory {
    /// Every category, in priority order. If a player is due for several categories at once,
    /// the earliest one that has an event able to happen is chosen.
    pub const ALL: [Self; 3] = [Self::Hostile, Self::Positive, Self::Neutral];

    fn index(&self) -> usize {
        match self {
            Self::Hostile => 0,
            Self::Positive => 1,
            Self::Neutral => 2,
        }
    }

    fn enabled(&self, settings: &ServerSettings) -> bool {
        match self {
            Self::Hostile => !settings.peaceful,
            Self::Positive | Self::Neutral => true,
        }
    }
}

/// Something that randomly happens to players as they play.
///
/// Register this via [`add_random_event`], and respond to [`RandomEventTriggered<Self>`] messages
/// to make it happen.
pub trait RandomEvent: TypePath + Send + Sync + 'static {
    /// The category this event belongs to. Events in a category share a countdown.
    const CATEGORY: RandomEventCategory;
    /// How likely this event is to be chosen compared to other events in its category that can
    /// happen at the same time.
    const WEIGHT: f32;

    /// Any world data [`Self::can_fire`] needs. Use `()` if none is needed.
    ///
    /// Queries must use `'static` lifetimes, e.g. `Query<'static, 'static, &'static Location>`.
    type Param: SystemParam + 'static;

    /// Event-specific checks for if this event is enabled on this server.
    ///
    /// Category-wide checks (such as hostile events being disabled on peaceful servers) are
    /// already handled for you.
    fn enabled(_settings: &ServerSettings) -> bool {
        true
    }

    /// Can this event happen to this group of players right now?
    ///
    /// If this returns false, another event of the same category may be chosen instead.
    fn can_fire(_context: &RandomEventContext, _param: &mut SystemParamItem<Self::Param>) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect)]
/// Identifies a type of [`RandomEvent`] by its type path, so it shows up readably in the inspector.
pub struct RandomEventId(&'static str);

impl RandomEventId {
    /// The id of this event type
    pub fn of<E: RandomEvent>() -> Self {
        Self(E::type_path())
    }
}

#[derive(Debug, Clone, Reflect)]
/// Everything known about the group of players an event is happening to
pub struct RandomEventContext {
    /// The category of event being chosen
    pub category: RandomEventCategory,
    /// The players experiencing this event
    pub players: Vec<Entity>,
    /// The sector the group of players is centered around
    pub sector: Sector,
    /// The danger level of [`Self::sector`]
    pub danger: SectorDangerRange,
    /// A location near (but not too near) the players that the event should take place at
    pub spawn_origin: Location,
    /// The combined playtime of every player in the group
    pub total_time_played: TotalTimePlayed,
    /// The combined strength of every player in the group
    pub total_strength: PlayerStrength,
    /// How much difficulty this event should have. Already scaled by the [`Storyteller`].
    pub budget: u32,
}

impl RandomEventContext {
    /// The center of the group of players
    pub fn center(&self) -> Location {
        Location::new(Vec3::ZERO, self.sector)
    }

    /// The point opposite [`Self::spawn_origin`] on the other side of the players. Useful for
    /// events that surround the players.
    pub fn opposite_origin(&self) -> Location {
        let center = self.center();
        let offset = (self.spawn_origin - center).absolute_coords_f32();
        center + -offset
    }

    /// Returns true if this location is within `distance` of the center of the group
    pub fn is_near(&self, location: &Location, distance: f32) -> bool {
        let center = self.center();
        center.is_within_reasonable_range(location) && center.distance_sqrd(location) <= distance * distance
    }
}

#[derive(Message)]
/// Sent when this random event has been chosen to happen to a group of players.
///
/// Read these in [`RandomEventSet::HandleEvents`] to make the event actually happen.
pub struct RandomEventTriggered<E: RandomEvent> {
    /// Information about who this is happening to and where
    pub context: RandomEventContext,
    _phantom: PhantomData<E>,
}

#[derive(Debug, Clone, Copy, Default, Reflect)]
struct CategoryCountdown {
    remaining_secs: f64,
    max_secs: f64,
}

impl CategoryCountdown {
    fn new(secs: f64) -> Self {
        Self {
            remaining_secs: secs,
            max_secs: secs,
        }
    }

    fn advance(&mut self, secs: f64) {
        self.remaining_secs = (self.remaining_secs - secs).min(self.max_secs);
    }
}

#[derive(Component, Debug, Reflect)]
/// Goes on the player and tracks when they will next experience each category of random event.
pub struct EventPacing {
    /// Indexed by [`RandomEventCategory::index`]
    countdowns: [CategoryCountdown; RandomEventCategory::ALL.len()],
    quiet_secs: f64,
    forced: Option<RandomEventId>,
}

impl EventPacing {
    fn new(storyteller: &Storyteller) -> Self {
        Self {
            countdowns: RandomEventCategory::ALL.map(|c| CategoryCountdown::new(storyteller.pacing(c).roll_first_delay())),
            quiet_secs: 0.0,
            forced: None,
        }
    }

    fn countdown(&self, category: RandomEventCategory) -> &CategoryCountdown {
        &self.countdowns[category.index()]
    }

    fn countdown_mut(&mut self, category: RandomEventCategory) -> &mut CategoryCountdown {
        &mut self.countdowns[category.index()]
    }

    /// Makes this event the next one to happen in its category, as soon as it is able to (such
    /// as the player entering a dangerous sector for hostile events). Skips any quiet period.
    pub fn force_next<E: RandomEvent>(&mut self) {
        *self.countdown_mut(E::CATEGORY) = CategoryCountdown::new(0.0);
        self.quiet_secs = 0.0;
        self.forced = Some(RandomEventId::of::<E>());
    }

    /// How long until this category's countdown runs out, if it counts down at normal speed.
    pub fn time_until(&self, category: RandomEventCategory) -> Duration {
        Duration::from_secs_f64(self.countdown(category).remaining_secs.max(0.0))
    }
}

#[derive(Debug, Reflect)]
/// An event that can happen to a [`PendingEvent`]'s group
struct Candidate {
    id: RandomEventId,
    weight: f32,
}

#[derive(Debug, Reflect)]
/// A group of players that is due for an event
struct PendingEvent {
    context: RandomEventContext,
    candidates: Vec<Candidate>,
    forced: Option<RandomEventId>,
}

#[derive(Resource, Default, Debug, Reflect)]
#[reflect(Resource, Debug)]
/// Groups that are due for an event, waiting for events to say if they can happen.
struct PendingRandomEvents(Vec<PendingEvent>);

#[derive(Resource, Default, Debug, Reflect)]
#[reflect(Resource, Debug)]
/// Events that have been chosen, waiting to be sent to their handlers.
struct ChosenRandomEvents(Vec<(RandomEventId, RandomEventContext)>);

#[derive(Resource, Default, Debug, Reflect)]
#[reflect(Resource, Debug)]
/// Every category that has at least one event registered. Categories without any events are
/// skipped entirely.
struct RegisteredRandomEventCategories(HashSet<RandomEventCategory>);

fn add_pacing(q_players: Query<Entity, (With<Player>, Without<EventPacing>)>, storyteller: Res<Storyteller>, mut commands: Commands) {
    for ent in q_players.iter() {
        commands.entity(ent).insert(EventPacing::new(&storyteller));
    }
}

struct PlayerInfo {
    entity: Entity,
    location: Location,
    danger: SectorDangerRange,
    quiet_secs: f64,
    forced: Option<RandomEventId>,
    time_played: TotalTimePlayed,
    strength: PlayerStrength,
    countdowns: [f64; RandomEventCategory::ALL.len()],
}

struct PlayerGroup {
    sector: Sector,
    danger: SectorDangerRange,
    remaining_secs: f64,
    quiet_secs: f64,
    forced: Option<RandomEventId>,
    players: Vec<Entity>,
    total_time_played: TotalTimePlayed,
    total_strength: PlayerStrength,
}

fn tick_pacing(
    mut q_players: Query<(Entity, &Location, &mut EventPacing, &TotalTimePlayed, &PlayerStrength), With<Player>>,
    universe: Res<UniverseSystems>,
    settings: Res<ServerSettings>,
    storyteller: Res<Storyteller>,
    registered: Res<RegisteredRandomEventCategories>,
    mut pending: ResMut<PendingRandomEvents>,
    mut chosen: ResMut<ChosenRandomEvents>,
) {
    // These should have been consumed by now - anything left was for an unregistered event.
    pending.0.clear();
    chosen.0.clear();

    let tick = RANDOM_EVENT_TICK.as_secs_f64();

    let mut players = vec![];
    for (entity, location, mut pacing, time_played, strength) in q_players.iter_mut() {
        let danger = universe
            .system(location.get_system_coordinates())
            .map(|x| x.sector_danger(location.sector()))
            .unwrap_or_default()
            .sector_danger_range();

        pacing.quiet_secs = (pacing.quiet_secs - tick).max(0.0);

        for category in RandomEventCategory::ALL {
            if category.enabled(&settings) {
                let rate = storyteller.pacing(category).danger_rates.rate(danger);
                pacing.countdown_mut(category).advance(tick * rate);
            }
        }

        players.push(PlayerInfo {
            entity,
            location: *location,
            danger,
            quiet_secs: pacing.quiet_secs,
            forced: pacing.forced,
            time_played: *time_played,
            strength: *strength,
            countdowns: RandomEventCategory::ALL.map(|c| pacing.countdown(c).remaining_secs),
        });
    }

    let player_locations = players.iter().map(|p| p.location).collect::<Vec<_>>();

    // Pending events are pushed in category priority order, which `choose_events` relies on.
    for category in RandomEventCategory::ALL {
        if !category.enabled(&settings) || !registered.0.contains(&category) {
            continue;
        }

        let pacing = storyteller.pacing(category);

        let mut groups: Vec<PlayerGroup> = vec![];
        for player in players.iter() {
            if pacing.danger_rates.rate(player.danger) <= 0.0 {
                // This category cannot happen here
                continue;
            }

            let remaining_secs = player.countdowns[category.index()];

            if let Some(group) = groups.iter_mut().find(|g| {
                player.location.is_within_reasonable_range_sector(g.sector)
                    && Location::new(Vec3::ZERO, g.sector - player.location.sector).distance_sqrd(&Location::ZERO)
                        <= GROUP_DISTANCE * GROUP_DISTANCE
            }) {
                group.remaining_secs = group.remaining_secs.min(remaining_secs);
                group.quiet_secs = group.quiet_secs.max(player.quiet_secs);
                group.forced = group.forced.or(player.forced);
                group.total_time_played.time_sec += player.time_played.time_sec;
                group.total_strength.0 += player.strength.0;
                group.players.push(player.entity);
            } else {
                groups.push(PlayerGroup {
                    sector: player.location.sector,
                    danger: player.danger,
                    remaining_secs,
                    quiet_secs: player.quiet_secs,
                    forced: player.forced,
                    players: vec![player.entity],
                    total_time_played: player.time_played,
                    total_strength: player.strength,
                });
            }
        }

        for group in groups {
            if group.remaining_secs > 0.0 || group.quiet_secs > 0.0 {
                continue;
            }

            let Some(spawn_origin) = find_spawn_origin(group.sector, &player_locations) else {
                // Try again next tick
                continue;
            };

            let base_budget = group.total_time_played.time_sec as f32 / TIME_DIFFICULTY_CONSTANT
                + group.total_strength.0 * PLAYER_STRENGTH_INCREASE_FACTOR;
            let budget = (base_budget * pacing.budget_scale * storyteller.roll_budget_multiplier()).ceil() as u32;

            pending.0.push(PendingEvent {
                context: RandomEventContext {
                    category,
                    players: group.players,
                    sector: group.sector,
                    danger: group.danger,
                    spawn_origin,
                    total_time_played: group.total_time_played,
                    total_strength: group.total_strength,
                    budget,
                },
                candidates: vec![],
                forced: group.forced,
            });
        }
    }
}

fn evaluate_event<E: RandomEvent>(
    mut pending: ResMut<PendingRandomEvents>,
    settings: Res<ServerSettings>,
    mut param: StaticSystemParam<E::Param>,
) {
    if pending.0.is_empty() || !E::enabled(&settings) {
        return;
    }

    for event in pending.0.iter_mut().filter(|e| e.context.category == E::CATEGORY) {
        if E::can_fire(&event.context, &mut param) {
            event.candidates.push(Candidate {
                id: RandomEventId::of::<E>(),
                weight: E::WEIGHT,
            });
        }
    }
}

fn choose_events(
    mut pending: ResMut<PendingRandomEvents>,
    mut chosen: ResMut<ChosenRandomEvents>,
    mut q_pacing: Query<&mut EventPacing>,
    storyteller: Res<Storyteller>,
) {
    // Players can only have one event chosen per tick. Pending events are in category priority
    // order, so higher priority categories get the first chance.
    let mut claimed = HashSet::new();

    for event in pending.0.drain(..) {
        if event.context.players.iter().any(|p| claimed.contains(p)) {
            // Already got an event this tick - stay due and try again later
            continue;
        }

        let forced = event.forced.filter(|f| event.candidates.iter().any(|c| c.id == *f));

        let Some(choice) = forced.or_else(|| weighted_choice(&event.candidates, |c| c.weight, storyteller.weight_mode).map(|c| c.id))
        else {
            // Nothing can happen right now - this group stays due and will try again next tick.
            info!("No event can happen right now - no choice was good.");
            continue;
        };

        claimed.extend(event.context.players.iter().copied());

        let category = event.context.category;
        let next_delay = storyteller.pacing(category).roll_delay();
        for &player in &event.context.players {
            let Ok(mut pacing) = q_pacing.get_mut(player) else {
                continue;
            };

            *pacing.countdown_mut(category) = CategoryCountdown::new(next_delay);
            pacing.quiet_secs = storyteller.quiet_period.as_secs_f64();
            if pacing.forced == Some(choice) {
                pacing.forced = None;
            }
        }

        chosen.0.push((choice, event.context));
    }
}

fn dispatch_event<E: RandomEvent>(mut chosen: ResMut<ChosenRandomEvents>, mut mw_triggered: MessageWriter<RandomEventTriggered<E>>) {
    let id = RandomEventId::of::<E>();

    chosen.0.retain(|(event_id, context)| {
        if *event_id != id {
            return true;
        }

        info!(
            "Random event {} happening to {} player(s) near {} (budget {}).",
            E::short_type_path(),
            context.players.len(),
            context.sector,
            context.budget
        );

        mw_triggered.write(RandomEventTriggered {
            context: context.clone(),
            _phantom: PhantomData,
        });

        false
    });
}

/// Finds a location in a sector adjacent to this one that isn't too close to any player.
fn find_spawn_origin(sector: Sector, player_locations: &[Location]) -> Option<Location> {
    fn random_offset() -> SectorUnit {
        random_range(-1.0, 1.0).round() as SectorUnit
    }

    fn random_coord() -> f32 {
        random_range(-SECTOR_DIMENSIONS / 2.0, SECTOR_DIMENSIONS / 2.0)
    }

    for _ in 0..MAX_SPAWN_TRIES {
        let spawn_sector = sector + Sector::new(random_offset(), random_offset(), random_offset());

        // Don't spawn directly on top of players
        if spawn_sector == sector {
            continue;
        }

        let origin = Location::new(Vec3::new(random_coord(), random_coord(), random_coord()), spawn_sector);

        if player_locations
            .iter()
            .any(|loc| loc.is_within_reasonable_range(&origin) && loc.distance_sqrd(&origin) < MIN_SPAWN_DISTANCE * MIN_SPAWN_DISTANCE)
        {
            continue;
        }

        return Some(origin);
    }

    None
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// The stages of random event processing, in order
pub enum RandomEventSet {
    /// Countdowns are advanced, and groups of players that are due for an event are found.
    Pace,
    /// Each event checks if it can happen to the groups that are due.
    Evaluate,
    /// One event is chosen for each group that is due.
    Choose,
    /// [`RandomEventTriggered`] messages are sent for the chosen events.
    Dispatch,
    /// Read [`RandomEventTriggered`] messages here and make the events happen.
    HandleEvents,
}

/// Registers a new [`RandomEvent`] that can happen to players.
///
/// Make sure to respond to its [`RandomEventTriggered`] messages in [`RandomEventSet::HandleEvents`].
pub fn add_random_event<E: RandomEvent>(app: &mut App) {
    app.init_resource::<RegisteredRandomEventCategories>();
    app.world_mut()
        .resource_mut::<RegisteredRandomEventCategories>()
        .0
        .insert(E::CATEGORY);

    app.add_message::<RandomEventTriggered<E>>().add_systems(
        FixedUpdate,
        (
            evaluate_event::<E>.in_set(RandomEventSet::Evaluate),
            dispatch_event::<E>.in_set(RandomEventSet::Dispatch),
        ),
    );
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        FixedUpdate,
        (
            RandomEventSet::Pace,
            RandomEventSet::Evaluate,
            RandomEventSet::Choose,
            RandomEventSet::Dispatch,
            RandomEventSet::HandleEvents,
        )
            .chain()
            .before(LoadingBlueprintSystemSet::BeginLoadingBlueprints)
            .run_if(in_state(GameState::Playing)),
    )
    .init_resource::<PendingRandomEvents>()
    .init_resource::<ChosenRandomEvents>()
    .init_resource::<RegisteredRandomEventCategories>()
    .add_systems(
        FixedUpdate,
        (
            (add_pacing, tick_pacing.run_if(on_timer(RANDOM_EVENT_TICK)))
                .chain()
                .in_set(RandomEventSet::Pace),
            choose_events.in_set(RandomEventSet::Choose),
        ),
    )
    .register_type::<EventPacing>()
    .register_type::<PendingRandomEvents>()
    .register_type::<ChosenRandomEvents>()
    .register_type::<RegisteredRandomEventCategories>();

    storyteller::register(app);
    hostile::register(app);
    positive::register(app);
    neutral::register(app);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    const HOSTILE_TEST: RandomEventId = RandomEventId("hostile_test");
    const NEUTRAL_TEST: RandomEventId = RandomEventId("neutral_test");

    fn context(category: RandomEventCategory, players: Vec<Entity>) -> RandomEventContext {
        RandomEventContext {
            category,
            players,
            sector: Sector::ZERO,
            danger: SectorDangerRange::Neutral,
            spawn_origin: Location::ZERO,
            total_time_played: TotalTimePlayed::default(),
            total_strength: PlayerStrength::default(),
            budget: 1,
        }
    }

    fn pending(category: RandomEventCategory, player: Entity, candidate: Option<RandomEventId>) -> PendingEvent {
        PendingEvent {
            context: context(category, vec![player]),
            candidates: candidate.map(|id| Candidate { id, weight: 1.0 }).into_iter().collect(),
            forced: None,
        }
    }

    /// Runs `choose_events` for one player, returning which events were chosen
    fn choose(events: impl FnOnce(Entity) -> Vec<PendingEvent>) -> Vec<RandomEventId> {
        let mut world = World::new();
        let storyteller = Storyteller::balanced();
        let player = world.spawn(EventPacing::new(&storyteller)).id();
        world.insert_resource(storyteller);
        world.insert_resource(PendingRandomEvents(events(player)));
        world.init_resource::<ChosenRandomEvents>();

        world.run_system_once(choose_events).unwrap();

        assert!(world.resource::<PendingRandomEvents>().0.is_empty());
        world.resource::<ChosenRandomEvents>().0.iter().map(|(id, _)| *id).collect()
    }

    #[test]
    fn higher_priority_category_wins() {
        let chosen = choose(|p| {
            vec![
                pending(RandomEventCategory::Hostile, p, Some(HOSTILE_TEST)),
                pending(RandomEventCategory::Neutral, p, Some(NEUTRAL_TEST)),
            ]
        });
        assert_eq!(chosen, vec![HOSTILE_TEST]);
    }

    #[test]
    fn category_with_nothing_to_fire_does_not_block_others() {
        let chosen = choose(|p| {
            vec![
                pending(RandomEventCategory::Hostile, p, None),
                pending(RandomEventCategory::Neutral, p, Some(NEUTRAL_TEST)),
            ]
        });
        assert_eq!(chosen, vec![NEUTRAL_TEST]);
    }

    #[test]
    fn every_category_has_its_own_countdown() {
        let mut pacing = EventPacing::new(&Storyteller::balanced());
        for (i, category) in RandomEventCategory::ALL.into_iter().enumerate() {
            assert_eq!(category.index(), i);
            pacing.countdown_mut(category).remaining_secs = i as f64;
        }
        for (i, category) in RandomEventCategory::ALL.into_iter().enumerate() {
            assert_eq!(pacing.countdown(category).remaining_secs, i as f64);
        }
    }
}
