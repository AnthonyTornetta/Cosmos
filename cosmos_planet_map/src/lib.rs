//! Builds a planet's map: a coarse cube map of its whole surface, made once per planet.
//!
//! The game uses this through `cosmos_core::structure::planet::generation::planet_map`.
//!
//! The map holds what can't be worked out one spot at a time: plates and mountain ranges, the
//! valleys erosion carves, lakes, rivers that run downhill to the sea, and climate. Terrain
//! shaders interpolate it and add local detail on top.
//!
//! Everything here only depends on the seed and sea level, and only uses math that gives
//! bit-identical results on every machine, so the server and clients each build the same map
//! instead of sending it over the network. This crate has no dependencies, so tools outside the
//! game can use it directly.

#![warn(missing_docs)]

pub mod climate;
pub mod cube;
pub mod graph;
pub mod hydrology;
pub mod noise;
pub mod tectonics;

pub use hydrology::RiverSegment;

use cube::{BORDER, CubeGrid, FACES};
use graph::Graph;

/// Most texels along a face's side. Bigger planets get bigger texels instead.
pub const MAX_RESOLUTION: usize = 256;
/// Fewest texels along a face's side.
pub const MIN_RESOLUTION: usize = 48;
/// Texel size the resolution aims for, in blocks at sea level.
const TARGET_TEXEL_BLOCKS: f32 = 32.0;

/// Lakes smaller than this many texels are filled in.
const MIN_LAKE_TEXELS: usize = 10;
/// Depressions shallower than this (in blocks) are filled in.
const MIN_LAKE_DEPTH: f32 = 3.0;

/// Marks a texel with no river segment nearby.
pub const NO_RIVER: u32 = u32::MAX;

/// Texel flags.
pub mod flags {
    /// Under the sea.
    pub const OCEAN: u8 = 1;
    /// Under a lake.
    pub const LAKE: u8 = 2;
    /// A river runs through it.
    pub const RIVER: u8 = 4;
}

/// What a planet map is generated from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapSettings {
    /// The planet's terrain seed.
    pub seed: u64,
    /// Sea level: the `lp_radius` of the sea surface, in blocks.
    pub sea_level: f32,
    /// How far above sea level the planet has room for terrain, in blocks: from the sea to the
    /// edge of the planet's blocks.
    pub max_height: f32,
}

impl MapSettings {
    /// Texels along each side of a face.
    pub fn resolution(&self) -> usize {
        // A face's side is a quarter of the way around the planet.
        let side = self.sea_level * std::f32::consts::FRAC_PI_2;
        let n = ((side / TARGET_TEXEL_BLOCKS / 16.0).round() as usize) * 16;
        n.clamp(MIN_RESOLUTION, MAX_RESOLUTION)
    }
}

/// One texel of a planet map.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MapTexel {
    /// Terrain height in blocks above sea level (negative below it).
    pub height: f32,
    /// Height of the water surface in blocks above sea level: the lake's surface for lakes, and 0
    /// (sea level) everywhere else.
    pub water: f32,
    /// Biome temperature parameter, 0 to 100.
    pub temperature: u8,
    /// Biome humidity parameter, 0 to 100.
    pub humidity: u8,
    /// How mountainous the plates make this spot, 0 to 255.
    pub mountain: u8,
    /// See [`flags`].
    pub flags: u8,
    /// The two river segments closest to this texel's center (from different stretches of river),
    /// or [`NO_RIVER`].
    pub rivers: [u32; 2],
}

/// A planet's map.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanetMapData {
    /// The map's layout.
    pub grid: CubeGrid,
    /// Sea level radius the map was made for, in blocks.
    pub sea_level: f32,
    /// Every texel, including each face's border (see [`CubeGrid::bordered_index`]).
    pub texels: Vec<MapTexel>,
    /// Every river segment.
    pub rivers: Vec<RiverSegment>,
}

impl MapTexel {
    /// The river segments recorded for this texel.
    pub fn river_segments(&self) -> impl Iterator<Item = u32> {
        self.rivers.into_iter().filter(|r| *r != NO_RIVER)
    }
}

