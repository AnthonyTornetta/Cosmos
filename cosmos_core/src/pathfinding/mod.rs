//! Pathfinding for things that walk around under gravity, like NPCs under a gravity well.
//!
//! Everything here works in "block space": the block at `(x, y, z)` fills the space from
//! `(x, y, z)` to `(x + 1, y + 1, z + 1)`, and +Y is up (the opposite direction of gravity). Use
//! [`structure::StructurePathingWorld`] to path around a [`crate::structure::Structure`], which
//! converts to and from positions relative to the structure for you.
//!
//! The agent walking the path is an axis-aligned box ([`PathingAgent`]) that can jump a certain
//! height and is willing to fall a certain height. Paths are made of standing spots, at most one per
//! block (see [`PathNode`]), connected by walks, jumps, and falls.

use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap},
};

use bevy::math::{I64Vec3, Vec3};

pub mod structure;

/// How much two boxes have to overlap (in blocks) before they're considered to be colliding. This
/// stops things like an agent standing on a floor from counting as being inside it.
const EPSILON: f32 = 0.01;

/// The highest bump (in blocks) that can be walked over without jumping.
pub const MAX_STEP_HEIGHT: f32 = 0.1;

/// Extra cost of a jump, so walking around something is preferred to jumping over it when the
/// distances are similar.
const JUMP_COST: f32 = 0.5;

/// The default for the most nodes [`find_path`] will search before giving up.
pub const DEFAULT_MAX_SEARCHED_NODES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq)]
/// An axis-aligned box, in block space
pub struct Bounds {
    /// The corner with the lowest coordinates
    pub min: Vec3,
    /// The corner with the highest coordinates
    pub max: Vec3,
}

impl Bounds {
    /// Creates a box from its lowest and highest corners
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    /// The box that fills the block at these coordinates
    pub fn block(coords: I64Vec3) -> Self {
        let min = coords.as_vec3();
        Self::new(min, min + Vec3::ONE)
    }

    /// If these boxes overlap by more than a tiny amount on every axis
    pub fn overlaps(&self, other: &Bounds) -> bool {
        (self.max - other.min).cmpgt(Vec3::splat(EPSILON)).all() && (other.max - self.min).cmpgt(Vec3::splat(EPSILON)).all()
    }

    /// If this point is within this box when looking straight down (ignoring the y axis)
    fn contains_xz(&self, x: f32, z: f32) -> bool {
        x >= self.min.x - EPSILON && x <= self.max.x + EPSILON && z >= self.min.z - EPSILON && z <= self.max.z + EPSILON
    }

    fn union(&self, other: &Bounds) -> Bounds {
        Bounds::new(self.min.min(other.min), self.max.max(other.max))
    }

    /// The same box, cut off to fit within these bounds
    fn intersection(&self, other: &Bounds) -> Bounds {
        Bounds::new(self.min.max(other.min), self.max.min(other.max))
    }
}

/// The world being pathed through
pub trait PathingWorld {
    /// Adds every box that blocks movement within the block at these coordinates (in block space)
    /// to `out`. These boxes should not go outside that block's space.
    ///
    /// Anything that should be avoided (like fluids or unloaded areas) should be solid.
    fn solid_boxes(&self, block: I64Vec3, out: &mut Vec<Bounds>);

    /// If an agent can stand within the block at these coordinates. Paths will never go through
    /// blocks this returns false for.
    fn can_stand_in(&self, block: I64Vec3) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// The size and movement abilities of whatever is following a path.
///
/// The agent is treated as a box `2 * half_width` wide (on both the x and z axes) and `height` tall,
/// whose bottom is at its feet.
pub struct PathingAgent {
    /// Half of how wide the agent is, along both the x and z axes
    pub half_width: f32,
    /// How tall the agent is
    pub height: f32,
    /// How far up the agent can jump. See [`PathingAgent::jump_height_for`].
    pub jump_height: f32,
    /// The furthest the agent is willing to fall
    pub max_fall_height: f32,
}

impl PathingAgent {
    /// How high something jumping with this upwards speed will go under this gravitational
    /// acceleration (both should be positive).
    pub fn jump_height_for(jump_speed: f32, gravity: f32) -> f32 {
        jump_speed * jump_speed / (2.0 * gravity)
    }

