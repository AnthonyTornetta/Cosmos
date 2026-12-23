//! Pathfinding around a [`Structure`], using its blocks' colliders.

use bevy::math::{I64Vec3, Mat3, Quat, Vec3};

use crate::{
    block::Block,
    physics::block_colliders::{BlockCollider, BlockColliderMode, BlockColliderType, ConnectedCollider, CustomCollider},
    registry::{Registry, identifiable::Identifiable},
    structure::{
        ChunkState, Structure,
        coordinates::{BlockCoordinate, ChunkCoordinate, UnboundBlockCoordinate},
    },
};

use super::{Bounds, PathError, PathNode, PathingAgent, PathingWorld, find_path, reachable_positions};

/// Paths around a [`Structure`], with +Y (relative to the structure) being up.
///
/// - Blocks with sensor colliders (like open doors) can be walked through.
/// - Fluids and chunks that aren't loaded yet are treated as solid, so they're avoided.
/// - Anything outside the structure is treated as empty space, but paths never leave the
///   structure.
pub struct StructurePathingWorld<'a> {
    structure: &'a Structure,
    blocks: &'a Registry<Block>,
    colliders: &'a Registry<BlockCollider>,
}

impl<'a> StructurePathingWorld<'a> {
    /// Paths around this structure
    pub fn new(structure: &'a Structure, blocks: &'a Registry<Block>, colliders: &'a Registry<BlockCollider>) -> Self {
        Self {
            structure,
            blocks,
            colliders,
        }
    }

    fn half_dimensions(&self) -> Vec3 {
        let dims = self.structure.block_dimensions();
        Vec3::new(dims.x as f32, dims.y as f32, dims.z as f32) / 2.0
    }

    /// Converts a position relative to the structure (such as the translation of an entity that's
    /// a child of it) to block space.
    pub fn to_block_space(&self, relative_position: Vec3) -> Vec3 {
        relative_position + self.half_dimensions()
    }

    /// Converts a position in block space to a position relative to the structure (such as the
    /// translation of an entity that's a child of it).
    pub fn to_structure_relative(&self, block_space_position: Vec3) -> Vec3 {
        block_space_position - self.half_dimensions()
    }

    /// Finds a path from `start` (where the agent's feet are) to `goal`. Both are positions relative
    /// to the structure, and the returned path's positions are too.
    ///
    /// See [`find_path`] for more details.
    pub fn find_path(&self, agent: &PathingAgent, start: Vec3, goal: Vec3, max_searched_nodes: usize) -> Result<Vec<PathNode>, PathError> {
        let mut path = find_path(
            self,
            agent,
            self.to_block_space(start),
            self.to_block_space(goal),
            max_searched_nodes,
        )?;

        for node in path.iter_mut() {
            node.position = self.to_structure_relative(node.position);
        }

        Ok(path)
    }

    /// Finds every spot the agent can get to from `start` (where its feet are), within
    /// `max_distance`. Both `start` and the returned positions are relative to the structure.
    ///
    /// See [`reachable_positions`] for more details.
    pub fn reachable_positions(
        &self,
        agent: &PathingAgent,
        start: Vec3,
        max_distance: f32,
        max_searched_nodes: usize,
    ) -> Result<Vec<Vec3>, PathError> {
        let mut positions = reachable_positions(self, agent, self.to_block_space(start), max_distance, max_searched_nodes)?;

        for position in positions.iter_mut() {
            *position = self.to_structure_relative(*position);
        }

        Ok(positions)
    }

    fn block_coordinate(&self, block: I64Vec3) -> Option<BlockCoordinate> {
        BlockCoordinate::try_from(UnboundBlockCoordinate::new(block.x, block.y, block.z))
            .ok()
            .filter(|&coords| self.structure.is_within_blocks(coords))
    }
}

impl PathingWorld for StructurePathingWorld<'_> {
    fn solid_boxes(&self, block: I64Vec3, out: &mut Vec<Bounds>) {
        let Some(coords) = self.block_coordinate(block) else {
            return;
        };

        if self.structure.get_chunk_state(ChunkCoordinate::for_block_coordinate(coords)) != ChunkState::Loaded {
            out.push(Bounds::block(block));
            return;
        }

        let block_type = self.structure.block_at(coords, self.blocks);
        let Some(collider) = self.colliders.from_id(block_type.unlocalized_name()) else {
            out.push(Bounds::block(block));
            return;
        };

        let connects_to = |direction: I64Vec3| {
            self.block_coordinate(block + direction)
                .is_some_and(|other| block_type.should_connect_with(self.structure.block_at(other, self.blocks)))
        };

        add_collider_boxes(
            &collider.collider,
            block,
            self.structure.block_rotation(coords).as_quat(),
            connects_to,
            out,
        );
    }

    fn can_stand_in(&self, block: I64Vec3) -> bool {
        self.block_coordinate(block).is_some()
    }
}