impl PlanetMapData {
    /// The texel at (i, j) of `face`, where `i` and `j` may reach into the border.
    pub fn texel(&self, face: usize, i: isize, j: isize) -> &MapTexel {
        &self.texels[self.grid.bordered_index(face, i, j)]
    }

    /// The texel whose cell contains `direction`.
    pub fn texel_at(&self, direction: [f32; 3]) -> &MapTexel {
        let (face, x, y) = self.grid.texel_coords(direction);
        let n = self.grid.n as isize;
        let i = (x + 0.5).floor().clamp(0.0, (n - 1) as f32) as isize;
        let j = (y + 0.5).floor().clamp(0.0, (n - 1) as f32) as isize;
        self.texel(face, i, j)
    }

    /// Height (blocks above sea level) in `direction`, bilinearly interpolated.
    pub fn height_at(&self, direction: [f32; 3]) -> f32 {
        let (face, x, y) = self.grid.texel_coords(direction);
        let i = x.floor();
        let j = y.floor();
        let (tx, ty) = (x - i, y - j);
        let (i, j) = (i as isize, j as isize);
        let h = |di: isize, dj: isize| self.texel(face, i + di, j + dj).height;
        let top = h(0, 0) + (h(1, 0) - h(0, 0)) * tx;
        let bottom = h(0, 1) + (h(1, 1) - h(0, 1)) * tx;
        top + (bottom - top) * ty
    }
}

/// How far the terrain shader can raise the ground above the map's height (hills and crags), in
/// blocks. See `terrain.wesl`.
const DETAIL_HEADROOM: f32 = 100.0;

/// `h`, squeezed smoothly so it never reaches `ceiling`. Heights below 80% of it are unchanged.
fn soft_ceiling(h: f32, ceiling: f32) -> f32 {
    // Planets too small for any relief still keep land just above the sea.
    let ceiling = ceiling.max(1.0);
    let knee = 0.8 * ceiling;
    if h <= knee {
        return h;
    }
    let room = ceiling - knee;
    knee + room * ((h - knee) / room).tanh()
}

/// Generates a planet's map. Takes about a second for the largest planets.
pub fn generate(settings: &MapSettings) -> PlanetMapData {
    let grid = CubeGrid { n: settings.resolution() };
    let graph = Graph::new(grid, settings.sea_level);
    let seed = settings.seed;

    let tectonics = tectonics::simulate(&graph, seed);
    let mut height = tectonics.height;
    let ocean: Vec<bool> = height.iter().map(|h| *h < 0.0).collect();

    hydrology::erode(
        &graph,
        &mut height,
        &tectonics.uplift,
        &ocean,
        &hydrology::ErosionSettings {
            iterations: 60,
            erodibility: 0.02,
            diffusion: 0.05,
            uplift: 2.0,
        },
    );

    // Mountains flatten out short of the edge of the planet's blocks, leaving room for the detail
    // the terrain shader adds on top.
    let ceiling = settings.max_height - DETAIL_HEADROOM;
    for h in &mut height {
        *h = soft_ceiling(*h, ceiling);
    }

    // Small depressions silt up; only big ones stay as lakes.
    let flow = hydrology::route(&graph, &height, &ocean);
    hydrology::fill_small_lakes(&graph, &mut height, &flow, &ocean, MIN_LAKE_TEXELS, MIN_LAKE_DEPTH);
    let flow = hydrology::route(&graph, &height, &ocean);

    let lake: Vec<bool> = (0..height.len())
        .map(|i| !ocean[i] && flow.filled[i] - height[i] > MIN_LAKE_DEPTH)
        .collect();
    let water: Vec<bool> = (0..height.len()).map(|i| ocean[i] || lake[i]).collect();

    let rivers = hydrology::rivers(&graph, &flow, &water, seed);
    let nearest_river = hydrology::nearest_segments(&graph, &rivers);
    let climate = climate::simulate(&graph, &height, &ocean, &lake, seed);

    let mut has_river = vec![false; height.len()];
    for segment in &rivers {
        has_river[grid.texel_of(segment.start)] = true;
    }

    let interior: Vec<MapTexel> = (0..height.len())
        .map(|i| MapTexel {
            height: height[i],
            water: if lake[i] { flow.filled[i] } else { 0.0 },
            temperature: climate.temperature[i].round() as u8,
            humidity: climate.humidity[i].round() as u8,
            mountain: (tectonics.mountain[i] * 255.0).round() as u8,
            flags: (if ocean[i] { flags::OCEAN } else { 0 })
                | (if lake[i] { flags::LAKE } else { 0 })
                | (if has_river[i] { flags::RIVER } else { 0 }),
            rivers: nearest_river[i],
        })
        .collect();

    PlanetMapData {
        grid,
        sea_level: settings.sea_level,
        texels: add_borders(grid, &interior),
        rivers,
    }
}