    /// The space this agent takes up while standing at this position
    fn bounds_at(&self, feet: Vec3) -> Bounds {
        Bounds::new(
            Vec3::new(feet.x - self.half_width, feet.y, feet.z - self.half_width),
            Vec3::new(feet.x + self.half_width, feet.y + self.height, feet.z + self.half_width),
        )
    }

    /// The space this agent takes up over these heights
    fn column_bounds(&self, x: f32, z: f32, bottom: f32, top: f32) -> Bounds {
        Bounds::new(
            Vec3::new(x - self.half_width, bottom, z - self.half_width),
            Vec3::new(x + self.half_width, top, z + self.half_width),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// How the agent gets to a [`PathNode`] from the one before it
pub enum Movement {
    /// Walk there. This is also used for the first node of a path.
    Walk,
    /// Jump up to there
    Jump,
    /// Walk off the edge and fall down to there
    Fall,
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// A spot along a path
pub struct PathNode {
    /// Where the agent's feet should be. This is always in the center of a block on the x and z
    /// axes, and on top of whatever the agent is standing on.
    pub position: Vec3,
    /// How the agent gets here from the previous node
    pub movement: Movement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Why a path couldn't be found
pub enum PathError {
    /// There's nowhere to stand near the start position
    InvalidStart,
    /// There's nowhere to stand near the goal position
    InvalidGoal,
    /// There is no way to get from the start to the goal
    NoPath,
    /// The search was given up on before a path was found. The goal may still be reachable.
    SearchLimitReached,
}

/// Finds a path for this agent from its feet's current position to a spot to stand near `goal`.
///
/// - `start` is where the agent's feet are. If the agent is in the air, it's assumed it will land
///   in the block it is above.
/// - `goal` is where the agent should end up. The agent will end up standing in the block it's in,
///   or the standable block closest to it vertically (within 2 blocks).
/// - `max_searched_nodes` limits how much work is done before giving up (see
///   [`DEFAULT_MAX_SEARCHED_NODES`]).
///
/// Returns every node along the path, including the start and goal.
pub fn find_path(
    world: &impl PathingWorld,
    agent: &PathingAgent,
    start: Vec3,
    goal: Vec3,
    max_searched_nodes: usize,
) -> Result<Vec<PathNode>, PathError> {
    let mut search = Search::new(world, agent);

    let start_node = search.find_start(start).ok_or(PathError::InvalidStart)?;
    let (goal_node, goal_floor) = search.find_goal(goal).ok_or(PathError::InvalidGoal)?;

    let heuristic = |node: I64Vec3, floor: f32| {
        let dx = (node.x - goal_node.x).unsigned_abs() as f32;
        let dz = (node.z - goal_node.z).unsigned_abs() as f32;
        // Octile distance, since only straight and diagonal moves are made
        dx.max(dz) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dz) + (goal_floor - floor).abs()
    };

    let mut open = BinaryHeap::new();
    let mut costs = HashMap::<I64Vec3, f32>::new();
    let mut came_from = HashMap::<I64Vec3, (I64Vec3, Movement)>::new();

    let start_floor = search.floor(start_node).expect("Start node must be standable");
    costs.insert(start_node, 0.0);
    open.push(OpenNode {
        estimated_total: heuristic(start_node, start_floor),
        cost: 0.0,
        node: start_node,
    });

    let mut searched = 0;
    let mut neighbors = Vec::new();

    while let Some(OpenNode { cost, node, .. }) = open.pop() {
        if node == goal_node {
            return Ok(search.reconstruct_path(node, &came_from));
        }

        if costs.get(&node).is_some_and(|&best| cost > best) {
            // A cheaper way here was already found
            continue;
        }

        searched += 1;
        if searched > max_searched_nodes {
            return Err(PathError::SearchLimitReached);
        }

        neighbors.clear();
        search.neighbors(node, &mut neighbors);

        for &Neighbor {
            node: next,
            floor,
            movement,
            cost: move_cost,
        } in &neighbors
        {
            let next_cost = cost + move_cost;
            if costs.get(&next).is_some_and(|&best| best <= next_cost) {
                continue;
            }

            costs.insert(next, next_cost);
            came_from.insert(next, (node, movement));
            open.push(OpenNode {
                estimated_total: next_cost + heuristic(next, floor),
                cost: next_cost,
                node: next,
            });
        }
    }

    Err(PathError::NoPath)
}

/// Finds every spot this agent can stand that it can get to from `start` (where its feet are)
/// without travelling further than `max_distance`.
///
/// Distance is measured the same way paths are: mostly by how far is walked, with jumps counting as
/// a bit further. The returned positions are where the agent's feet would be (see
/// [`PathNode::position`]), and include where it starts.
///
/// At most `max_searched_nodes` spots will be returned.
pub fn reachable_positions(
    world: &impl PathingWorld,
    agent: &PathingAgent,
    start: Vec3,
    max_distance: f32,
    max_searched_nodes: usize,
) -> Result<Vec<Vec3>, PathError> {
    let mut search = Search::new(world, agent);

    let start_node = search.find_start(start).ok_or(PathError::InvalidStart)?;

    // Dijkstra's algorithm, stopping at the max distance
    let mut open = BinaryHeap::new();
    let mut costs = HashMap::<I64Vec3, f32>::new();
    let mut reached = vec![];
    let mut neighbors = Vec::new();

    costs.insert(start_node, 0.0);
    open.push(OpenNode {
        estimated_total: 0.0,
        cost: 0.0,
        node: start_node,
    });

    while let Some(OpenNode { cost, node, .. }) = open.pop() {
        if costs.get(&node).is_some_and(|&best| cost > best) {
            continue;
        }

        let (x, z) = center_xz(node);
        let floor = search.floor(node).expect("Searched nodes must be standable");
        reached.push(Vec3::new(x, floor, z));

        if reached.len() >= max_searched_nodes {
            break;
        }

        neighbors.clear();
        search.neighbors(node, &mut neighbors);

        for &Neighbor {
            node: next,
            cost: move_cost,
            ..
        } in &neighbors
        {
            let next_cost = cost + move_cost;
            if next_cost > max_distance || costs.get(&next).is_some_and(|&best| best <= next_cost) {
                continue;
            }

            costs.insert(next, next_cost);
            open.push(OpenNode {
                estimated_total: next_cost,
                cost: next_cost,
                node: next,
            });
        }
    }

    Ok(reached)
}

/// A node waiting to be searched
struct OpenNode {
    estimated_total: f32,
    cost: f32,
    node: I64Vec3,
}

impl PartialEq for OpenNode {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for OpenNode {}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reversed, so the BinaryHeap (a max heap) pops the lowest estimate first. Ties go to the
        // node that's gotten further along.
        other
            .estimated_total
            .total_cmp(&self.estimated_total)
            .then_with(|| self.cost.total_cmp(&other.cost))
    }
}

struct Neighbor {
    node: I64Vec3,
    floor: f32,
    movement: Movement,
    cost: f32,
}

/// The center of this block on the x and z axes
fn center_xz(node: I64Vec3) -> (f32, f32) {
    (node.x as f32 + 0.5, node.z as f32 + 0.5)
}

const STRAIGHT_DIRECTIONS: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const DIAGONAL_DIRECTIONS: [(i64, i64); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// The state of one path search. Caches what it learns about the world, since the same blocks are
/// looked at many times.
struct Search<'a, W: PathingWorld> {
    world: &'a W,
    agent: &'a PathingAgent,
    solid_boxes: HashMap<I64Vec3, Vec<Bounds>>,
    floors: HashMap<I64Vec3, Option<f32>>,
}

impl<'a, W: PathingWorld> Search<'a, W> {
    fn new(world: &'a W, agent: &'a PathingAgent) -> Self {
        Self {
            world,
            agent,
            solid_boxes: Default::default(),
            floors: Default::default(),
        }
    }

    fn solid_boxes(&mut self, block: I64Vec3) -> &[Bounds] {
        let world = self.world;
        self.solid_boxes.entry(block).or_insert_with(|| {
            let mut boxes = vec![];
            world.solid_boxes(block, &mut boxes);
            let block_bounds = Bounds::block(block);
            for b in boxes.iter_mut() {
                *b = b.intersection(&block_bounds);
            }
            boxes
        })
    }

    /// If nothing solid is within this space
    fn is_clear(&mut self, bounds: Bounds) -> bool {
        let min = (bounds.min + EPSILON).floor().as_i64vec3();
        let max = (bounds.max - EPSILON).floor().as_i64vec3();

        for z in min.z..=max.z {
            for y in min.y..=max.y {
                for x in min.x..=max.x {
                    if self.solid_boxes(I64Vec3::new(x, y, z)).iter().any(|b| b.overlaps(&bounds)) {
                        return false;
                    }
                }
            }
        }

        true
    }

    /// If the agent can stand with its feet in this block, this returns the height of the floor
    /// it would be standing on.
    ///
    /// The floor is the top of something solid under the center of the block, that's at least
    /// the bottom of this block and below the top of it.
    fn floor(&mut self, node: I64Vec3) -> Option<f32> {
        if let Some(&floor) = self.floors.get(&node) {
            return floor;
        }

        let floor = self.compute_floor(node);
        self.floors.insert(node, floor);
        floor
    }

    fn compute_floor(&mut self, node: I64Vec3) -> Option<f32> {
        if !self.world.can_stand_in(node) {
            return None;
        }

        let (x, z) = center_xz(node);
        let bottom = node.y as f32 - EPSILON;
        let top = node.y as f32 + 1.0 - EPSILON;

        let floor = [node - I64Vec3::Y, node]
            .into_iter()
            .flat_map(|block| self.solid_boxes(block).to_vec())
            .filter(|b| b.contains_xz(x, z) && b.max.y >= bottom && b.max.y < top)
            .map(|b| b.max.y)
            .reduce(f32::max)?;

        self.is_clear(self.agent.bounds_at(Vec3::new(x, floor, z))).then_some(floor)
    }

    /// If the agent can move from standing at `from` to standing at `to`, assuming it goes straight
    /// up (if needed), then straight across, then straight down (if needed).
    fn can_move_between(&mut self, from: I64Vec3, from_floor: f32, to: I64Vec3, to_floor: f32) -> bool {
        let (fx, fz) = center_xz(from);
        let (tx, tz) = center_xz(to);
        let across = from_floor.max(to_floor);
        let top = across + self.agent.height;

        let rise = self.agent.column_bounds(fx, fz, from_floor, top);
        let fall = self.agent.column_bounds(tx, tz, to_floor, top);
        // This is the box around the agent at the start and end of moving across, so when moving
        // diagonally this also stops it from cutting the corners of walls.
        let move_across = self
            .agent
            .column_bounds(fx, fz, across, top)
            .union(&self.agent.column_bounds(tx, tz, across, top));

        self.is_clear(rise) && self.is_clear(move_across) && self.is_clear(fall)
    }

    /// Finds the standable spot in this block's column within these heights (inclusive), that's
    /// closest to `ideal_floor`.
    fn closest_floor_in_column(&mut self, x: i64, z: i64, lowest: i64, highest: i64, ideal_floor: f32) -> Option<(I64Vec3, f32)> {
        (lowest..=highest)
            .filter_map(|y| {
                let node = I64Vec3::new(x, y, z);
                self.floor(node).map(|floor| (node, floor))
            })
            .min_by(|(_, a), (_, b)| (a - ideal_floor).abs().total_cmp(&(b - ideal_floor).abs()))
    }

    fn find_start(&mut self, feet: Vec3) -> Option<I64Vec3> {
        let block = feet.floor().as_i64vec3();
        // Physics lets things sink slightly into what they're standing on, so the feet can be just
        // below the top of the floor (and so in the floor's block). Start looking slightly above them.
        let highest = (feet.y + MAX_STEP_HEIGHT).floor() as i64;
        let lowest = (feet.y - self.agent.max_fall_height).floor() as i64;
        // The highest standable spot that isn't above the agent's feet is where it'll land
        (lowest..=highest)
            .rev()
            .map(|y| I64Vec3::new(block.x, y, block.z))
            .find(|&node| self.floor(node).is_some_and(|floor| floor <= feet.y + MAX_STEP_HEIGHT))
    }

    fn find_goal(&mut self, goal: Vec3) -> Option<(I64Vec3, f32)> {
        let block = goal.floor().as_i64vec3();
        self.closest_floor_in_column(block.x, block.z, block.y - 2, block.y + 2, goal.y)
    }

    fn neighbors(&mut self, node: I64Vec3, out: &mut Vec<Neighbor>) {
        let floor = self.floor(node).expect("Searched nodes must be standable");
        let agent = *self.agent;

        // Floors can be anywhere within their block, so these are the blocks floors in range of
        // a jump or a fall could be in.
        let highest = (floor + agent.jump_height + EPSILON).floor() as i64;
        let lowest = (floor - agent.max_fall_height - EPSILON).floor() as i64;

        for (dx, dz) in STRAIGHT_DIRECTIONS {
            for y in lowest..=highest {
                let next = I64Vec3::new(node.x + dx, y, node.z + dz);
                let Some(next_floor) = self.floor(next) else {
                    continue;
                };

                let rise = next_floor - floor;
                if rise > agent.jump_height + EPSILON || -rise > agent.max_fall_height + EPSILON {
                    continue;
                }

                if !self.can_move_between(node, floor, next, next_floor) {
                    continue;
                }

                let (movement, cost) = if rise > MAX_STEP_HEIGHT {
                    (Movement::Jump, 1.0 + rise + JUMP_COST)
                } else if rise < -MAX_STEP_HEIGHT {
                    (Movement::Fall, 1.0 - rise)
                } else {
                    (Movement::Walk, 1.0 + rise.abs())
                };

                out.push(Neighbor {
                    node: next,
                    floor: next_floor,
                    movement,
                    cost,
                });
            }
        }

        // Diagonal moves are only made across flat ground. Both blocks beside the move must be
        // standable at the same height, so the agent never walks over a hole or a ledge at a corner.
        let flat_neighbor = |search: &mut Self, dx: i64, dz: i64| {
            search
                .closest_floor_in_column(node.x + dx, node.z + dz, node.y - 1, node.y + 1, floor)
                .filter(|(_, f)| (f - floor).abs() <= MAX_STEP_HEIGHT)
        };

        for (dx, dz) in DIAGONAL_DIRECTIONS {
            if flat_neighbor(self, dx, 0).is_none() || flat_neighbor(self, 0, dz).is_none() {
                continue;
            }

            let Some((next, next_floor)) = flat_neighbor(self, dx, dz) else {
                continue;
            };

            if !self.can_move_between(node, floor, next, next_floor) {
                continue;
            }

            out.push(Neighbor {
                node: next,
                floor: next_floor,
                movement: Movement::Walk,
                cost: std::f32::consts::SQRT_2 + (next_floor - floor).abs(),
            });
        }
    }

    fn reconstruct_path(&mut self, goal: I64Vec3, came_from: &HashMap<I64Vec3, (I64Vec3, Movement)>) -> Vec<PathNode> {
        let mut nodes = vec![];
        let mut current = goal;

        loop {
            let (x, z) = center_xz(current);
            let floor = self.floor(current).expect("Path nodes must be standable");
            let previous = came_from.get(&current);

            nodes.push(PathNode {
                position: Vec3::new(x, floor, z),
                movement: previous.map(|(_, movement)| *movement).unwrap_or(Movement::Walk),
            });

            let Some((previous, _)) = previous else {
                break;
            };
            current = *previous;
        }

        nodes.reverse();
        nodes
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    /// A world made of full blocks and custom boxes, within some bounds
    #[derive(Default)]
    struct TestWorld {
        solid: HashSet<I64Vec3>,
        custom: HashMap<I64Vec3, Vec<Bounds>>,
        min: I64Vec3,
        max: I64Vec3,
    }

    impl TestWorld {
        /// An empty world from (0, 0, 0) to these coordinates (inclusive)
        fn new(max: I64Vec3) -> Self {
            Self { max, ..Default::default() }
        }

        /// A world with a floor at y = 0, so things stand at y = 1
        fn with_floor(width: i64, length: i64) -> Self {
            let mut world = Self::new(I64Vec3::new(width - 1, 10, length - 1));
            world.fill(I64Vec3::ZERO, I64Vec3::new(width - 1, 0, length - 1));
            world
        }

        fn fill(&mut self, from: I64Vec3, to: I64Vec3) {
            for z in from.z..=to.z {
                for y in from.y..=to.y {
                    for x in from.x..=to.x {
                        self.solid.insert(I64Vec3::new(x, y, z));
                    }
                }
            }
        }

        /// Puts a half-height slab on the bottom of this block
        fn slab(&mut self, at: I64Vec3) {
            let min = at.as_vec3();
            self.custom
                .entry(at)
                .or_default()
                .push(Bounds::new(min, min + Vec3::new(1.0, 0.5, 1.0)));
        }
    }

    impl PathingWorld for TestWorld {
        fn solid_boxes(&self, block: I64Vec3, out: &mut Vec<Bounds>) {
            if self.solid.contains(&block) {
                out.push(Bounds::block(block));
            }
            if let Some(custom) = self.custom.get(&block) {
                out.extend(custom.iter().copied());
            }
        }

        fn can_stand_in(&self, block: I64Vec3) -> bool {
            block.cmpge(self.min).all() && block.cmple(self.max).all()
        }
    }

    /// Roughly the size of a person, who can jump just over 1 block
    fn person() -> PathingAgent {
        PathingAgent {
            half_width: 0.25,
            height: 1.8,
            jump_height: PathingAgent::jump_height_for(5.0, 9.8),
            max_fall_height: 3.0,
        }
    }

    /// The feet position for standing on top of the block below this one
    fn feet(x: i64, y: i64, z: i64) -> Vec3 {
        Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5)
    }

    fn path(world: &TestWorld, agent: &PathingAgent, from: Vec3, to: Vec3) -> Result<Vec<PathNode>, PathError> {
        find_path(world, agent, from, to, DEFAULT_MAX_SEARCHED_NODES)
    }

    fn movements(path: &[PathNode]) -> Vec<Movement> {
        path.iter().map(|n| n.movement).collect()
    }

    /// Checks every node in the path is next to the one before it
    fn assert_connected(path: &[PathNode]) {
        for pair in path.windows(2) {
            let d = (pair[1].position - pair[0].position).abs();
            assert!(d.x <= 1.0 && d.z <= 1.0 && (d.x + d.z) > 0.0, "{:?} -> {:?}", pair[0], pair[1]);
        }
    }

    #[test]
    fn walks_straight_across_flat_ground() {
        let world = TestWorld::with_floor(8, 3);
        let path = path(&world, &person(), feet(0, 1, 1), feet(6, 1, 1)).unwrap();

        assert_eq!(path.len(), 7);
        assert_eq!(path.first().unwrap().position, feet(0, 1, 1));
        assert_eq!(path.last().unwrap().position, feet(6, 1, 1));
        assert!(movements(&path).iter().all(|m| *m == Movement::Walk));
        assert_connected(&path);
    }

    #[test]
    fn walks_diagonally_across_open_ground() {
        let world = TestWorld::with_floor(6, 6);
        let path = path(&world, &person(), feet(0, 1, 0), feet(4, 1, 4)).unwrap();

        assert_eq!(path.len(), 5);
        assert_connected(&path);
    }

    #[test]
    fn jumps_up_a_one_block_ledge() {
        let mut world = TestWorld::with_floor(6, 1);
        // The ground is one block higher from x = 3 onwards
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(5, 1, 0));

        let path = path(&world, &person(), feet(0, 1, 0), feet(5, 2, 0)).unwrap();

        assert_eq!(
            movements(&path),
            [
                Movement::Walk,
                Movement::Walk,
                Movement::Walk,
                Movement::Jump,
                Movement::Walk,
                Movement::Walk
            ]
        );
        assert_eq!(path[3].position, feet(3, 2, 0));
    }

    #[test]
    fn cannot_jump_up_two_blocks() {
        let mut world = TestWorld::with_floor(6, 1);
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(5, 2, 0));

        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(5, 3, 0)), Err(PathError::NoPath));
    }

