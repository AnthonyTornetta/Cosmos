//! This handles the loading of different things in the world, such as planets & ships
//!
//! To add your own loading event, add a system after `begin_loading` and before `done_loading`.
//!
//! Use the query: `Query<(Entity, &SerializedData), With<NeedsLoaded>>` to get all the data that will need
//! loaded. From there, you can add any components necessary to the entity to fully load it in.
//!
//! See [`default_load`] for an example.

use std::fs;

use bevy::prelude::*;
use bevy_rapier3d::prelude::Velocity;

use cosmos_core::{
    ecs::NeedsDespawned,
    entities::EntityId,
    netty::cosmos_encoder,
    persistence::LoadingDistance,
    physics::location::{Location, LocationPhysicsSet, SetPosition},
    structure::{
        blueprint::{Blueprint, BlueprintOld},
        loading::StructureLoadingSet,
        systems::StructureSystemsSet,
    },
};

use crate::persistence::{WorldRoot, saving::LOCAL_TRANSLATION_KEY};

use super::{PreviousSaveFileIdentifier, SaveFileIdentifier, SaveFileIdentifierType, SerializedData};

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Put anything related to loading entities in from serialized data into this set
pub enum LoadingSystemSet {
    /// Sets up the loading entities
    BeginLoading,
    /// Loads components that were automatically made persistent
    LoadBasicComponents,
    /// Put all your loading logic in here
    DoLoading,
    /// Removes all unneeded components
    DoneLoading,
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
pub(crate) enum PreLoadingStages {
    EnsureCorrectHeirarchies,
    AttachLoadingComponents,
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Put anything related to loading blueprinted entities in from serialized data into this set
pub enum LoadingBlueprintSystemSet {
    /// Sets up the loading entities
    BeginLoadingBlueprints,
    /// Put all your blueprint loading logic in here
    DoLoadingBlueprints,
    /// Removes all unneeded components
    DoneLoadingBlueprints,
}

#[derive(Component, Debug, Reflect)]
/// An entity that currently has this is currently in the process of being loaded
pub struct NeedsLoaded;

#[derive(Component, Debug, Reflect)]
/// An entity that currently has this is currently in the process of being loaded
pub struct NeedsBlueprintLoaded {
    /// The location this blueprint should be spawned at
    pub spawn_at: Location,
    /// The starting rotation of the blueprint
    pub rotation: Quat,
    /// The file path of the blueprint
    pub path: String,
}

fn check_needs_loaded(
    q_entity_ids: Query<(Entity, &EntityId)>,
    q_sfis: Query<(Entity, &SaveFileIdentifier), (Without<SerializedData>, With<NeedsLoaded>)>,
    mut commands: Commands,
    world_root: Res<WorldRoot>,
) {
    for (ent, save_file_identifier) in q_sfis.iter() {
        // TODO: for debug only
        // if q_sfis.iter().take(i).any(|(e, sfi)| *e != ent && *sfi == save_file_identifier) {
        //     error!("Duplicate save file trying to be loaded - {ent:?} - {save_file_identifier:?}. Despawning duplucate.");
        //     commands.entity(ent).despawn();
        // }

        let path = save_file_identifier.get_save_file_path(&world_root);
        let Ok(data) = fs::read(&path) else {
            warn!("Error reading file at '{path}'. Is it there?");
            // If we encounter an error reading a save file, we should at least try to preserve
            // their children instead of despawning them. This is in case one of those children is
            // a player.
            commands.entity(ent).remove::<Children>().insert(NeedsDespawned);
            continue;
        };

        let serialized_data: SerializedData =
            cosmos_encoder::deserialize(&data).unwrap_or_else(|_| panic!("Error deserializing data for {path}"));

        match &save_file_identifier.identifier_type {
            SaveFileIdentifierType::Base(entity_id, _, _) => {
                commands.entity(ent).insert(*entity_id);
            }
            SaveFileIdentifierType::SubEntity(base, entity_id) => {
                if let Some(looking_for_entity) = match &base.identifier_type {
                    SaveFileIdentifierType::Base(entity_id, _, _) => Some(entity_id),
                    SaveFileIdentifierType::SubEntity(_, entity_id) => Some(entity_id),
                    SaveFileIdentifierType::BelongsTo(_, _) => None,
                } {
                    let mut parent = None;
                    // Most often the parent will also be being loaded, so we have to search through the currently being loaded.
                    for (entity, sfi) in q_sfis.iter() {
                        match &sfi.identifier_type {
                            SaveFileIdentifierType::Base(entity_id, _, _) => {
                                if entity_id == looking_for_entity {
                                    parent = Some(entity);
                                    break;
                                }
                            }
                            SaveFileIdentifierType::SubEntity(_, entity_id) => {
                                if entity_id == looking_for_entity {
                                    parent = Some(entity);
                                    break;
                                }
                            }
                            // Not managed by this system, managed by whoever this belongs to
                            SaveFileIdentifierType::BelongsTo(_, _) => {}
                        }
                    }

                    // Correct
                    if parent.is_none()
                        && let Some((ent, _)) = q_entity_ids.iter().find(|(_, eid)| *eid == looking_for_entity)
                    {
                        parent = Some(ent);
                    }

                    if let Some(parent) = parent {
                        info!("Setting parent for {ent:?} to {parent:?} (this is correct)");
                        commands.entity(ent).insert(ChildOf(parent));
                    } else {
                        warn!("Unable to find parent with entity id {looking_for_entity:?} for entity {ent:?}");
                    }
                }

                commands.entity(ent).insert(*entity_id);
            }
            // Not managed by this system, managed by whoever this belongs to
            SaveFileIdentifierType::BelongsTo(_, _) => {}
        }

        commands
            .entity(ent)
            .insert((serialized_data, PreviousSaveFileIdentifier(save_file_identifier.clone())))
            .remove::<SaveFileIdentifier>();
    }
}

fn check_blueprint_needs_loaded(query: Query<(Entity, &NeedsBlueprintLoaded), Without<SerializedData>>, mut commands: Commands) {
    for (ent, blueprint_needs_loaded) in query.iter() {
        let Ok(blueprint) = load_blueprint(&blueprint_needs_loaded.path) else {
            continue;
        };

        let serialized_data = SerializedData {
            save_data: blueprint.serialized_data().clone(),
            ..Default::default()
        };

        commands.entity(ent).insert(serialized_data);
    }
}

/// Loads a blueprint from the given file path
pub fn load_blueprint(path: &str) -> Result<Blueprint, Box<bincode::error::DecodeError>> {
    let Ok(data) = fs::read(path) else {
        error!("Error reading file at '{path}'. Is it there?");
        return Err(Box::new(bincode::error::DecodeError::OtherString(format!(
            "Invalid blueprint load path ({path})"
        ))));
    };

    match cosmos_encoder::deserialize::<Blueprint>(&data) {
        Err(_) => {
            match cosmos_encoder::deserialize::<BlueprintOld>(&data) {
                Err(e) => {
                    error!("Error deserializing data for {path}");
                    Err(e)
                }
                Ok(b) => {
                    let bp = b.try_into().unwrap(); // Ok(blueprint) => Blueprint::new(
                    //     cosmos_encoder::serialize_uncompressed(&blueprint.save_data.0),
                    //     "Blueprint".into(),
                    //     BlueprintType::Ship,
                    // ),
                    info!("Found old blueprint - updating to new format and making backup!");

                    if fs::copy(path, format!("{path}.bak")).is_ok() {
                        if let Err(e) = fs::write(path, cosmos_encoder::serialize(&bp)) {
                            error!("{e:?}");
                        }
                    } else {
                        error!("Error copying {path:?}!");
                    }

                    Ok(bp)
                }
            }
        }
        Ok(b) => Ok(b),
    }
}

/// To add your own loading event, add a system after `begin_loading` and before `done_loading`.
fn done_loading_blueprint(query: Query<Entity, With<NeedsBlueprintLoaded>>, mut commands: Commands) {
    for ent in query.iter() {
        commands.entity(ent).remove::<NeedsBlueprintLoaded>().remove::<SerializedData>();
    }
}

/// To add your own loading event, add a system after `begin_loading` and before `done_loading`.
fn done_loading(query: Query<Entity, With<NeedsLoaded>>, mut commands: Commands) {
    for ent in query.iter() {
        commands.entity(ent).remove::<NeedsLoaded>().remove::<SerializedData>();
    }
}

fn default_load(query: Query<(Entity, &SerializedData, Has<ChildOf>), With<NeedsLoaded>>, mut commands: Commands) {
    for (ent, sd, has_parent) in query.iter() {
        let mut ecmds = commands.entity(ent);

        if let Ok(location) = sd.deserialize_data::<Location>("cosmos:location") {
            if !location.is_finite() {
                error!("Deserialized infinite location for entity {ent:?}. This will probably crash the game");
            }
            ecmds.insert(location);
        }
        if let Ok(velocity) = sd.deserialize_data::<Velocity>("cosmos:velocity") {
            ecmds.insert(velocity);
        }
        if let Ok(loading_distance) = sd.deserialize_data::<LoadingDistance>("cosmos:loading_distance") {
            ecmds.insert(loading_distance);
        }
        if let Ok(rotation) = sd.deserialize_data::<Quat>("cosmos:rotation") {
            let local_translation = has_parent
                .then(|| sd.deserialize_data::<Vec3>(LOCAL_TRANSLATION_KEY).ok())
                .flatten();

            if let Some(translation) = local_translation {
                // Our parent may have been saved at a different time than us, so our saved location
                // may not be where we were relative to it. Instead, position ourselves relative to
                // it the same way we were when we were saved.
                ecmds.insert((
                    Transform {
                        translation,
                        rotation,
                        ..Default::default()
                    },
                    SetPosition::Location,
                ));
            } else {
                ecmds.insert((Transform::from_rotation(rotation), SetPosition::Transform));
            }
        }
    }
}

fn load_blueprint_rotation(mut commands: Commands, mut q_needs_blueprint: Query<(Entity, Option<&mut Transform>, &NeedsBlueprintLoaded)>) {
    for (ent, mut trans, needs_bp) in q_needs_blueprint.iter_mut() {
        if let Some(t) = trans.as_mut() {
            t.rotation = needs_bp.rotation;
        } else {
            commands
                .entity(ent)
                .insert((Transform::from_rotation(needs_bp.rotation), SetPosition::Transform));
        }
    }
}

/// The schedule loading takes place in - this may change in the future
pub const LOADING_SCHEDULE: FixedUpdate = FixedUpdate;

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        LOADING_SCHEDULE,
        (
            LoadingSystemSet::BeginLoading,
            LoadingSystemSet::LoadBasicComponents.before(StructureLoadingSet::LoadStructure),
            LoadingSystemSet::DoLoading,
            LoadingSystemSet::DoneLoading
                .after(StructureLoadingSet::StructureLoaded)
                .before(StructureSystemsSet::InitSystems),
        )
            .before(LocationPhysicsSet::DoPhysics)
            .chain(),
    )
    .configure_sets(
        LOADING_SCHEDULE,
        (
            PreLoadingStages::EnsureCorrectHeirarchies,
            PreLoadingStages::AttachLoadingComponents,
        )
            .chain()
            .in_set(LoadingSystemSet::BeginLoading),
    )
    .add_systems(
        LOADING_SCHEDULE,
        (
            check_needs_loaded.in_set(PreLoadingStages::AttachLoadingComponents),
            default_load.in_set(LoadingSystemSet::DoLoading),
            done_loading.in_set(LoadingSystemSet::DoneLoading),
        ),
    );

    app.configure_sets(
        LOADING_SCHEDULE,
        (
            LoadingBlueprintSystemSet::BeginLoadingBlueprints.in_set(LoadingSystemSet::BeginLoading),
            LoadingBlueprintSystemSet::DoLoadingBlueprints.in_set(LoadingSystemSet::DoLoading),
            LoadingBlueprintSystemSet::DoneLoadingBlueprints.in_set(LoadingSystemSet::DoneLoading),
        )
            .chain(),
    )
    .add_systems(
        LOADING_SCHEDULE,
        (
            // Logic
            (check_blueprint_needs_loaded, load_blueprint_rotation).in_set(LoadingBlueprintSystemSet::BeginLoadingBlueprints),
            done_loading_blueprint
                .chain()
                .in_set(LoadingBlueprintSystemSet::DoneLoadingBlueprints),
        ),
    );
}