/// Lays the interior texels out with a border around each face, filled from the neighboring faces.
///
/// Heights and water levels in the border are interpolated at the border texel's exact
/// direction so shaders on either side of an edge see nearly the same surface. Everything else
/// is copied from the nearest texel.
fn add_borders(grid: CubeGrid, interior: &[MapTexel]) -> Vec<MapTexel> {
    let mut texels = vec![MapTexel::default(); grid.bordered_len()];
    let n = grid.n as isize;
    let b = BORDER as isize;

    let at = |face: usize, i: isize, j: isize| interior[grid.index(face, i.clamp(0, n - 1) as usize, j.clamp(0, n - 1) as usize)];

    for face in 0..FACES {
        for j in -b..n + b {
            for i in -b..n + b {
                let index = grid.bordered_index(face, i, j);
                if (0..n).contains(&i) && (0..n).contains(&j) {
                    texels[index] = interior[grid.index(face, i as usize, j as usize)];
                    continue;
                }

                let direction = grid.texel_direction(face, i, j);
                let (other, x, y) = grid.texel_coords(direction);
                let x = x.clamp(0.0, (n - 1) as f32);
                let y = y.clamp(0.0, (n - 1) as f32);
                let (x0, y0) = (x.floor(), y.floor());
                let (tx, ty) = (x - x0, y - y0);
                let (x0, y0) = (x0 as isize, y0 as isize);

                let mut texel = at(other, (x + 0.5).floor() as isize, (y + 0.5).floor() as isize);
                let h = |i: isize, j: isize| at(other, i, j).height;
                let top = h(x0, y0) + (h(x0 + 1, y0) - h(x0, y0)) * tx;
                let bottom = h(x0, y0 + 1) + (h(x0 + 1, y0 + 1) - h(x0, y0 + 1)) * tx;
                texel.height = top + (bottom - top) * ty;
                texels[index] = texel;
            }
        }
    }
    texels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_scales_with_planet_size() {
        let small = MapSettings {
            seed: 1,
            sea_level: 768.0,
            max_height: 256.0,
        };
        let large = MapSettings {
            seed: 1,
            sea_level: 6144.0,
            max_height: 2048.0,
        };
        assert_eq!(small.resolution(), MIN_RESOLUTION);
        assert_eq!(large.resolution(), MAX_RESOLUTION);
    }

    #[test]
    fn soft_ceiling_keeps_low_ground_and_never_reaches_the_ceiling() {
        assert_eq!(soft_ceiling(-150.0, 400.0), -150.0);
        assert_eq!(soft_ceiling(300.0, 400.0), 300.0);
        let mut last = soft_ceiling(320.0, 400.0);
        for h in [350.0, 400.0, 600.0, 2000.0] {
            let squeezed = soft_ceiling(h, 400.0);
            assert!(squeezed > last && squeezed <= 400.0, "{h} -> {squeezed}");
            last = squeezed;
        }
    }

    #[test]
    fn map_heights_leave_room_for_detail_below_the_planet_edge() {
        let settings = MapSettings {
            seed: 3,
            sea_level: 1536.0,
            max_height: 512.0,
        };
        let map = generate(&settings);
        let highest = map.texels.iter().map(|t| t.height).fold(f32::MIN, f32::max);
        assert!(highest <= settings.max_height - DETAIL_HEADROOM, "{highest}");
    }

    #[test]
    fn generation_is_deterministic() {
        let settings = MapSettings {
            seed: 12345,
            sea_level: 900.0,
            max_height: 300.0,
        };
        assert_eq!(generate(&settings), generate(&settings));
    }

    #[test]
    fn map_has_land_sea_and_rivers_reaching_water() {
        let settings = MapSettings {
            seed: 99,
            sea_level: 1536.0,
            max_height: 512.0,
        };
        let map = generate(&settings);
        let n = map.grid.n as isize;

        let mut land = 0;
        let mut total = 0;
        for face in 0..FACES {
            for j in 0..n {
                for i in 0..n {
                    total += 1;
                    if map.texel(face, i, j).flags & flags::OCEAN == 0 {
                        land += 1;
                    }
                }
            }
        }
        let land_fraction = land as f32 / total as f32;
        assert!((0.15..0.7).contains(&land_fraction), "land fraction {land_fraction}");
        assert!(!map.rivers.is_empty());

        // Rivers never flow uphill.
        for segment in &map.rivers {
            assert!(segment.end_level <= segment.start_level + 1e-3, "{segment:?}");
        }
    }
}

