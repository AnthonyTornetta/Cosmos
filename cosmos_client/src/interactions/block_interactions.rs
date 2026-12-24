//! Used to handle client interactions with various blocks

use bevy::{platform::collections::HashSet, prelude::*};
use bevy_rapier3d::{
    geometry::{CollisionGroups, Group, RayIntersection},
    plugin::ReadRapierContext,
    prelude::{QueryFilter, RapierContext},
};
use bevy_renet::RenetClient;
use cosmos_core::{
    block::{
        Block,
        block_direction::BlockDirection,
        block_events::BlockInteractMessage,
        block_face::BlockFace,
        block_rotation::{BlockRotation, BlockSubRotation},
        blocks::fluid::FLUID_COLLISION_GROUP,
    },
    blockitems::BlockItems,
    creative::{CreativeItemDestination, GrabCreativeItemMessage},
    ecs::{compute_totally_accurate_global_transform, sets::FixedUpdateSet},
    entities::player::creative::Creative,
    events::cancellable::Cancellable,
    inventory::{
        Inventory,
        netty::{ClientInventoryMessages, InventoryIdentifier},
    },
    item::Item,
    netty::{
        NettyChannelClient, client::LocalPlayer, cosmos_encoder, sync::events::client_event::NettyMessageWriter,
        sync::mapping::NetworkMapping,
    },
    physics::structure_physics::ChunkPhysicsPart,
    prelude::BlockCoordinate,
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
    structure::{
        Structure,
        coordinates::{BoundsError, UnboundBlockCoordinate},
        planet::Planet,
        shared::build_mode::BuildMode,
        shields::SHIELD_COLLISION_GROUP,
        ship::pilot::Pilot,
        structure_block::StructureBlock,
    },
};

use crate::{
    events::block::block_events::*,
    input::inputs::{CosmosInputs, InputChecker, InputHandler},
    rendering::MainCamera,
    ui::{components::show_cursor::no_open_menus, hotbar::Hotbar},
};

#[derive(Debug, Clone, Copy)]
/// Represents a block that is being looked at by the player.
///
/// This could be a solid or a non-solid (fluid) block.
pub struct LookedAtBlock {
    /// The block on the structure
    pub block: StructureBlock,
    /// The normal of the looked at intersection relative to the structure
    pub normal: Vec3,
    /// The block direction the player is looking at
    pub block_dir: BlockDirection,
    /// The information about the ray that intersected this block
    pub intersection: RayIntersection,
    /// The structure's global transform at the time of this calculation
    structure_g_trans: GlobalTransform,
}

impl LookedAtBlock {
    /// Computes the relative location of this block that is being looked at, where `0,0,0` is the
    /// center of the block. (Each coordinate is [-0.5, 0.5])
    pub fn relative_point_on_block(&self) -> Vec3 {
        let point = self.moved_relative_point();

        (point - point.floor()) - Vec3::new(0.5, 0.5, 0.5).min(Vec3::splat(-0.5)).max(Vec3::splat(0.5))
    }

    /// Computes the block adjacent to this looked at block, based on how the player was looking at
    /// this block. Ie, if they were looking at the top direction of this block, this would be
    /// `self.block.coords() + BlockCoordinate::POS_Y`
    pub fn block_adjacent(&self) -> Result<BlockCoordinate, BoundsError> {
        BlockCoordinate::try_from(self.block_dir.to_coordinates() + self.block.coords())
    }

    /// Computes the point hit relative to the structure's transform at time of hit - use this
    /// instead of calculating it yourself to avoid any inaccuracies caused by the structure moving
    /// since this was calculated
    pub fn relative_point(&self) -> Vec3 {
        self.structure_g_trans.to_matrix().transform_point3(self.intersection.point)
    }

    fn moved_point(&self) -> Vec3 {
        self.intersection.point + self.intersection.normal * 0.75
    }

    fn moved_relative_point(&self) -> Vec3 {
        self.structure_g_trans.to_matrix().inverse().transform_point3(self.moved_point())
    }

    /// Computes the normal direction of the intersection relative to the structure's global
    /// transform at time of hit.
    pub fn relative_normal(&self) -> Vec3 {
        self.structure_g_trans.rotation().inverse() * self.intersection.normal
    }
}

#[derive(Component, Debug, Default, Clone)]
/// Stores the block the player is last noted as looked at
pub struct LookingAt {
    /// The block the player is looking at, including any fluid blocks
    pub looking_at_any: Option<LookedAtBlock>,

    /// The block the player is looking at, including any fluid blocks
    pub looking_at_block: Option<LookedAtBlock>,
}

