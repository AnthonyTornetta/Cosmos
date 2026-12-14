//! Handles client-related planet things

use bevy::prelude::*;
use bevy_renet::RenetClient;
use cosmos_core::{
    ecs::sets::FixedUpdateSet,
    netty::{
        NettyChannelClient, client::LocalPlayer, client_reliable_messages::ClientReliableMessages, cosmos_encoder,
        sync::mapping::NetworkMapping,
    },
    physics::location::Location,
    state::GameState,
    structure::{
        ChunkState, Structure,
        chunk::ChunkUnloadMessage,
        coordinates::{UnboundChunkCoordinate, UnboundCoordinateType},
        planet::Planet,
        structure_iterator::ChunkIteratorResult,
    },
};

pub mod align_player;
pub mod biosphere;
pub mod generation;
mod lods;
mod planet_skybox;
mod rotate_around_planet;
mod surface;

// #[cfg(debug_assertions)]
const RENDER_DISTANCE: UnboundCoordinateType = 4;
// #[cfg(not(debug_assertions))]
// const RENDER_DISTANCE: UnboundCoordinateType = 4;

fn find_player_planet_location<'a>(
    q_planets: &'a mut Query<(Entity, &Location, &mut Structure, &GlobalTransform), With<Planet>>,
    player_location: &Location,
) -> Option<(UnboundChunkCoordinate, Mut<'a, Structure>, Entity)> {
    let mut best_planet = None;
    let mut best_dist = f32::INFINITY;
    for (entity, location, structure, planet_g_trans) in q_planets.iter_mut() {
        let dist = location.distance_sqrd(player_location);
        if dist < best_dist {
            best_dist = dist;
            best_planet = Some((entity, location, structure, planet_g_trans));
        }
    }

    if let Some((entity, location, best_planet, planet_g_trans)) = best_planet {
        let player_relative_position: Vec3 = (*player_location - *location).into();
        let player_relative_position = Quat::from_affine3a(&planet_g_trans.affine())
            .inverse()
            .mul_vec3(player_relative_position);

        let ub_coords =
            best_planet.relative_coords_to_local_coords(player_relative_position.x, player_relative_position.y, player_relative_position.z);

        let ub_chunk_coords = UnboundChunkCoordinate::for_unbound_block_coordinate(ub_coords);
        Some((ub_chunk_coords, best_planet, entity))
    } else {
        None
    }
}

fn load_planet_chunks(
    q_player_location: Query<&Location, With<LocalPlayer>>,
    mut q_planets: Query<(Entity, &Location, &mut Structure, &GlobalTransform), With<Planet>>,
    mapper: Res<NetworkMapping>,
    mut client: ResMut<RenetClient>,
) {
    let Ok(player_location) = q_player_location.single() else {
        return;
    };

    let Some((ub_chunk_coords, mut best_planet, planet_entity)) = find_player_planet_location(&mut q_planets, player_location) else {
        return;
    };

    let Some(server_entity) = mapper.server_from_client(&planet_entity) else {
        return;
    };

    let mut chunks = vec![];

    for chunk in best_planet.chunk_iter(
        UnboundChunkCoordinate::new(
            ub_chunk_coords.x - RENDER_DISTANCE,
            ub_chunk_coords.y - RENDER_DISTANCE,
            ub_chunk_coords.z - RENDER_DISTANCE,
        ),
        UnboundChunkCoordinate::new(
            ub_chunk_coords.x + RENDER_DISTANCE,
            ub_chunk_coords.y + RENDER_DISTANCE,
            ub_chunk_coords.z + RENDER_DISTANCE,
        ),
        true,
    ) {
        if let ChunkIteratorResult::EmptyChunk { position } = chunk
            && best_planet.get_chunk_state(position) == ChunkState::Unloaded
        {
            chunks.push(position);
        }
    }

    let Structure::Dynamic(best_planet) = best_planet.as_mut() else {
        panic!("Invalid planet structure! It must be dynamic!");
    };

    for coordinate in chunks {
        // Keep requested chunks unavailable to physics until the server replies.
        best_planet.mark_chunk_being_loaded(coordinate);

        client.send_message(
            NettyChannelClient::Reliable,
            cosmos_encoder::serialize(&ClientReliableMessages::SendSingleChunk {
                structure_entity: server_entity,
                chunk: coordinate,
            }),
        );
    }
}