    #[test]
    fn climbs_slabs_that_are_too_high_to_jump_up_in_one_go() {
        let mut world = TestWorld::with_floor(6, 1);
        // A wall 1.5 blocks tall - too tall to jump up
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(5, 1, 0));
        for x in 3..=5 {
            world.slab(I64Vec3::new(x, 2, 0));
        }

        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(5, 2, 0)), Err(PathError::NoPath));

        // With a slab in front of it, it can be climbed in two smaller jumps
        world.slab(I64Vec3::new(2, 1, 0));
        let path = path(&world, &person(), feet(0, 1, 0), feet(5, 2, 0)).unwrap();

        let heights: Vec<f32> = path.iter().map(|n| n.position.y).collect();
        assert_eq!(heights, [1.0, 1.0, 1.5, 2.5, 2.5, 2.5]);
        assert_eq!(path[2].movement, Movement::Jump);
        assert_eq!(path[3].movement, Movement::Jump);
    }

    #[test]
    fn needs_headroom_to_jump() {
        let mut world = TestWorld::with_floor(5, 1);
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(4, 1, 0));
        // A ceiling just above the agent's head where it would jump from. Standing under it is
        // fine, but there's no room to jump up.
        world.fill(I64Vec3::new(2, 3, 0), I64Vec3::new(2, 3, 0));

        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(4, 2, 0)), Err(PathError::NoPath));
    }

    #[test]
    fn falls_down_ledges_but_not_too_far() {
        let mut world = TestWorld::new(I64Vec3::new(5, 10, 0));
        // A high platform, then a drop to the ground
        world.fill(I64Vec3::new(0, 0, 0), I64Vec3::new(2, 3, 0));
        world.fill(I64Vec3::new(3, 0, 0), I64Vec3::new(5, 0, 0));

        let path_down = path(&world, &person(), feet(0, 4, 0), feet(5, 1, 0)).unwrap();
        assert_eq!(path_down[3].movement, Movement::Fall);
        assert_eq!(path_down[3].position, feet(3, 1, 0));

        // But it can't get back up
        assert_eq!(path(&world, &person(), feet(5, 1, 0), feet(0, 4, 0)), Err(PathError::NoPath));

        let cautious = PathingAgent {
            max_fall_height: 2.0,
            ..person()
        };
        assert_eq!(path(&world, &cautious, feet(0, 4, 0), feet(5, 1, 0)), Err(PathError::NoPath));
    }

    #[test]
    fn goes_around_walls_and_through_doorways() {
        let mut world = TestWorld::with_floor(7, 5);
        // A wall across the middle with a gap at z = 4
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(3, 3, 3));

        let path = path(&world, &person(), feet(0, 1, 0), feet(6, 1, 0)).unwrap();
        assert!(path.iter().any(|n| n.position == feet(3, 1, 4)));
        assert_connected(&path);
    }

    #[test]
    fn short_ceilings_only_let_short_agents_through() {
        let mut world = TestWorld::with_floor(7, 1);
        // A tunnel only 1.5 blocks tall (the ceiling is a slab on the top half of a block)
        for x in 2..=4 {
            world.custom.insert(
                I64Vec3::new(x, 2, 0),
                vec![Bounds::new(Vec3::new(x as f32, 2.5, 0.0), Vec3::new(x as f32 + 1.0, 3.0, 1.0))],
            );
        }

        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(6, 1, 0)), Err(PathError::NoPath));

        let short = PathingAgent { height: 1.4, ..person() };
        assert!(path(&world, &short, feet(0, 1, 0), feet(6, 1, 0)).is_ok());
    }

    #[test]
    fn wide_agents_dont_fit_through_narrow_gaps() {
        let mut world = TestWorld::with_floor(7, 5);
        // A wall with a 1 block wide gap at z = 2
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(3, 3, 1));
        world.fill(I64Vec3::new(3, 1, 3), I64Vec3::new(3, 3, 4));

        assert!(path(&world, &person(), feet(0, 1, 2), feet(6, 1, 2)).is_ok());

        let wide = PathingAgent {
            half_width: 0.75,
            ..person()
        };
        assert_eq!(path(&world, &wide, feet(1, 1, 2), feet(5, 1, 2)), Err(PathError::NoPath));
    }

    #[test]
    fn does_not_cut_corners() {
        let mut world = TestWorld::with_floor(3, 3);
        // A pillar in the corner between (0, 0) and (1, 1)
        world.fill(I64Vec3::new(1, 1, 0), I64Vec3::new(1, 3, 0));

        let path = path(&world, &person(), feet(0, 1, 0), feet(2, 1, 1)).unwrap();
        assert_eq!(path[1].position, feet(0, 1, 1), "Should step around the pillar first");
        assert_connected(&path);
    }

    #[test]
    fn does_not_walk_diagonally_over_holes() {
        let mut world = TestWorld::with_floor(2, 2);
        world.solid.remove(&I64Vec3::new(1, 0, 0));
        world.solid.remove(&I64Vec3::new(0, 0, 1));

        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(1, 1, 1)), Err(PathError::NoPath));
    }

    #[test]
    fn stands_on_partial_blocks() {
        let mut world = TestWorld::with_floor(5, 1);
        world.slab(I64Vec3::new(4, 1, 0));

        let path = path(&world, &person(), feet(0, 1, 0), Vec3::new(4.5, 1.5, 0.5)).unwrap();
        assert_eq!(path.last().unwrap().position, Vec3::new(4.5, 1.5, 0.5));
    }

    #[test]
    fn start_slightly_sunk_into_the_floor() {
        let world = TestWorld::with_floor(4, 1);
        // Physics engines let things sink a tiny bit into the ground
        let sunk = path(&world, &person(), Vec3::new(0.5, 0.99998, 0.5), feet(3, 1, 0)).unwrap();
        assert_eq!(sunk[0].position, feet(0, 1, 0));

        // Exactly on the ground works too
        assert!(path(&world, &person(), feet(0, 1, 0), feet(3, 1, 0)).is_ok());
    }

    #[test]
    fn start_in_the_air_lands_first() {
        let world = TestWorld::with_floor(4, 1);
        let path = path(&world, &person(), Vec3::new(0.5, 2.3, 0.5), feet(3, 1, 0)).unwrap();
        assert_eq!(path[0].position, feet(0, 1, 0));
    }

    #[test]
    fn invalid_start_and_goal() {
        let mut world = TestWorld::with_floor(4, 1);
        world.fill(I64Vec3::new(3, 1, 0), I64Vec3::new(3, 10, 0));

        // Nothing to stand on below the start
        assert_eq!(
            path(&world, &person(), Vec3::new(0.5, 8.0, 0.5), feet(1, 1, 0)),
            Err(PathError::InvalidStart)
        );
        // Inside of a wall
        assert_eq!(path(&world, &person(), feet(0, 1, 0), feet(3, 5, 0)), Err(PathError::InvalidGoal));
    }

    #[test]
    fn gives_up_after_searching_too_much() {
        let world = TestWorld::with_floor(40, 40);
        assert_eq!(
            find_path(&world, &person(), feet(0, 1, 0), feet(39, 1, 39), 10),
            Err(PathError::SearchLimitReached)
        );
    }

    #[test]
    fn reachable_positions_stay_within_distance_and_walls() {
        let mut world = TestWorld::with_floor(9, 9);
        // A room from (0, 0) to (4, 4), with no way out
        world.fill(I64Vec3::new(5, 1, 0), I64Vec3::new(5, 3, 8));
        world.fill(I64Vec3::new(0, 1, 5), I64Vec3::new(4, 3, 5));

        let nearby = reachable_positions(&world, &person(), feet(2, 1, 2), 1.0, DEFAULT_MAX_SEARCHED_NODES).unwrap();
        // The start, and one step in each straight direction (diagonal steps are further than 1)
        assert_eq!(nearby.len(), 5);
        assert!(nearby.contains(&feet(2, 1, 2)));

        let room = reachable_positions(&world, &person(), feet(2, 1, 2), 100.0, DEFAULT_MAX_SEARCHED_NODES).unwrap();
        assert_eq!(room.len(), 25);
        assert!(room.iter().all(|p| p.x < 5.0 && p.z < 5.0));

        let limited = reachable_positions(&world, &person(), feet(2, 1, 2), 100.0, 7).unwrap();
        assert_eq!(limited.len(), 7);
    }
}