fn add_looking_at_component(q_added_player: Query<Entity, Added<LocalPlayer>>, mut commands: Commands) {
    for e in q_added_player.iter() {
        commands.entity(e).insert(LookingAt::default());
    }
}

#[derive(Message, Debug, Hash, PartialEq, Eq)]
enum BlockMessage {
    Break,
    Interact { alternate: bool },
    Place,
    Pick,
}

fn generate_input_events(
    mut evr_block_ev: MessageWriter<BlockMessage>,
    input_handler: InputChecker,
    q_piloting: Query<(), (With<LocalPlayer>, With<Pilot>)>,
) {
    if !q_piloting.is_empty() {
        // Can't do any of these things while piloting a ship
        return;
    }

    if input_handler.check_just_pressed(CosmosInputs::BreakBlock) {
        evr_block_ev.write(BlockMessage::Break);
    }
    if input_handler.check_just_pressed(CosmosInputs::PickBlock) {
        evr_block_ev.write(BlockMessage::Pick);
    }
    if input_handler.check_just_pressed(CosmosInputs::PlaceBlock) {
        evr_block_ev.write(BlockMessage::Place);
    }
    if input_handler.check_just_pressed(CosmosInputs::Interact) {
        evr_block_ev.write(BlockMessage::Interact {
            alternate: input_handler.check_pressed(CosmosInputs::AlternateInteraction),
        });
    }
}

fn compute_looking_at(
    camera: Query<Entity, With<MainCamera>>,
    mut q_player: Query<(Entity, &mut LookingAt, Option<&BuildMode>), (With<LocalPlayer>, Without<Pilot>)>,
    rapier_context_access: ReadRapierContext,
    q_chunk_physics_part: Query<&ChunkPhysicsPart>,
    q_structure: Query<(&Structure, &GlobalTransform)>,
    blocks: Res<Registry<Block>>,
    q_trans: Query<(&Transform, Option<&ChildOf>)>,
) {
    let rapier_context = rapier_context_access.single().expect("No single rapier context");

    // this fails if the player is a pilot
    let Ok((player_entity, mut looking_at, build_mode)) = q_player.single_mut() else {
        return;
    };

    looking_at.looking_at_any = None;
    looking_at.looking_at_block = None;

    let Some(cam_trans) = compute_totally_accurate_global_transform(camera.single().unwrap(), &q_trans) else {
        return;
    };

    let Some((hit_block, structure)) = send_ray(
        &rapier_context,
        &cam_trans,
        player_entity,
        &q_chunk_physics_part,
        &q_structure,
        Group::ALL & !SHIELD_COLLISION_GROUP,
        &q_trans,
    ) else {
        return;
    };

    if let Some(build_mode) = build_mode
        && hit_block.block.structure() != build_mode.structure_entity
    {
        return;
    }

    if !structure.has_block_at(hit_block.block.coords()) {
        return;
    }

    looking_at.looking_at_any = Some(hit_block);

    if structure.block_at(hit_block.block.coords(), &blocks).is_fluid() {
        if let Some((hit_block, structure)) = send_ray(
            &rapier_context,
            &cam_trans,
            player_entity,
            &q_chunk_physics_part,
            &q_structure,
            Group::ALL & !(SHIELD_COLLISION_GROUP | FLUID_COLLISION_GROUP),
            &q_trans,
        ) && structure.has_block_at(hit_block.block.coords())
            && build_mode.is_none_or(|bm| hit_block.block.structure() == bm.structure_entity)
        {
            looking_at.looking_at_block = Some(hit_block);
        }
    } else {
        looking_at.looking_at_block = Some(hit_block);
    }
}

