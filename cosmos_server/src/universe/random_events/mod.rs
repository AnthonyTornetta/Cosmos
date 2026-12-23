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
    netty::sync::{IdentifiableComponent, events::server_event::NettyMessageWriter},
    physics::location::{Location, SECTOR_DIMENSIONS, Sector, SectorUnit},
    state::GameState,
    universe::{SectorDangerRange, random_events::RandomEventStartedMessage},
    utils::random::random_range,
};
use serde::{Deserialize, Serialize};

use crate::{
    entities::player::strength::{PlayerStrength, TotalTimePlayed},
    persistence::{
        loading::LoadingBlueprintSystemSet,
        make_persistent::{DefaultPersistentComponent, make_persistent},
    },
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

pub use cosmos_core::universe::random_events::RandomEventCategory;

/// Is this category of event allowed to happen on this server?
fn category_enabled(category: RandomEventCategory, settings: &ServerSettings) -> bool {
    match category {
        RandomEventCategory::Hostile => !settings.peaceful,
        RandomEventCategory::Positive | RandomEventCategory::Neutral => true,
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
    /// A short name shown to the players when this event happens, such as "Pirate ambush"
    const TITLE: &'static str;
    /// A sentence shown under [`Self::TITLE`] telling the players what is happening
    const DESCRIPTION: &'static str;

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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize)]
/// Identifies a type of [`RandomEvent`] by its type path, so it shows up readably in the inspector.
pub struct RandomEventId(String);

impl RandomEventId {
    /// The id of this event type
    pub fn of<E: RandomEvent>() -> Self {
        Self(E::type_path().into())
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

#[derive(Debug, Clone, Copy, Default, Reflect, Serialize, Deserialize)]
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

#[derive(Component, Debug, Reflect, Serialize, Deserialize)]
/// Goes on the player and tracks when they will next experience each category of random event.
pub struct EventPacing {
    /// Indexed by [`RandomEventCategory::index`]
    countdowns: [CategoryCountdown; RandomEventCategory::ALL.len()],
    quiet_secs: f64,
    forced: Option<RandomEventId>,
}

impl IdentifiableComponent for EventPacing {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:event_pacing"
    }
}

impl DefaultPersistentComponent for EventPacing {}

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

#[derive(Debug, thiserror::Error)]
/// Why [`RandomEventTriggers::trigger`] failed
pub enum TriggerRandomEventError {
    /// No event is registered with this name
    #[error("There is no random event called '{0}'.")]
    UnknownEvent(String),
    /// The entity given isn't a player
    #[error("That entity isn't a player.")]
    NotAPlayer,
    /// No place was found nearby for the event to start
    #[error("Couldn't find a place near the player for the event to start - try again.")]
    NoSpawnLocation,
}

#[derive(SystemParam)]
/// Lists random events, and makes them happen on demand (such as from a command).
pub struct RandomEventTriggers<'w, 's> {
    registered: Res<'w, RegisteredRandomEvents>,
    chosen: ResMut<'w, ChosenRandomEvents>,
    q_players: Query<'w, 's, (&'static Location, &'static TotalTimePlayed, &'static PlayerStrength), With<Player>>,
    universe: Res<'w, UniverseSystems>,
    storyteller: Res<'w, Storyteller>,
}

impl RandomEventTriggers<'_, '_> {
    /// Every registered random event
    pub fn registered(&self) -> &RegisteredRandomEvents {
        &self.registered
    }

    /// Makes this event happen to this player right away (at the next [`RandomEventSet::Dispatch`]).
    ///
    /// This skips the event's countdown, the quiet period, and whether it is enabled or able to
    /// happen right now. The player's pacing is left alone. The budget is at least 1, so the event
    /// always has something to spend.
    pub fn trigger(&mut self, event_name: &str, player: Entity) -> Result<RegisteredRandomEvent, TriggerRandomEventError> {
        let event = self
            .registered
            .from_name(event_name)
            .ok_or_else(|| TriggerRandomEventError::UnknownEvent(event_name.to_owned()))?
            .clone();

        let (location, time_played, strength) = self.q_players.get(player).map_err(|_| TriggerRandomEventError::NotAPlayer)?;

        let spawn_origin = find_spawn_origin(location.sector, &[*location]).ok_or(TriggerRandomEventError::NoSpawnLocation)?;

        let context = RandomEventContext {
            category: event.category,
            players: vec![player],
            sector: location.sector,
            danger: danger_at(&self.universe, location),
            spawn_origin,
            total_time_played: *time_played,
            total_strength: *strength,
            budget: event_budget(event.category, time_played, strength, &self.storyteller).max(1),
        };

        self.chosen.0.push((event.id.clone(), context));

        Ok(event)
    }
}

fn always_enabled() -> fn(&ServerSettings) -> bool {
    |_| true
}

#[derive(Debug, Clone, Reflect)]
/// A [`RandomEvent`] that has been registered via [`add_random_event`]
pub struct RegisteredRandomEvent {
    id: RandomEventId,
    /// What this event is called in commands, such as `pirate_ambush`
    pub name: String,
    /// See [`RandomEvent::CATEGORY`]
    pub category: RandomEventCategory,
    /// See [`RandomEvent::TITLE`]
    pub title: &'static str,
    /// See [`RandomEvent::WEIGHT`]
    pub weight: f32,
    #[reflect(ignore, default = "always_enabled")]
    enabled: fn(&ServerSettings) -> bool,
}

impl RegisteredRandomEvent {
    /// Can this event happen on this server? Disabled events can still be triggered by command.
    pub fn enabled(&self, settings: &ServerSettings) -> bool {
        category_enabled(self.category, settings) && (self.enabled)(settings)
    }
}

#[derive(Resource, Default, Debug, Reflect)]
#[reflect(Resource, Debug)]
/// Every random event that can happen, in the order they were registered.
pub struct RegisteredRandomEvents(Vec<RegisteredRandomEvent>);

impl RegisteredRandomEvents {
    /// Iterates over every registered event
    pub fn iter(&self) -> impl Iterator<Item = &RegisteredRandomEvent> {
        self.0.iter()
    }

    /// Finds the event with this [`RegisteredRandomEvent::name`] (ignoring case)
    pub fn from_name(&self, name: &str) -> Option<&RegisteredRandomEvent> {
        self.0.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// Is there at least one event in this category? Categories without any events are skipped.
    fn has_category(&self, category: RandomEventCategory) -> bool {
        self.0.iter().any(|e| e.category == category)
    }
}

/// Turns a type name like `PirateAmbush` into `pirate_ambush`
fn snake_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i != 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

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

/// The danger level of the sector at this location
fn danger_at(universe: &UniverseSystems, location: &Location) -> SectorDangerRange {
    universe
        .system(location.get_system_coordinates())
        .map(|x| x.sector_danger(location.sector()))
        .unwrap_or_default()
        .sector_danger_range()
}

/// How much difficulty an event in this category should have for a group of players
fn event_budget(
    category: RandomEventCategory,
    total_time_played: &TotalTimePlayed,
    total_strength: &PlayerStrength,
    storyteller: &Storyteller,
) -> u32 {
    let base_budget = total_time_played.time_sec as f32 / TIME_DIFFICULTY_CONSTANT + total_strength.0 * PLAYER_STRENGTH_INCREASE_FACTOR;
    (base_budget * storyteller.pacing(category).budget_scale * storyteller.roll_budget_multiplier()).ceil() as u32
}

fn tick_pacing(
    mut q_players: Query<(Entity, &Location, &mut EventPacing, &TotalTimePlayed, &PlayerStrength), With<Player>>,
    universe: Res<UniverseSystems>,
    settings: Res<ServerSettings>,
    storyteller: Res<Storyteller>,
    registered: Res<RegisteredRandomEvents>,
    mut pending: ResMut<PendingRandomEvents>,
) {
    // These should have been consumed by now - anything left was for an unregistered event.
    pending.0.clear();

    let tick = RANDOM_EVENT_TICK.as_secs_f64();

    let mut players = vec![];
    for (entity, location, mut pacing, time_played, strength) in q_players.iter_mut() {
        let danger = danger_at(&universe, location);

        pacing.quiet_secs = (pacing.quiet_secs - tick).max(0.0);

        for category in RandomEventCategory::ALL {
            if category_enabled(category, &settings) {
                let rate = storyteller.pacing(category).danger_rates.rate(danger);
                pacing.countdown_mut(category).advance(tick * rate);
            }
        }

        players.push(PlayerInfo {
            entity,
            location: *location,
            danger,
            quiet_secs: pacing.quiet_secs,
            forced: pacing.forced.clone(),
            time_played: *time_played,
            strength: *strength,
            countdowns: RandomEventCategory::ALL.map(|c| pacing.countdown(c).remaining_secs),
        });
    }

    let player_locations = players.iter().map(|p| p.location).collect::<Vec<_>>();

    // Pending events are pushed in category priority order, which `choose_events` relies on.
    for category in RandomEventCategory::ALL {
        if !category_enabled(category, &settings) || !registered.has_category(category) {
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
                group.forced = group.forced.clone().or(player.forced.clone());
                group.total_time_played.time_sec += player.time_played.time_sec;
                group.total_strength.0 += player.strength.0;
                group.players.push(player.entity);
            } else {
                groups.push(PlayerGroup {
                    sector: player.location.sector,
                    danger: player.danger,
                    remaining_secs,
                    quiet_secs: player.quiet_secs,
                    forced: player.forced.clone(),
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

            let budget = event_budget(category, &group.total_time_played, &group.total_strength, &storyteller);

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

        let Some(choice) =
            forced.or_else(|| weighted_choice(&event.candidates, |c| c.weight, storyteller.weight_mode).map(|c| c.id.clone()))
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
            if pacing.forced.as_ref() == Some(&choice) {
                pacing.forced = None;
            }
        }

        chosen.0.push((choice, event.context));
    }
}

fn dispatch_event<E: RandomEvent>(
    mut chosen: ResMut<ChosenRandomEvents>,
    mut mw_triggered: MessageWriter<RandomEventTriggered<E>>,
    mut nmw_started: NettyMessageWriter<RandomEventStartedMessage>,
    q_players: Query<&Player>,
) {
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

        nmw_started.write_to_many(
            RandomEventStartedMessage {
                category: E::CATEGORY,
                title: E::TITLE.into(),
                description: E::DESCRIPTION.into(),
            },
            context.players.iter().filter_map(|&p| q_players.get(p).ok()).map(|p| p.client_id()),
        );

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
    app.init_resource::<RegisteredRandomEvents>();
    app.world_mut()
        .resource_mut::<RegisteredRandomEvents>()
        .0
        .push(RegisteredRandomEvent {
            id: RandomEventId::of::<E>(),
            name: snake_case(E::short_type_path()),
            category: E::CATEGORY,
            title: E::TITLE,
            weight: E::WEIGHT,
            enabled: E::enabled,
        });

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
    .init_resource::<RegisteredRandomEvents>()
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
    .register_type::<RegisteredRandomEvents>();

    make_persistent::<EventPacing>(app);

    storyteller::register(app);
    hostile::register(app);
    positive::register(app);
    neutral::register(app);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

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
        world.resource::<ChosenRandomEvents>().0.iter().map(|(id, _)| id.clone()).collect()
    }

    #[test]
    fn event_names_are_snake_case() {
        assert_eq!(snake_case("PirateAmbush"), "pirate_ambush");
        assert_eq!(snake_case("QuestNpcEncounter"), "quest_npc_encounter");
        assert_eq!(snake_case("Raid"), "raid");
    }

    #[test]
    fn higher_priority_category_wins() {
        let hostile_test: RandomEventId = RandomEventId("hostile_test".into());
        let neutral_test: RandomEventId = RandomEventId("neutral_test".into());

        let chosen = choose(|p| {
            vec![
                pending(RandomEventCategory::Hostile, p, Some(hostile_test.clone())),
                pending(RandomEventCategory::Neutral, p, Some(neutral_test)),
            ]
        });
        assert_eq!(chosen, vec![hostile_test]);
    }

    #[test]
    fn category_with_nothing_to_fire_does_not_block_others() {
        let neutral_test: RandomEventId = RandomEventId("neutral_test".into());

        let chosen = choose(|p| {
            vec![
                pending(RandomEventCategory::Hostile, p, None),
                pending(RandomEventCategory::Neutral, p, Some(neutral_test.clone())),
            ]
        });
        assert_eq!(chosen, vec![neutral_test]);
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
