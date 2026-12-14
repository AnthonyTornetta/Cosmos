// Trees: where they grow and what shape they are.
//
// Each cube face is divided into square cells of `TREE_CELL` x `TREE_CELL` block columns, and each
// cell holds at most one tree. Whether a cell has a tree, where in the cell, and its species and
// size only depend on the planet's seed, the cell, and the terrain there, so every chunk (and every
// LOD) works out the same trees without knowing about any other chunk.
//
// Trees grow along the face's axis, like gravity and blocks there. A tree is a shape: for any
// point, `tree_part_at` says whether it's trunk, leaves or neither.

import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
    hash_seed,
    noise,
    terrain_seed_offset,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SURFACE_LATTICE_NODES,
    face_axis,
    to_face_space,
};

/// Width of a tree cell, in blocks.
const TREE_CELL: f32 = 7.0;
/// How far from its column a tree can reach sideways, in blocks (at the largest LOD scale).
const TREE_REACH: f32 = 10.0;
/// How far above the ground a tree can reach, in blocks (at the largest LOD scale).
const TREE_HEIGHT: f32 = 20.0;
/// Trees per chunk face are stored in a `TREE_GRID` x `TREE_GRID` grid of cells: enough for a
/// chunk at LOD scale 8 plus `TREE_REACH` on each side.
///
/// Must match `TREE_GRID` in `terrain_generation.rs`.
const TREE_GRID: u32 = 42u;

/// The first tree anchor in `columns`: anchors are stored after every chunk's surface lattice.
const TREE_ANCHOR_START: u32 = SURFACE_LATTICE_NODES;

/// The cell at grid position (0, 0) of a chunk's anchors on `face`.
fn tree_cell_origin(param: GenerationParams, face: u32) -> vec2<i32> {
    let q = to_face_space(param.chunk_coords.xyz, face_axis(face));
    return vec2<i32>(floor((q.xy - TREE_REACH) / TREE_CELL));
}

/// Where in `columns` the anchor at grid position `local` of `chunk`'s anchors on `face` is.
fn tree_anchor_index(chunk: u32, face: u32, local: vec2<u32>) -> u32 {
    return TREE_ANCHOR_START + ((chunk * 6u + face) * TREE_GRID + local.y) * TREE_GRID + local.x;
}

/// Must match `TreeSpecies` in `cosmos_core/src/structure/planet/generation/biome.rs`.
const SPECIES_NONE: u32 = 0u;
const SPECIES_BROADLEAF: u32 = 1u;
const SPECIES_CONIFER: u32 = 2u;
const SPECIES_CACTUS: u32 = 3u;
const SPECIES_ACACIA: u32 = 4u;
const SPECIES_JUNGLE: u32 = 5u;
const SPECIES_MANGROVE: u32 = 6u;
const SPECIES_PALM: u32 = 7u;
const SPECIES_DEAD: u32 = 8u;
const SPECIES_GIANT_MUSHROOM: u32 = 9u;
const SPECIES_CRYSTAL: u32 = 10u;

const PART_NONE: u32 = 0u;
const PART_TRUNK: u32 = 1u;
const PART_LEAVES: u32 = 2u;

/// Steepest ground (blocks of height per block across) trees grow on. Gentler than where
/// overhangs start, so the ground under a tree is always where the heightfield says.
const TREE_MAX_SLOPE: f32 = 0.4;

/// How much of the ground trees of `species` cover where a cell's chance of a tree is `density`,
/// 0 to 1. Distant terrain shows this much of it as canopy.
fn canopy_cover(species: u32, density: f32) -> f32 {
    // How much of its cell a tree's crown covers.
    var crown = 0.6;
    switch species {
        case SPECIES_NONE, SPECIES_CACTUS, SPECIES_DEAD: {
            crown = 0.0;
        }
        case SPECIES_JUNGLE: {
            crown = 0.8;
        }
        case SPECIES_ACACIA: {
            crown = 0.5;
        }
        case SPECIES_PALM, SPECIES_CRYSTAL: {
            crown = 0.25;
        }
        default: {}
    }
    return crown * density;
}