fn process_player_interaction(
    mut q_player: Query<(Entity, &mut Inventory, &LookingAt, Option<&Creative>, Option<&BuildMode>), (With<LocalPlayer>, Without<Pilot>)>,
    q_structure: Query<(&Structure, Has<Planet>)>,
    mut break_writer: MessageWriter<RequestBlockBreakMessage>,
    mut place_writer: MessageWriter<RequestBlockPlaceMessage>,
    mut interact_writer: MessageWriter<Cancellable<BlockInteractMessage>>,
    mut hotbar: Query<&mut Hotbar>,
    (items, blocks, block_items): (Res<Registry<Item>>, Res<Registry<Block>>, Res<BlockItems>),
    mut commands: Commands,
    mut client: ResMut<RenetClient>,
    mapping: Res<NetworkMapping>,
    mut block_evs: MessageReader<BlockMessage>,
    mut nevw_grab_creative: NettyMessageWriter<GrabCreativeItemMessage>,
) {
    let Ok((player_entity, mut inventory, looking_at, creative, build_mode)) = q_player.single_mut() else {
        return;
    };

    for ev in block_evs.read().collect::<HashSet<_>>() {
        let Some(looking_at_block) = looking_at.looking_at_block else {
            continue;
        };

        if let Some(build_mode) = build_mode
            && looking_at_block.block.structure() != build_mode.structure_entity
        {
            continue;
        }

        let Ok((structure, is_planet)) = q_structure.get(looking_at_block.block.structure()) else {
            continue;
        };

        match ev {
            BlockMessage::Break => {
                break_writer.write(RequestBlockBreakMessage {
                    block: looking_at_block.block,
                });
            }
            BlockMessage::Pick => {
                let block = structure.block_at(looking_at_block.block.coords(), &blocks);

                let Some(block_item_id) = block_items.item_from_block(block) else {
                    continue;
                };

                let block_item = items.from_numeric_id(block_item_id);

                let found_slot = inventory
                    .iter()
                    .enumerate()
                    .flat_map(|(idx, item)| item.as_ref().map(|i| (idx, i)))
                    .find(|(_, is)| is.item_id() == block_item.id())
                    .map(|(slot, _)| slot);

                if let Some(slot) = found_slot
                    && let Ok(mut hotbar) = hotbar.single_mut()
                {
                    if slot < hotbar.n_slots() {
                        hotbar.set_selected_slot(slot);
                    } else {
                        let held_slot = hotbar.selected_slot();

                        if let Some(server_player_entity) = mapping.server_from_client(&player_entity) {
                            client.send_message(
                                NettyChannelClient::Inventory,
                                cosmos_encoder::serialize(&ClientInventoryMessages::SwapSlots {
                                    slot_a: slot as u32,
                                    inventory_a: InventoryIdentifier::Entity(server_player_entity),
                                    slot_b: held_slot as u32,
                                    inventory_b: InventoryIdentifier::Entity(server_player_entity),
                                }),
                            );
                        }
                    }
                } else if creative.is_some()
                    && let Ok(hotbar) = hotbar.single()
                {
                    nevw_grab_creative.write(GrabCreativeItemMessage {
                        quantity: 1,
                        item_id: block_item_id,
                        destination: CreativeItemDestination::InventorySlot(hotbar.selected_slot() as u32),
                    });
                }
            }
            BlockMessage::Place => {
                (|| {
                    let hotbar = hotbar.single().ok()?;

                    let inventory_slot = hotbar.selected_slot();

                    let is = inventory.itemstack_at(inventory_slot)?;

                    let item = items.from_numeric_id(is.item_id());

                    let block_id = block_items.block_from_item(item)?;

                    let block = blocks.from_numeric_id(block_id);

                    let place_at_coords = looking_at_block.block_adjacent().ok()?;

                    if !structure.is_within_blocks(place_at_coords) {
                        return Some(0); // the return doesn't matter, it's just used for early returns
                    }

                    if creative.is_none() {
                        inventory.decrease_quantity_at(inventory_slot, 1, &mut commands);
                    }

                    let block_rotation = if block.is_fully_rotatable() || block.should_face_front() {
                        let delta =
                            UnboundBlockCoordinate::from(place_at_coords) - UnboundBlockCoordinate::from(looking_at_block.block.coords());

                        // Which way the placed block extends out from the block it's placed on.
                        let perpendicular_direction = BlockDirection::from_coordinates(delta);

                        if block.should_face_front() {
                            // Front face always points perpendicular out from the block being placed on.
                            BlockRotation::face_front(perpendicular_direction)
                        } else {
                            // Fully rotatable - the top texture of the block should always face the player.
                            let point = looking_at_block.relative_point_on_block();

                            // Unused coordinate is always within tolerance of +-0.25 (+ side on top/right/front).

                            // The front texture always points in the direction decided by where on the anchor block the player clicked.
                            let front_facing = match perpendicular_direction {
                                BlockDirection::PosX | BlockDirection::NegX => {
                                    let (y, z) = if point.y.abs() > point.z.abs() {
                                        (point.y, 0.0)
                                    } else {
                                        (0.0, point.z)
                                    };
                                    BlockDirection::from_vec3(Vec3::new(0.0, y, z))
                                }
                                BlockDirection::PosY | BlockDirection::NegY => {
                                    // Only the largest coordinate is kept, but it's sign must be retained.
                                    let (x, z) = if point.x.abs() > point.z.abs() {
                                        (point.x, 0.0)
                                    } else {
                                        (0.0, point.z)
                                    };
                                    BlockDirection::from_vec3(Vec3::new(x, 0.0, z))
                                }
                                BlockDirection::PosZ | BlockDirection::NegZ => {
                                    let (x, y) = if point.x.abs() > point.y.abs() {
                                        (point.x, 0.0)
                                    } else {
                                        (0.0, point.y)
                                    };
                                    BlockDirection::from_vec3(Vec3::new(x, y, 0.0))
                                }
                            };

                            BlockRotation::from_face_directions(perpendicular_direction, front_facing)
                        }
                    } else {
                        let block_up = if is_planet {
                            Planet::planet_face(structure, place_at_coords)
                        } else {
                            BlockFace::Top
                        };

                        BlockRotation::new(block_up, BlockSubRotation::None)
                    };

                    place_writer.write(RequestBlockPlaceMessage {
                        block: StructureBlock::new(place_at_coords, structure.get_entity().unwrap()),
                        inventory_slot,
                        block_id,
                        block_rotation,
                    });

                    None
                })();
            }
            BlockMessage::Interact { alternate } => {
                if let Some(looking_at_any) = &looking_at.looking_at_any {
                    interact_writer.write(
                        BlockInteractMessage {
                            block_including_fluids: looking_at_any.block,
                            interactor: player_entity,
                            block: looking_at.looking_at_block.map(|looked_at| looked_at.block),
                            alternate: *alternate,
                        }
                        .into(),
                    );
                }
            }
        }
    }
}

