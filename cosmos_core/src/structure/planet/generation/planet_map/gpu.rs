//! Planet maps on the GPU.
//!
//! Each terrain compute worker has one storage buffer of map texels and one of river segments,
//! split into [`MAP_SLOTS`] fixed-size slots, so one dispatch can generate terrain for several
//! planets. Must match `planet_map.wesl`.

use bevy::{
    prelude::*,
    render::{render_resource::Buffer, renderer::RenderQueue},
};
use bytemuck::{Pod, Zeroable, cast_slice};

use super::{
    PlanetMap,
    generator::{MAX_RESOLUTION, NO_RIVER, PlanetMapData, cube},
};
use crate::structure::planet::generation::terrain_generation::U32Vec4;

/// Planets whose maps fit on the GPU at once (per worker).
pub const MAP_SLOTS: usize = 4;
/// Texels reserved per slot: enough for the largest map, with borders.
pub const SLOT_TEXELS: usize = cube::FACES * (MAX_RESOLUTION + 2 * cube::BORDER) * (MAX_RESOLUTION + 2 * cube::BORDER);
/// River segments reserved per slot. Planets with more lose their smallest rivers.
pub const SLOT_RIVERS: usize = 32_768;

/// Name of the texel buffer in each worker.
pub const TEXELS_BUFFER: &str = "planet_map_texels";
/// Name of the river buffer in each worker.
pub const RIVERS_BUFFER: &str = "planet_map_rivers";