/// Adds the boxes around the solid parts of a block with this collider to `out`.
///
/// This lines up with how blocks' colliders are built in [`crate::physics::structure_physics`].
/// `connects_to` should return if this block connects to the block in a direction (before the
/// block's rotation is applied).
fn add_collider_boxes(
    collider: &BlockColliderType,
    block: I64Vec3,
    rotation: Quat,
    connects_to: impl Fn(I64Vec3) -> bool,
    out: &mut Vec<Bounds>,
) {
    let center = block.as_vec3() + Vec3::splat(0.5);

    match collider {
        BlockColliderType::Full(BlockColliderMode::NormalCollider) => out.push(Bounds::block(block)),
        BlockColliderType::Full(BlockColliderMode::SensorCollider) | BlockColliderType::Empty => {}
        // Nothing can swim yet, so avoid fluids
        BlockColliderType::Fluid => out.push(Bounds::block(block)),
        BlockColliderType::Custom(custom) => add_custom_boxes(custom, block, center, rotation, out),
        BlockColliderType::Connected(connected) => {
            let ConnectedCollider {
                right,
                left,
                top,
                bottom,
                front,
                back,
            } = connected.as_ref();

            for (face, direction) in [
                (right, I64Vec3::X),
                (left, I64Vec3::NEG_X),
                (top, I64Vec3::Y),
                (bottom, I64Vec3::NEG_Y),
                (front, I64Vec3::Z),
                (back, I64Vec3::NEG_Z),
            ] {
                let colliders = if connects_to(direction) {
                    &face.connected
                } else {
                    &face.non_connected
                };
                add_custom_boxes(colliders, block, center, rotation, out);
            }
        }
    }
}

fn add_custom_boxes(colliders: &[CustomCollider], block: I64Vec3, center: Vec3, block_rotation: Quat, out: &mut Vec<Bounds>) {
    for custom in colliders {
        if !matches!(custom.mode, BlockColliderMode::NormalCollider) {
            continue;
        }

        let Some(cuboid) = custom.collider.as_cuboid() else {
            // Not worth handling exactly yet - every custom block collider is currently a cuboid.
            out.push(Bounds::block(block));
            continue;
        };

        let position = center + block_rotation * custom.offset;
        let rotation = Mat3::from_quat(block_rotation * custom.rotation);
        // The size of the box around a rotated box
        let half_extents = Mat3::from_cols(rotation.x_axis.abs(), rotation.y_axis.abs(), rotation.z_axis.abs()) * cuboid.half_extents();

        out.push(Bounds::new(position - half_extents, position + half_extents));
    }
}

#[cfg(test)]
mod tests {
    use bevy_rapier3d::prelude::Collider;

    use super::*;

    fn boxes(collider: &BlockColliderType, rotation: Quat, connects_to: impl Fn(I64Vec3) -> bool) -> Vec<Bounds> {
        let mut out = vec![];
        add_collider_boxes(collider, I64Vec3::new(2, 3, 4), rotation, connects_to, &mut out);
        out
    }

    fn assert_bounds_eq(actual: &Bounds, min: Vec3, max: Vec3) {
        assert!(
            actual.min.abs_diff_eq(min, 1e-5) && actual.max.abs_diff_eq(max, 1e-5),
            "Expected {min} - {max}, got {actual:?}"
        );
    }

    /// Like a ship hull slab
    fn slab() -> BlockColliderType {
        BlockColliderType::Custom(vec![CustomCollider {
            collider: Collider::cuboid(0.5, 0.25, 0.5),
            mode: BlockColliderMode::NormalCollider,
            offset: Vec3::new(0.0, -0.25, 0.0),
            rotation: Quat::IDENTITY,
        }])
    }

    #[test]
    fn full_sensor_and_empty_blocks() {
        let full = boxes(&BlockColliderType::Full(BlockColliderMode::NormalCollider), Quat::IDENTITY, |_| {
            false
        });
        assert_eq!(full, [Bounds::block(I64Vec3::new(2, 3, 4))]);

        assert!(
            boxes(&BlockColliderType::Full(BlockColliderMode::SensorCollider), Quat::IDENTITY, |_| {
                false
            })
            .is_empty()
        );
        assert!(boxes(&BlockColliderType::Empty, Quat::IDENTITY, |_| false).is_empty());
        assert_eq!(boxes(&BlockColliderType::Fluid, Quat::IDENTITY, |_| false).len(), 1);
    }