fn send_ray<'a>(
    rapier_context: &RapierContext,
    cam_trans: &GlobalTransform,
    player_entity: Entity,
    q_chunk_physics_part: &Query<&ChunkPhysicsPart>,
    q_structure: &'a Query<(&Structure, &GlobalTransform)>,
    collision_group: Group,
    q_trans: &Query<(&Transform, Option<&ChildOf>)>,
) -> Option<(LookedAtBlock, &'a Structure)> {
    let (entity, intersection) = rapier_context.cast_ray_and_get_normal(
        cam_trans.translation(),
        cam_trans.forward().into(),
        10.0,
        true,
        QueryFilter::new()
            .exclude_rigid_body(player_entity)
            .groups(CollisionGroups::new(collision_group, collision_group)), // don't want to hit yourself
    )?;

    let structure_entity = q_chunk_physics_part.get(entity).map(|x| x.structure_entity).ok()?;

    let g_trans = compute_totally_accurate_global_transform(structure_entity, q_trans)?;

    let (structure, _) = q_structure.get(structure_entity).ok()?;

    let moved_point = intersection.point - intersection.normal * 0.01;

    let point = g_trans.to_matrix().inverse().transform_point3(moved_point);

    let normal = g_trans.rotation().inverse() * intersection.normal;

    let coords = structure.relative_coords_to_local_coords_checked(point.x, point.y, point.z).ok()?;

    Some((
        LookedAtBlock {
            block: StructureBlock::new(coords, structure_entity),
            intersection,
            normal,
            block_dir: if normal != Vec3::ZERO {
                BlockDirection::try_from_vec3(normal).unwrap_or_else(|| {
                    let moved_point = point + normal * 0.75;
                    let diff = structure.relative_coords_to_local_coords(moved_point.x, moved_point.y, moved_point.z) - coords.into();
                    let mut new_norm = Vec3::new(diff.x as f32, diff.y as f32, diff.z as f32);
                    new_norm = new_norm.normalize_or_zero();

                    // let mut normal_max = normal;
                    // let max = normal.abs().max_element();
                    // if normal.abs().x == max {
                    //     normal_max.y = 0.0;
                    //     normal_max.z = 0.0;
                    // }
                    // if normal.abs().y == max {
                    //     normal_max.x = 0.0;
                    //     normal_max.z = 0.0;
                    // }
                    // if normal.abs().z == max {
                    //     normal_max.x = 0.0;
                    //     normal_max.y = 0.0;
                    // }

                    BlockDirection::from_vec3(new_norm)
                })
            } else {
                // You get 0 if the ray starts inside the block, so this is meaningless
                Default::default()
            },
            structure_g_trans: g_trans,
        },
        structure,
    ))
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        generate_input_events.run_if(no_open_menus).run_if(in_state(GameState::Playing)),
    )
    .add_systems(
        FixedUpdate,
        (add_looking_at_component, compute_looking_at, process_player_interaction)
            .chain()
            .in_set(FixedUpdateSet::PostPhysics)
            // .in_set(BlockMessagesSet::SendMessagesForThisFrame)
            .run_if(no_open_menus)
            .run_if(in_state(GameState::Playing)),
    )
    .add_message::<BlockMessage>();
}