#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
#[repr(C)]
/// A map texel as the shaders read it. Mirrors `MapTexel` in `planet_map.wesl`.
pub struct GpuMapTexel {
    /// Terrain height, blocks above sea level.
    pub height: f32,
    /// Lake surface (or 0 for sea level), blocks above sea level.
    pub water: f32,
    /// temperature | humidity << 8 | mountain << 16 | flags << 24
    pub packed: u32,
    /// Indices of the two nearest river segments in the river buffer, or `u32::MAX`.
    pub rivers: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
#[repr(C)]
/// A river segment as the shaders read it. Mirrors `RiverSegment` in `planet_map.wesl`.
pub struct GpuRiverSegment {
    /// xyz: upstream end (blocks from the planet's center, on the sea-level sphere). w: water level there.
    pub start: [f32; 4],
    /// xyz: downstream end. w: water level there.
    pub end: [f32; 4],
    /// x: width, y: depth, z: the downstream segment's index, w: the main upstream segment's
    /// index (both bit-cast from `u32`, `u32::MAX` if none).
    pub size: [f32; 4],
}

/// The size of each buffer, in bytes.
pub fn texel_buffer_size() -> u64 {
    (MAP_SLOTS * SLOT_TEXELS * size_of::<GpuMapTexel>()) as u64
}

/// The size of each buffer, in bytes.
pub fn river_buffer_size() -> u64 {
    (MAP_SLOTS * SLOT_RIVERS * size_of::<GpuRiverSegment>()) as u64
}

/// Converts a map's texels for the GPU. River indices point into the slot's part of the river buffer.
pub fn pack_texels(map: &PlanetMapData, river_offset: u32) -> Vec<GpuMapTexel> {
    let kept_rivers = river_order(map);
    // Map from original segment index to position in the slot, or NO_RIVER if dropped.
    let mut position = vec![NO_RIVER; map.rivers.len()];
    for (slot_index, original) in kept_rivers.iter().enumerate() {
        position[*original] = river_offset + slot_index as u32;
    }

    map.texels
        .iter()
        .map(|t| GpuMapTexel {
            height: t.height,
            water: t.water,
            packed: t.temperature as u32 | (t.humidity as u32) << 8 | (t.mountain as u32) << 16 | (t.flags as u32) << 24,
            rivers: t.rivers.map(|r| if r == NO_RIVER { NO_RIVER } else { position[r as usize] }),
        })
        .collect()
}

/// The segments that fit in a slot, biggest rivers first.
fn river_order(map: &PlanetMapData) -> Vec<usize> {
    let mut order: Vec<usize> = (0..map.rivers.len()).collect();
    if order.len() > SLOT_RIVERS {
        order.sort_by(|a, b| map.rivers[*b].width.total_cmp(&map.rivers[*a].width).then(a.cmp(b)));
        order.truncate(SLOT_RIVERS);
        order.sort();
    }
    order
}

/// Converts a map's river segments for the GPU, in the order [`pack_texels`] refers to them.
pub fn pack_rivers(map: &PlanetMapData, river_offset: u32) -> Vec<GpuRiverSegment> {
    let order = river_order(map);
    let mut position = vec![NO_RIVER; map.rivers.len()];
    for (slot_index, original) in order.iter().enumerate() {
        position[*original] = river_offset + slot_index as u32;
    }
    let link = |r: u32| f32::from_bits(if r == NO_RIVER { NO_RIVER } else { position[r as usize] });

    order
        .into_iter()
        .map(|i| {
            let r = &map.rivers[i];
            GpuRiverSegment {
                start: [r.start[0], r.start[1], r.start[2], r.start_level],
                end: [r.end[0], r.end[1], r.end[2], r.end_level],
                size: [r.width, r.depth, link(r.downstream), link(r.upstream)],
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
struct Slot {
    planet: Entity,
    /// Identifies the exact map uploaded, in case the planet's map is ever replaced.
    map: usize,
    last_used: u64,
}

#[derive(Default, Debug)]
/// Tracks which planet's map is in which slot of a worker's map buffers.
pub struct PlanetMapSlots {
    slots: [Option<Slot>; MAP_SLOTS],
    clock: u64,
}

impl PlanetMapSlots {
    /// Starts a new dispatch. Slots used since the last call can be replaced again.
    pub fn begin_batch(&mut self) {
        self.clock += 1;
    }

    /// Makes sure `planet`'s map is on the GPU, uploading it into the least recently used slot if
    /// needed, and returns the reference to put in `GenerationParams::map`.
    ///
    /// Returns `None` if every slot is already used by this batch (see [`Self::begin_batch`]).
    pub fn reference(&mut self, planet: Entity, map: &PlanetMap, queue: &RenderQueue, texels: &Buffer, rivers: &Buffer) -> Option<U32Vec4> {
        let map_id = std::sync::Arc::as_ptr(&map.0) as usize;
        let clock = self.clock;

        let index = if let Some(index) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.planet == planet && s.map == map_id))
        {
            index
        } else {
            let index = (0..MAP_SLOTS)
                .filter(|i| self.slots[*i].as_ref().is_none_or(|s| s.last_used != clock))
                .min_by_key(|i| self.slots[*i].as_ref().map(|s| s.last_used).unwrap_or(0))?;

            let river_offset = (index * SLOT_RIVERS) as u32;
            let packed_texels = pack_texels(&map.0, river_offset);
            let packed_rivers = pack_rivers(&map.0, river_offset);
            queue.write_buffer(
                texels,
                (index * SLOT_TEXELS * size_of::<GpuMapTexel>()) as u64,
                cast_slice(&packed_texels),
            );
            if !packed_rivers.is_empty() {
                queue.write_buffer(
                    rivers,
                    (index * SLOT_RIVERS * size_of::<GpuRiverSegment>()) as u64,
                    cast_slice(&packed_rivers),
                );
            }
            self.slots[index] = Some(Slot {
                planet,
                map: map_id,
                last_used: clock,
            });
            index
        };

        let slot = self.slots[index].as_mut().expect("Set above");
        slot.last_used = clock;

        Some(map_reference(index, map.0.grid.n))
    }
}

/// The value of `GenerationParams::map` for a map in `slot` with `n` texels per face side.
pub fn map_reference(slot: usize, n: usize) -> U32Vec4 {
    U32Vec4::new((slot * SLOT_TEXELS) as u32, n as u32, (slot * SLOT_RIVERS) as u32, 0)
}