    #[test]
    fn slabs_follow_their_rotation() {
        let flat = boxes(&slab(), Quat::IDENTITY, |_| false);
        assert_bounds_eq(&flat[0], Vec3::new(2.0, 3.0, 4.0), Vec3::new(3.0, 3.5, 5.0));

        // Upside down, it fills the top half
        let flipped = boxes(&slab(), Quat::from_rotation_x(std::f32::consts::PI), |_| false);
        assert_bounds_eq(&flipped[0], Vec3::new(2.0, 3.5, 4.0), Vec3::new(3.0, 4.0, 5.0));

        // On its side, it's a wall on one half of the block
        let wall = boxes(&slab(), Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), |_| false);
        assert_bounds_eq(&wall[0], Vec3::new(2.5, 3.0, 4.0), Vec3::new(3.0, 4.0, 5.0));
    }

    #[test]
    fn sensor_parts_of_custom_colliders_are_ignored() {
        let collider = BlockColliderType::Custom(vec![CustomCollider {
            collider: Collider::cuboid(0.5, 0.2, 0.5),
            mode: BlockColliderMode::SensorCollider,
            offset: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }]);

        assert!(boxes(&collider, Quat::IDENTITY, |_| false).is_empty());
    }

    #[test]
    fn connected_colliders_depend_on_neighbors() {
        let face = |connected_size: f32| crate::physics::block_colliders::FaceColldier {
            non_connected: vec![],
            connected: vec![CustomCollider {
                collider: Collider::cuboid(connected_size, connected_size, connected_size),
                mode: BlockColliderMode::NormalCollider,
                offset: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            }],
        };
        let collider = BlockColliderType::Connected(Box::new(ConnectedCollider {
            right: face(0.1),
            left: face(0.1),
            top: face(0.1),
            bottom: face(0.1),
            front: face(0.1),
            back: face(0.1),
        }));

        assert!(boxes(&collider, Quat::IDENTITY, |_| false).is_empty());
        assert_eq!(boxes(&collider, Quat::IDENTITY, |dir| dir == I64Vec3::Y).len(), 1);
        assert_eq!(boxes(&collider, Quat::IDENTITY, |_| true).len(), 6);
    }

    #[test]
    fn paths_around_a_real_structure() {
        use crate::{
            block::block_rotation::BlockRotation,
            entities::npc::person::PersonNPC,
            structure::{coordinates::ChunkCoordinate, full_structure::FullStructure},
        };

        let named_block = |name: &str| Block::new(&[], 0, name.to_owned(), 1.0, 1.0, 1.0, vec![], vec![], None, false);

        let mut blocks = Registry::<Block>::new("cosmos:blocks");
        blocks.register(named_block("cosmos:air"));
        blocks.register(named_block("cosmos:floor"));

        let mut colliders = Registry::<BlockCollider>::new("cosmos:block_colliders");
        colliders.register(BlockCollider::new(BlockColliderType::Empty, "cosmos:air"));
        colliders.register(BlockCollider::new(
            BlockColliderType::Full(BlockColliderMode::NormalCollider),
            "cosmos:floor",
        ));

        let mut full = FullStructure::new(ChunkCoordinate::new(1, 1, 1));
        let floor = blocks.from_id("cosmos:floor").unwrap();
        for z in 0..10 {
            for x in 0..10 {
                full.set_block_at(BlockCoordinate::new(x, 5, z), floor, BlockRotation::IDENTITY, &blocks, None);
            }
        }
        full.set_loaded();
        let structure = Structure::Full(full);

        let world = StructurePathingWorld::new(&structure, &blocks, &colliders);
        let agent = PersonNPC::pathing_agent();

        // Where a person standing on (2, 5, 2) would be, the same way the server works it out
        let person_center = structure.block_relative_position(BlockCoordinate::new(2, 6, 2)) + Vec3::Y * (PersonNPC::FEET_OFFSET - 0.5);
        let feet = person_center - Vec3::Y * PersonNPC::FEET_OFFSET;

        let spots = world.reachable_positions(&agent, feet, 3.0, 1000).unwrap();
        assert!(spots.len() > 1, "{spots:?}");
        assert!(spots[0].abs_diff_eq(feet, 1e-4), "{} != {feet}", spots[0]);

        let goal = structure.block_relative_position(BlockCoordinate::new(7, 6, 8)) - Vec3::Y * 0.5;
        let path = world.find_path(&agent, feet, goal, 10_000).unwrap();
        assert!(path.last().unwrap().position.abs_diff_eq(goal, 1e-4));
    }
}
