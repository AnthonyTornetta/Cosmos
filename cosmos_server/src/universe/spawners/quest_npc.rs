//! Spawns merchant ships
//!
//! Random merchant encounters are handled by
//! [`crate::universe::random_events::neutral::quest_npc`].

use bevy::prelude::*;
use cosmos_core::{physics::location::Location, state::GameState, utils::quat_math::QuatMath};

use crate::{
    ai::quest_npc::MerchantFederation,
    entities::player::strength::{PlayerStrength, TotalTimePlayed},
    persistence::{
        loading::{LoadingBlueprintSystemSet, NeedsBlueprintLoaded},
        make_persistent::make_persistent,
    },
};

#[derive(Component)]
/// A merchant needs spawned for this entity, please add the components it needs to function
pub struct MerchantNeedsSpawned {
    pub(crate) location: Location,
    pub(crate) difficulty: u32,
    pub(crate) heading_towards: Location,
}

fn on_needs_merchant_spawned(mut commands: Commands, q_needs_merchant_spawned: Query<(Entity, &MerchantNeedsSpawned)>) {
    for (ent, pns) in q_needs_merchant_spawned.iter() {
        let difficulty = pns.difficulty;

        let rotation = (pns.heading_towards - pns.location).absolute_coords_f32().normalize_or_zero();

        commands.entity(ent).remove::<MerchantNeedsSpawned>().insert((
            MerchantFederation,
            NeedsBlueprintLoaded {
                path: format!("default_blueprints/merchant/default_{difficulty}.bp"),
                rotation: Quat::looking_to(rotation, Vec3::Y),
                spawn_at: pns.location,
            },
        ));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Merchant spawning should be done around this set
pub(crate) enum MerchantSpawningSet {
    /// Entities with the [`MerchantNeedsSpawned`] component will be spawn as a merchant
    MerchantSpawningLogic,
}

pub(super) fn register(app: &mut App) {
    make_persistent::<TotalTimePlayed>(app);
    make_persistent::<PlayerStrength>(app);

    app.configure_sets(
        FixedUpdate,
        MerchantSpawningSet::MerchantSpawningLogic
            .before(LoadingBlueprintSystemSet::BeginLoadingBlueprints)
            .run_if(in_state(GameState::Playing)),
    )
    .add_systems(
        FixedUpdate,
        on_needs_merchant_spawned.in_set(MerchantSpawningSet::MerchantSpawningLogic),
    )
    .register_type::<PlayerStrength>()
    .register_type::<TotalTimePlayed>();
}