/// This system unloads chunks that are too far for a player to see.
///
/// Put systems that mess with chunks before this.
pub(crate) fn unload_chunks_far_from_players(
    q_player: Query<&Location, With<LocalPlayer>>,
    mut q_planets: Query<(&Location, &mut Structure, &GlobalTransform), With<Planet>>,
    mut event_writer: MessageWriter<ChunkUnloadMessage>,
    mut commands: Commands,
) {
    let Ok(player) = q_player.single() else {
        return;
    };

    for (location, mut planet, planet_g_trans) in q_planets.iter_mut() {
        let player_relative_position: Vec3 = (*player - *location).into();
        let player_relative_position = Quat::from_affine3a(&planet_g_trans.affine())
            .inverse()
            .mul_vec3(player_relative_position);

        let ub_coords =
            planet.relative_coords_to_local_coords(player_relative_position.x, player_relative_position.y, player_relative_position.z);

        let ub_chunk_coords = UnboundChunkCoordinate::for_unbound_block_coordinate(ub_coords);

        let rd = RENDER_DISTANCE + 1;

        let mut chunks = Vec::new();

        for chunk in planet.all_chunks_iter(false) {
            if let ChunkIteratorResult::FilledChunk { position, chunk: _ } = chunk {
                let (cx, cy, cz) = (
                    position.x as UnboundCoordinateType,
                    position.y as UnboundCoordinateType,
                    position.z as UnboundCoordinateType,
                );

                let (px, py, pz) = (ub_chunk_coords.x, ub_chunk_coords.y, ub_chunk_coords.z);

                if !(cx >= px - rd && cx <= px + rd && cy >= py - rd && cy <= py + rd && cz >= pz - rd && cz <= pz + rd) {
                    chunks.push(position);
                }
            }
        }

        let Structure::Dynamic(planet) = planet.as_mut() else {
            panic!("Invalid planet structure! It must be dynamic!");
        };

        for coordinate in chunks {
            planet.unload_chunk_at(coordinate, &mut commands, Some(&mut event_writer));
        }
    }
}

pub(super) fn register(app: &mut App) {
    align_player::register(app);
    biosphere::register(app);
    // lod::register(app);
    rotate_around_planet::register(app);
    lods::register(app);
    generation::register(app);
    planet_skybox::register(app);
    surface::register(app);

    app.add_systems(
        FixedUpdate,
        (load_planet_chunks, unload_chunks_far_from_players)
            .chain()
            .in_set(FixedUpdateSet::LocationSyncingPostPhysics)
            .run_if(in_state(GameState::Playing).or_else(in_state(GameState::LoadingWorld))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmos_core::{
        netty::connection_config,
        structure::{
            block_storage::BlockStorer,
            chunk::Chunk,
            coordinates::{ChunkBlockCoordinate, ChunkCoordinate},
            dynamic_structure::DynamicStructure,
        },
    };

    fn chunk_request_scene() -> (App, Entity) {
        let mut app = App::new();
        app.insert_resource(RenetClient::new(connection_config()))
            .init_resource::<NetworkMapping>()
            .add_systems(Update, load_planet_chunks);
        app.world_mut().spawn((LocalPlayer, Location::ZERO));
        let planet = app
            .world_mut()
            .spawn((
                Planet::new(300.0),
                Structure::Dynamic(DynamicStructure::new(1)),
                Location::ZERO,
                GlobalTransform::IDENTITY,
            ))
            .id();
        app.world_mut().resource_mut::<NetworkMapping>().add_mapping(planet, planet);
        (app, planet)
    }

    #[test]
    fn requested_planet_chunks_stay_loading_until_the_server_replies() {
        let (mut app, planet) = chunk_request_scene();
        let coordinate = ChunkCoordinate::new(0, 0, 0);
        let memory_before_request = app
            .world()
            .resource::<RenetClient>()
            .channel_available_memory(NettyChannelClient::Reliable);
        app.update();
        let structure = app.world().get::<Structure>(planet).unwrap();
        assert_eq!(structure.get_chunk_state(coordinate), ChunkState::Loading);
        assert!(!structure.has_empty_chunk_at(coordinate));
        let memory_after_request = app
            .world()
            .resource::<RenetClient>()
            .channel_available_memory(NettyChannelClient::Reliable);
        assert!(memory_after_request < memory_before_request);
        for _ in 0..120 {
            app.update();
            let structure = app.world().get::<Structure>(planet).unwrap();
            assert_eq!(structure.get_chunk_state(coordinate), ChunkState::Loading);
            assert!(!structure.has_empty_chunk_at(coordinate));
        }
        // Pending requests must not be sent again on every tick.
        assert_eq!(
            app.world()
                .resource::<RenetClient>()
                .channel_available_memory(NettyChannelClient::Reliable),
            memory_after_request
        );
        app.world_mut().get_mut::<Structure>(planet).unwrap().set_to_empty_chunk(coordinate);
        app.update();
        let structure = app.world().get::<Structure>(planet).unwrap();
        assert_eq!(structure.get_chunk_state(coordinate), ChunkState::Loaded);
        assert!(structure.has_empty_chunk_at(coordinate));
    }

    #[test]
    fn received_planet_chunks_wait_for_chunk_initialization() {
        let (mut app, planet) = chunk_request_scene();
        let coordinate = ChunkCoordinate::new(0, 0, 0);
        app.update();
        let mut chunk = Chunk::new(coordinate);
        chunk.set_block_at_from_id(ChunkBlockCoordinate::new(0, 0, 0).unwrap(), 1, Default::default());
        app.world_mut().get_mut::<Structure>(planet).unwrap().set_chunk(chunk);
        app.update();
        let structure = app.world().get::<Structure>(planet).unwrap();
        assert_eq!(structure.get_chunk_state(coordinate), ChunkState::Loading);
        assert!(!structure.has_empty_chunk_at(coordinate));
        let chunk_entity = app.world_mut().spawn_empty().id();
        app.world_mut()
            .get_mut::<Structure>(planet)
            .unwrap()
            .set_chunk_entity(coordinate, chunk_entity);
        assert_eq!(
            app.world().get::<Structure>(planet).unwrap().get_chunk_state(coordinate),
            ChunkState::Loaded
        );
    }
}