#[cfg(test)]
mod river_lookup_tests {
    use super::{noise::Rng, *};

    fn distance(p: [f32; 3], r: &RiverSegment) -> f32 {
        let ab = [r.end[0] - r.start[0], r.end[1] - r.start[1], r.end[2] - r.start[2]];
        let ap = [p[0] - r.start[0], p[1] - r.start[1], p[2] - r.start[2]];
        let ab2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        let t = if ab2 > 0.0 {
            ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / ab2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        graph::length([ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t])
    }

    /// What `nearest_river` in `planet_map.wesl` finds: the segments recorded in the 3x3 texels
    /// around the point, and the segments just up and downstream of those.
    fn windowed(map: &PlanetMapData, p: [f32; 3]) -> f32 {
        let (face, x, y) = map.grid.texel_coords(p);
        let (ci, cj) = ((x + 0.5).floor() as isize, (y + 0.5).floor() as isize);
        let mut best = f32::MAX;
        for j in -1..=1 {
            for i in -1..=1 {
                let t = map.texel(
                    face,
                    (ci + i).clamp(-2, map.grid.n as isize + 1),
                    (cj + j).clamp(-2, map.grid.n as isize + 1),
                );
                for r in t.river_segments() {
                    let segment = &map.rivers[r as usize];
                    best = best.min(distance(p, segment));
                    for link in [segment.downstream, segment.upstream] {
                        if link != NO_RIVER {
                            best = best.min(distance(p, &map.rivers[link as usize]));
                        }
                    }
                }
            }
        }
        best
    }

    #[test]
    fn shaders_find_the_nearest_river_near_rivers() {
        let map = generate(&MapSettings {
            seed: 1,
            sea_level: 3072.0,
            max_height: 1024.0,
        });
        let mut rng = Rng::new(5, 5);
        let mut misses = 0;
        let samples = 20_000;
        for _ in 0..samples {
            let r = &map.rivers[rng.range_usize(0, map.rivers.len())];
            let t = rng.next_f32();
            let base = [
                r.start[0] + (r.end[0] - r.start[0]) * t,
                r.start[1] + (r.end[1] - r.start[1]) * t,
                r.start[2] + (r.end[2] - r.start[2]) * t,
            ];
            let offset = [rng.range(-40.0, 40.0), rng.range(-40.0, 40.0), rng.range(-40.0, 40.0)];
            let p = [base[0] + offset[0], base[1] + offset[1], base[2] + offset[2]];
            let len = graph::length(p);
            let p = [p[0] / len * map.sea_level, p[1] / len * map.sea_level, p[2] / len * map.sea_level];

            let truth = map.rivers.iter().map(|r| distance(p, r)).fold(f32::MAX, f32::min);
            if truth < 45.0 && windowed(&map, p) > truth + 0.5 {
                misses += 1;
            }
        }
        assert!(
            misses * 5000 < samples,
            "{misses} of {samples} points near rivers miss their nearest river"
        );
    }
}