/// Distance from `p` to the segment from `a` to `b`, and how far along it the closest point is (0 to 1).
fn segment_distance(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> vec2<f32> {
    let ab = b - a;
    let t = clamp(dot(p - a, ab) / dot(ab, ab), 0.0, 1.0);
    return vec2(length(p - (a + ab * t)), t);
}

/// Whether `p` is within `radius` of the segment from `a` to `b`.
fn near_segment(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, radius: f32) -> bool {
    return segment_distance(p, a, b).x < radius;
}

/// A sideways unit direction, picked by random number `k` of a tree.
fn tree_direction(hash: u32, k: u32) -> vec2<f32> {
    let angle = tree_random(hash, k) * 6.2831853;
    return vec2(cos(angle), sin(angle));
}

/// A random number in [0, 1) for a tree, one per `k`.
fn tree_random(hash: u32, k: u32) -> f32 {
    return f32(hash_seed(hash + k * 0x9e3779b9u) & 0xffffffu) / 16777216.0;
}

/// The hash every random choice about a cell's tree comes from.
fn tree_hash(seed: vec4<u32>, face: u32, cell: vec2<i32>) -> u32 {
    var h = hash_seed(seed.x ^ 0x5bd1e995u);
    h = hash_seed(h ^ seed.y);
    h = hash_seed(h ^ (face * 0x27d4eb2du));
    h = hash_seed(h ^ bitcast<u32>(cell.x));
    return hash_seed(h ^ (bitcast<u32>(cell.y) * 0x85ebca6bu));
}

/// The block column a cell's tree would grow from (its center, in face coordinates).
fn tree_column(hash: u32, cell: vec2<i32>) -> vec2<f32> {
    let offset = floor(vec2(tree_random(hash, 1u), tree_random(hash, 2u)) * TREE_CELL);
    return vec2<f32>(cell) * TREE_CELL + offset + 0.5;
}

/// How wooded `position` is, 0.15 to 1: noise that gathers trees into woods with clearings
/// between them. A cell's chance of a tree is this times its biome's tree density.
fn woods(position: vec3<f32>, seed: vec4<u32>) -> f32 {
    let p = (terrain_seed_offset(seed) + position) * (1.0 / 260.0);
    return 0.15 + 0.85 * smoothstep(-0.25, 0.35, noise(p.x + 13.0, p.y - 7.0, p.z + 101.0));
}

/// Which part of a tree of `species` (from `hash`) is at `offset`: the sideways offset from the
/// tree's column and the height above the ground. `scale` is the size of the blocks being
/// generated: trunks and canopies grow with it so trees don't fall between the samples of LODs.
fn tree_part_at(species: u32, hash: u32, offset: vec2<f32>, height: f32, scale: f32) -> u32 {
    // Crowns grow with the scale so LODs still catch them. Trunks don't: from that far, a trunk
    // as wide as a LOD block would just look like a brown speck.
    let trunk_half_width = 0.5;
    let grow = 0.35 * (scale - 1.0);
    let in_trunk_column = abs(offset.x) < trunk_half_width && abs(offset.y) < trunk_half_width;
    let p = vec3(offset, height);
    // Trunks start under the ground, so they never float above a block's worth of rounding.
    let base = -2.0;

    switch species {
        case SPECIES_BROADLEAF: {
            let trunk = 4.0 + floor(tree_random(hash, 3u) * 4.0);
            if in_trunk_column && height >= base && height < trunk + 1.0 {
                return PART_TRUNK;
            }
            // A round crown, and two smaller ones to the sides so it's not a perfect ball.
            let radius = 2.5 + tree_random(hash, 4u) * 1.2 + grow;
            let crown = vec3(offset, (height - trunk - 0.5) * 1.2);
            if dot(crown, crown) < radius * radius {
                return PART_LEAVES;
            }
            let angle = tree_random(hash, 5u) * 6.2831853;
            let side = vec2(cos(angle), sin(angle)) * (1.2 + 0.6 * tree_random(hash, 6u));
            let side_radius = radius * 0.75;
            let a = vec3(offset - side, (height - trunk + 0.5) * 1.2);
            let b = vec3(offset + side * 0.8, (height - trunk) * 1.2);
            if dot(a, a) < side_radius * side_radius || dot(b, b) < side_radius * side_radius {
                return PART_LEAVES;
            }
        }
        case SPECIES_CONIFER: {
            let trunk = 8.0 + floor(tree_random(hash, 3u) * 6.0);
            if in_trunk_column && height >= base && height < trunk {
                return PART_TRUNK;
            }
            // A cone from a third of the way up to just above the trunk, in tiers.
            let bottom = trunk * 0.3;
            let top = trunk + 1.5;
            if height >= bottom && height < top {
                let along = (top - height) / (top - bottom);
                let tier = 0.75 + 0.25 * fract(height / 3.0 + tree_random(hash, 4u));
                let radius = (0.6 + along * (2.4 + tree_random(hash, 5u))) * tier + grow;
                if dot(offset, offset) < radius * radius {
                    return PART_LEAVES;
                }
            }
        }
        case SPECIES_CACTUS: {
            let trunk = 2.0 + floor(tree_random(hash, 3u) * 3.0);
            if in_trunk_column && height >= base && height < trunk {
                return PART_TRUNK;
            }
        }
        case SPECIES_ACACIA: {
            // A trunk that bends to one side, under a wide, flat crown.
            let trunk = 5.0 + floor(tree_random(hash, 3u) * 3.0);
            let lean = tree_direction(hash, 5u) * (1.0 + 0.5 * tree_random(hash, 6u));
            let knee = vec3(0.0, 0.0, 2.0);
            let top = vec3(lean, trunk);
            if near_segment(p, vec3(0.0, 0.0, base), knee, 0.55) || near_segment(p, knee, top, 0.7) {
                return PART_TRUNK;
            }
            let radius = 3.2 + 0.6 * tree_random(hash, 4u) + grow;
            let d = vec3(offset - lean, (height - trunk - 0.7) * 3.0);
            if dot(d, d) < radius * radius {
                return PART_LEAVES;
            }
        }
        case SPECIES_JUNGLE: {
            // Tall, with a broad crown on top and a smaller tier a few blocks down.
            let trunk = 10.0 + floor(tree_random(hash, 3u) * 6.0);
            if in_trunk_column && height >= base && height < trunk + 1.0 {
                return PART_TRUNK;
            }
            let radius = 3.6 + 1.0 * tree_random(hash, 4u) + grow;
            let crown = vec3(offset, (height - trunk - 1.0) * 1.7);
            if dot(crown, crown) < radius * radius {
                return PART_LEAVES;
            }
            let tier_radius = 0.6 * radius;
            let tier = vec3(offset, (height - trunk + 4.0) * 2.0);
            if dot(tier, tier) < tier_radius * tier_radius {
                return PART_LEAVES;
            }
        }
        case SPECIES_MANGROVE: {
            // A crown on a short trunk, held up off the ground by arching roots.
            let trunk = 5.0 + floor(tree_random(hash, 3u) * 2.0);
            let hub = vec3(0.0, 0.0, 3.0);
            if in_trunk_column && height >= hub.z && height < trunk + 1.0 {
                return PART_TRUNK;
            }
            let first = tree_random(hash, 5u) * 1.5707963;
            for (var k = 0u; k < 4u; k++) {
                let angle = first + f32(k) * 1.5707963;
                let foot = vec3(vec2(cos(angle), sin(angle)) * 2.6, -1.0);
                if near_segment(p, foot, hub, 0.6) {
                    return PART_TRUNK;
                }
            }
            let radius = 3.0 + 0.8 * tree_random(hash, 4u) + grow;
            let crown = vec3(offset, (height - trunk - 0.5) * 1.4);
            if dot(crown, crown) < radius * radius {
                return PART_LEAVES;
            }
        }
        case SPECIES_PALM: {
            // A trunk curving away from upright, with drooping fronds from its top.
            let trunk = 6.0 + floor(tree_random(hash, 3u) * 4.0);
            let lean = tree_direction(hash, 5u) * (1.2 + 0.8 * tree_random(hash, 6u));
            let along = clamp(height / trunk, 0.0, 1.0);
            if height >= base && height < trunk + 0.5 && length(offset - lean * along * along) < 0.6 {
                return PART_TRUNK;
            }
            let top = vec3(lean, trunk + 0.5);
            let frond_radius = 0.6 + 0.5 * grow;
            if dot(p - top, p - top) < (1.1 + grow) * (1.1 + grow) {
                return PART_LEAVES;
            }
            let first = tree_random(hash, 4u) * 6.2831853;
            for (var k = 0u; k < 5u; k++) {
                let angle = first + f32(k) * 1.2566371;
                let tip = top + vec3(vec2(cos(angle), sin(angle)) * 2.6, -1.6);
                let middle = top + vec3(vec2(cos(angle), sin(angle)) * 1.4, 0.2);
                if near_segment(p, top, middle, frond_radius) || near_segment(p, middle, tip, frond_radius) {
                    return PART_LEAVES;
                }
            }
        }
        case SPECIES_DEAD: {
            // A bare trunk with a few bare branches.
            let trunk = 3.0 + floor(tree_random(hash, 3u) * 4.0);
            if in_trunk_column && height >= base && height < trunk {
                return PART_TRUNK;
            }
            for (var k = 0u; k < 3u; k++) {
                let start = vec3(0.0, 0.0, trunk * (0.45 + 0.15 * f32(k)));
                let end = start + vec3(tree_direction(hash, 10u + k) * 2.0, 1.5 + tree_random(hash, 20u + k));
                if near_segment(p, start, end, 0.6) {
                    return PART_TRUNK;
                }
            }
        }
        case SPECIES_GIANT_MUSHROOM: {
            // A thick stem under a wide dome of a cap.
            let stem = 5.0 + floor(tree_random(hash, 3u) * 5.0);
            if height >= base && height < stem && length(offset) < 0.9 {
                return PART_TRUNK;
            }
            let radius = 3.0 + 1.4 * tree_random(hash, 4u) + grow;
            let up = height - stem;
            let cap = vec3(offset, up / 0.85);
            if up >= -0.5 && dot(cap, cap) < radius * radius {
                return PART_LEAVES;
            }
        }
        case SPECIES_CRYSTAL: {
            // A tall, tilted shard of crystal, with smaller glowing shards around its foot.
            let tall = 6.0 + floor(tree_random(hash, 3u) * 6.0);
            let tip = vec3(tree_direction(hash, 5u) * 1.2, tall);
            let main = segment_distance(p, vec3(0.0, 0.0, base), tip);
            if main.x < 1.3 * (1.0 - main.y) + 0.3 {
                return PART_TRUNK;
            }
            for (var k = 0u; k < 3u; k++) {
                let side = tree_direction(hash, 10u + k);
                let shard = segment_distance(p, vec3(side * 1.2, base), vec3(side * 3.2, tall * (0.3 + 0.1 * f32(k))));
                if shard.x < 0.8 * (1.0 - shard.y) + 0.25 + 0.5 * grow {
                    return PART_LEAVES;
                }
            }
        }
        default: {}
    }
    return PART_NONE;
}
