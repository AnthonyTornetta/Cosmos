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

const PART_NONE: u32 = 0u;
const PART_TRUNK: u32 = 1u;
const PART_LEAVES: u32 = 2u;

/// Steepest ground (blocks of height per block across) trees grow on. Gentler than where
/// overhangs start, so the ground under a tree is always where the heightfield says.
const TREE_MAX_SLOPE: f32 = 0.4;

/// How much of the ground trees of `species` cover where `tree_density` is `density`, 0 to 1.
/// Distant terrain shows this much of it as canopy.
fn canopy_cover(species: u32, density: f32) -> f32 {
    if species == SPECIES_CACTUS {
        return 0.0;
    }
    // A crown covers a bit over half of its cell.
    return 0.6 * density;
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

/// The species that suits a climate (temperature and humidity, 0 to 100).
fn tree_species(temperature: f32, humidity: f32) -> u32 {
    if temperature > 62.0 && humidity < 30.0 {
        return SPECIES_CACTUS;
    }
    if temperature < 42.0 {
        return SPECIES_CONIFER;
    }
    return SPECIES_BROADLEAF;
}

/// The chance (0 to 1) that a cell has a tree, for its climate and position.
///
/// Wetter places are more wooded, and noise gathers trees into woods with clearings between them.
fn tree_density(species: u32, humidity: f32, position: vec3<f32>, seed: vec4<u32>) -> f32 {
    if species == SPECIES_CACTUS {
        return 0.06;
    }
    let p = (terrain_seed_offset(seed) + position) * (1.0 / 260.0);
    let woods = smoothstep(-0.25, 0.35, noise(p.x + 13.0, p.y - 7.0, p.z + 101.0));
    return smoothstep(35.0, 75.0, humidity) * (0.12 + 0.78 * woods);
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
        default: {}
    }
    return PART_NONE;
}
