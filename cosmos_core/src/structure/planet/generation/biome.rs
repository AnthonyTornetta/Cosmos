//! This dictates which blocks should be placed on the generated terrain

use std::{hash::Hash, ops::Range};

use bevy::{app::App, log::warn, math::Vec3};
use serde::{Deserialize, Serialize};

use crate::{
    netty::sync::registry::sync_registry,
    registry::{Registry, create_registry, identifiable::Identifiable},
    utils::array_utils::flatten,
};

use super::{
    biome_rules::{self, BiomeRule, elevation_for_height},
    block_layers::BlockLayers,
};
use crate::block::Block;

/// A biome represents what blocks will be used to populate & decorate the generated terrain.
///
/// Biomes can be linked to biospheres, which will then call their methods to generate their terrain.
///
/// Biomes don't do anything, until registered in the [`BiosphereBiomesRegistry`] for the biosphere(s) they should belong to.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Biome {
    unlocalized_name: String,
    id: u16,
    block_layers: BlockLayers,
    /// The blocks each tree species is made of here (indexed by [`TreeSpecies::index`]).
    trees: [Option<TreeBlocks>; TreeSpecies::COUNT],
    /// The most of its tree cells this biome fills with trees, 0 to 1.
    tree_density: f32,
    /// What's scattered on the ground here, with the chance (0 to 1) of each on a ground block.
    decorations: Vec<(Decoration, f32)>,
}

/// Something scattered on a biome's ground.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub enum Decoration {
    /// A block (usually a plant) on the ground.
    Plant(Block),
    /// A small cluster of a few blocks on the ground.
    Boulder(Block),
    /// Takes the place of the ground's top block.
    Ground(Block),
}

/// The kinds of trees terrain generation grows. Where they grow and their shapes are decided in
/// `trees.wesl`; each biome decides which grow there and what blocks they're made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeSpecies {
    /// A short trunk with a round crown.
    Broadleaf,
    /// A tall trunk with a tiered cone of leaves.
    Conifer,
    /// A short column, no leaves.
    Cactus,
    /// A trunk that bends to one side, under a wide, flat crown.
    Acacia,
    /// A tall trunk with a broad crown and a smaller tier below it.
    Jungle,
    /// A crown held up off the ground by arching roots.
    Mangrove,
    /// A curving trunk with drooping fronds.
    Palm,
    /// A bare trunk with bare branches, no leaves.
    Dead,
    /// A thick stem (trunk) under a domed cap (leaves).
    GiantMushroom,
    /// A tall, tilted crystal shard (trunk) with smaller shards around its foot (leaves).
    Crystal,
}

impl TreeSpecies {
    /// Number of species.
    pub const COUNT: usize = 10;

    /// Every species, in the order of their numbers in the shaders.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Broadleaf,
        Self::Conifer,
        Self::Cactus,
        Self::Acacia,
        Self::Jungle,
        Self::Mangrove,
        Self::Palm,
        Self::Dead,
        Self::GiantMushroom,
        Self::Crystal,
    ];

    /// The species with this number in the shaders (`SPECIES_*` in `trees.wesl`).
    pub fn from_gpu(value: u32) -> Option<Self> {
        Self::ALL.get((value as usize).checked_sub(1)?).copied()
    }

    /// The species' number in the shaders (`SPECIES_*` in `trees.wesl`).
    pub fn to_gpu(self) -> u32 {
        self.index() as u32 + 1
    }

    /// Index into per-species arrays.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// A part of a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreePart {
    /// The trunk.
    Trunk,
    /// The leaves.
    Leaves,
}

/// The blocks a tree species is made of in a biome.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct TreeBlocks {
    /// The trunk's block.
    pub trunk: Block,
    /// The leaves' block. Species without leaves never use this.
    pub leaves: Block,
    /// How often this species grows here, relative to the biome's other species.
    pub weight: f32,
}

impl Biome {
    /// A biome is a structure that dictates how terrain will be generated.
    pub fn new(unlocalized_name: impl Into<String>, block_layers: BlockLayers) -> Self {
        Self {
            unlocalized_name: unlocalized_name.into(),
            block_layers,
            id: 0,
            trees: Default::default(),
            tree_density: 0.0,
            decorations: vec![],
        }
    }

    /// Scatters `decoration` on this biome's ground: `chance` (0 to 1) of each top block gets one.
    /// A block gets at most one decoration, so the chances should add up to at most 1.
    pub fn with_decoration(mut self, decoration: Decoration, chance: f32) -> Self {
        self.decorations.push((decoration, chance));
        self
    }

    /// The decoration for a top block of this biome's ground, picked by `r` (0 to 1).
    pub fn decoration(&self, r: f32) -> Option<&Decoration> {
        let mut cumulative = 0.0;
        for (decoration, chance) in &self.decorations {
            cumulative += chance;
            if r < cumulative {
                return Some(decoration);
            }
        }
        None
    }

    /// Lets `species` grow in this biome, made of these blocks. `weight` is how often it grows
    /// relative to the biome's other species.
    ///
    /// Trees only grow if [`Self::with_tree_density`] is set too.
    pub fn with_tree(mut self, species: TreeSpecies, trunk: &Block, leaves: &Block, weight: f32) -> Self {
        self.trees[species.index()] = Some(TreeBlocks {
            trunk: trunk.clone(),
            leaves: leaves.clone(),
            weight,
        });
        self
    }

    /// The most of its tree cells (one per 7x7 blocks) this biome fills with trees, 0 to 1. Noise
    /// thins it into woods and clearings.
    pub fn with_tree_density(mut self, density: f32) -> Self {
        self.tree_density = density;
        self
    }

    /// Returns this biome's block layers that will be used to fill in the terrain
    pub fn block_layers(&self) -> &BlockLayers {
        &self.block_layers
    }

    /// The block for `part` of a `species` tree here, or `None` if the species doesn't grow here.
    pub fn tree_block(&self, species: TreeSpecies, part: TreePart) -> Option<&Block> {
        let blocks = self.trees[species.index()].as_ref()?;
        Some(match part {
            TreePart::Trunk => &blocks.trunk,
            TreePart::Leaves => &blocks.leaves,
        })
    }
}

impl Identifiable for Biome {
    fn id(&self) -> u16 {
        self.id
    }

    fn unlocalized_name(&self) -> &str {
        &self.unlocalized_name
    }

    fn set_numeric_id(&mut self, id: u16) {
        self.id = id;
    }
}

impl PartialEq for Biome {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for Biome {}

impl Hash for Biome {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u16(self.id())
    }
}

const LOOKUP_TABLE_PRECISION: usize = 101;
const LOOKUP_TABLE_SIZE: usize = LOOKUP_TABLE_PRECISION * LOOKUP_TABLE_PRECISION * LOOKUP_TABLE_PRECISION;

#[derive(Clone, Serialize, Deserialize, Debug)]
/// Links a biosphere and all the biomes it has together
pub struct BiosphereBiomesRegistry {
    id: u16,
    unlocalized_name: String,
    /// Contains a list of indicies to the biomes vec
    ///
    /// The vec will always be a size of `LOOKUP_TABLE_SIZE`, but using a `Box<[u8; LOOKUP_TABLE_SIZE]>` blows the stack in debug mode.
    /// See https://github.com/rust-lang/rust/issues/53827
    lookup_table: Vec<u8>,

    /// All the registered biomes
    biomes: Vec<u16>,
    /// Only used before `construct_lookup_table` method is called, used to store the biomes + their
    /// [`BiomeParameters`] and [`BiomeRange`] before all the possibilities are computed.
    todo_biomes: Vec<(Vec3, BiomeRange, usize)>,
}

impl Identifiable for BiosphereBiomesRegistry {
    fn id(&self) -> u16 {
        self.id
    }

    fn set_numeric_id(&mut self, id: u16) {
        self.id = id;
    }

    fn unlocalized_name(&self) -> &str {
        &self.unlocalized_name
    }
}

#[derive(Clone, Copy, Debug)]
/// Dictates the optimal parameters for this biome to generate.
///
/// The most fit biome will be selected for each block on a planet
pub struct BiomeParameters {
    /// This must be within 0.0 to 100.0
    pub ideal_temperature: f32,
    /// This must be within 0.0 to 100.0
    pub ideal_elevation: f32,
    /// This must be within 0.0 to 100.0
    pub ideal_humidity: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// Where a biome can generate: it's only picked for parameters inside every one of these ranges.
///
/// Among the biomes whose ranges contain some parameters, the one with the nearest
/// [`BiomeParameters`] is picked.
pub struct BiomeRange {
    /// Elevations (0 to 100, 50 is sea level) this biome can generate at.
    pub elevation: Range<f32>,
    /// Humidities (0 to 100) this biome can generate at.
    pub humidity: Range<f32>,
    /// Temperatures (0 to 100) this biome can generate at.
    pub temperature: Range<f32>,
    /// 0 for a common biome. Otherwise this biome only generates in rare patches of this kind
    /// (1 to 7), where it takes priority over common biomes.
    pub rare_patch: u8,
    /// Whether this biome wins wherever its range reaches, over common biomes without priority.
    pub priority: bool,
}

impl BiomeRange {
    /// Every possible parameter.
    pub const ANY: Self = Self {
        elevation: 0.0..101.0,
        humidity: 0.0..101.0,
        temperature: 0.0..101.0,
        rare_patch: 0,
        priority: false,
    };

    /// Limits the heights (blocks above sea level, negative below it) this biome can generate at.
    /// Use infinities for no limit.
    pub fn height(self, range: Range<f32>) -> Self {
        // The top elevation (100) is inside a range that reaches it.
        let end = elevation_for_height(range.end);
        self.elevation(elevation_for_height(range.start)..if end >= 100.0 { 101.0 } else { end })
    }

    /// Makes this a rare biome that only generates in patches of kind `patch` (1 to 7), where it
    /// takes priority over the common biomes.
    pub fn rare_patch(mut self, patch: u8) -> Self {
        assert!((1..=7).contains(&patch), "Rare patches are 1 to 7, not {patch}");
        self.rare_patch = patch;
        self
    }

    /// Makes this biome win wherever its range reaches, over common biomes without priority,
    /// whatever their ideals. For biomes that are mostly about where they are, like swamps on low,
    /// wet ground.
    pub fn with_priority(mut self) -> Self {
        self.priority = true;
        self
    }

    /// Whether whole-number `params` ((elevation, humidity, temperature)) are inside this range.
    fn contains(&self, params: [f32; 3]) -> bool {
        self.elevation.contains(&params[0]) && self.humidity.contains(&params[1]) && self.temperature.contains(&params[2])
    }

    /// Limits the elevations (0 to 100, 50 is sea level) this biome can generate at.
    pub fn elevation(mut self, range: Range<f32>) -> Self {
        self.elevation = range;
        self
    }

    /// Limits the humidities (0 to 100) this biome can generate at.
    pub fn humidity(mut self, range: Range<f32>) -> Self {
        self.humidity = range;
        self
    }

    /// Limits the temperatures (0 to 100) this biome can generate at.
    pub fn temperature(mut self, range: Range<f32>) -> Self {
        self.temperature = range;
        self
    }
}

/// A [`BiomeRule`] without trees.
fn rule_for(ideal: Vec3, range: &BiomeRange) -> BiomeRule {
    BiomeRule {
        ideal: ideal.to_array(),
        range: [range.elevation.clone(), range.humidity.clone(), range.temperature.clone()].map(|r| [r.start, r.end]),
        rare_patch: range.rare_patch,
        priority: range.priority,
        tree_density: 0.0,
        trees: vec![],
    }
}

impl Default for BiomeRange {
    fn default() -> Self {
        Self::ANY
    }
}

impl BiosphereBiomesRegistry {
    /// Creates an empty biosphere-biome registry.
    pub fn new(biosphere_unlocalized_name: impl Into<String>) -> Self {
        Self {
            unlocalized_name: biosphere_unlocalized_name.into(),
            id: 0,
            lookup_table: vec![0; LOOKUP_TABLE_SIZE],
            biomes: vec![],
            todo_biomes: Default::default(),
        }
    }

    /// This only has to be called on the server
    ///
    /// The BiosphereBiomesRegistry will not reutrn proper biomes until this is called.
    ///
    /// Parameters outside every biome's [`BiomeRange`] get the biome with the nearest ideal parameters.
    pub fn construct_lookup_table(&mut self) {
        let mut uncovered = 0;
        let rules: Vec<BiomeRule> = self.todo_biomes.iter().map(|(ideal, range, _)| rule_for(*ideal, range)).collect();
        for here_elevation in 0..LOOKUP_TABLE_PRECISION {
            for here_humidity in 0..LOOKUP_TABLE_PRECISION {
                for here_temperature in 0..LOOKUP_TABLE_PRECISION {
                    let pos = [here_elevation as f32, here_humidity as f32, here_temperature as f32];
                    let Some((best, in_range)) = biome_rules::pick_biome(&rules, pos, 0) else {
                        panic!("Biome registry has no biomes - every biosphere must have at least one biome attached!");
                    };
                    if !in_range {
                        uncovered += 1;
                    }

                    self.lookup_table[flatten(
                        here_elevation,
                        here_humidity,
                        here_temperature,
                        LOOKUP_TABLE_PRECISION,
                        LOOKUP_TABLE_PRECISION,
                    )] = self.todo_biomes[best].2 as u8;
                }
            }
        }

        if uncovered > 0 {
            warn!(
                "{uncovered} biome parameter combinations of {} are outside every biome's range; they use the nearest biome instead.",
                self.unlocalized_name
            );
        }
    }

    /// How this biosphere picks its biomes and their trees, for [`biome_rules::rules_wgsl`].
    ///
    /// Biome indices match [`Self::biome_from_index`].
    pub fn biome_rules(&self, biomes: &Registry<Biome>) -> Vec<BiomeRule> {
        self.todo_biomes
            .iter()
            .map(|(ideal, range, idx)| {
                let mut rule = rule_for(*ideal, range);
                let biome = biomes.from_numeric_id(self.biomes[*idx]);
                rule.tree_density = biome.tree_density;
                rule.trees = TreeSpecies::ALL
                    .iter()
                    .filter_map(|species| Some((species.to_gpu(), biome.trees[species.index()].as_ref()?.weight)))
                    .collect();
                rule
            })
            .collect()
    }

    /// Links a biome with this biosphere: it generates within `range`, where its `params` are the
    /// nearest. Make sure this is only done before `GameState::PostLoading` ends, otherwise this will have no effect.
    pub fn register(&mut self, biome: &Biome, params: BiomeParameters, range: BiomeRange) {
        let idx = self.biomes.len();
        self.biomes.push(biome.id());
        self.todo_biomes.push((
            Vec3::new(params.ideal_elevation, params.ideal_humidity, params.ideal_temperature),
            range,
            idx,
        ));
    }

    /// Gets the ideal biome for the parmaters provided
    ///
    /// # Panics
    /// If the params values are outside the range of `[0.0, 100)`, if there was an error getting the RwLock, or if [`construct_lookup_table`] wasn't called yet (run before [`GameState::PostLoading`]` ends)
    ///
    /// `patch` is the rare patch the parameters are in (0 for none, see [`BiomeRange::rare_patch`]).
    pub fn ideal_biome_index_for(&self, params: BiomeParameters, patch: u8) -> usize {
        debug_assert!(
            params.ideal_elevation >= 0.0 && params.ideal_elevation <= 100.0,
            "Bad elevation: {}",
            params.ideal_elevation
        );
        debug_assert!(
            params.ideal_humidity >= 0.0 && params.ideal_humidity <= 100.0,
            "Bad humidity: {}",
            params.ideal_humidity
        );
        debug_assert!(
            params.ideal_temperature >= 0.0 && params.ideal_temperature <= 100.0,
            "Bad temperature: {}",
            params.ideal_temperature
        );

        let (e, h, t) = (
            params.ideal_elevation as usize,
            params.ideal_humidity as usize,
            params.ideal_temperature as usize,
        );

        if patch != 0 {
            // Rare biomes aren't in the table: there are few, so check them directly, the way
            // `biome_rules::pick_biome` does.
            let p = [e as f32, h as f32, t as f32];
            let rare = self
                .todo_biomes
                .iter()
                .filter(|(_, range, _)| range.rare_patch == patch && range.contains(p))
                .map(|(ideal, _, idx)| (Vec3::from_array(p).distance_squared(*ideal), *idx))
                .reduce(|best, next| if next.0 < best.0 { next } else { best });
            if let Some((_, idx)) = rare {
                return idx;
            }
        }

        self.lookup_table[flatten(e, h, t, LOOKUP_TABLE_PRECISION, LOOKUP_TABLE_PRECISION)] as usize
    }

    #[inline]
    /// Gets the biome from this index (relative to this registry). Call [`ideal_biome_index_for`] to get the best index for a biome.
    pub fn biome_from_index(&self, biome_idx: usize) -> u16 {
        self.biomes[biome_idx]
    }

    /// Gets the ideal biome for the parmaters provided
    ///
    /// # Panics
    /// If the params values are outside the range of `[0.0, 100)`, if there was an error getting the RwLock, or if [`construct_lookup_table`] wasn't called yet (run before [`GameState::PostLoading`]` ends)
    ///
    /// `patch` is the rare patch the parameters are in (0 for none, see [`BiomeRange::rare_patch`]).
    pub fn ideal_biome_for<'a>(&self, params: BiomeParameters, patch: u8, biome_registry: &'a Registry<Biome>) -> &'a Biome {
        let lookup_idx = self.ideal_biome_index_for(params, patch);

        biome_registry.from_numeric_id(self.biome_from_index(lookup_idx))
    }
}

/// The biome parameters and rare patch packed into `TerrainData::data` by `pack_biome_parameters`
/// (`generation_utils.wesl`): elevation, humidity and temperature in the low 7 bits of bytes 0, 1
/// and 2, and the rare patch in their top bits.
pub fn unpack_biome(data: u32) -> (BiomeParameters, u8) {
    let params = BiomeParameters {
        ideal_elevation: (data & 0x7F) as f32,
        ideal_humidity: ((data >> 8) & 0x7F) as f32,
        ideal_temperature: ((data >> 16) & 0x7F) as f32,
    };
    let patch = ((data >> 7) & 1) | ((data >> 14) & 2) | ((data >> 21) & 4);
    (params, patch as u8)
}

pub(super) fn register(app: &mut App) {
    create_registry::<Biome>(app, "cosmos:biome");
    sync_registry::<Biome>(app);
    create_registry::<BiosphereBiomesRegistry>(app, "cosmos:biosphere_biomes");
    sync_registry::<BiosphereBiomesRegistry>(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn biome(id: u16) -> Biome {
        let mut biome = Biome::new(format!("test:{id}"), BlockLayers::default());
        biome.set_numeric_id(id);
        biome
    }

    fn params(elevation: f32, humidity: f32, temperature: f32) -> BiomeParameters {
        BiomeParameters {
            ideal_elevation: elevation,
            ideal_humidity: humidity,
            ideal_temperature: temperature,
        }
    }

    fn biome_at(registry: &BiosphereBiomesRegistry, elevation: f32, humidity: f32, temperature: f32) -> u16 {
        registry.biome_from_index(registry.ideal_biome_index_for(params(elevation, humidity, temperature), 0))
    }

    #[test]
    fn decorations_split_the_chances_in_order() {
        let mut flower = Block::default();
        flower.set_numeric_id(7);
        let biome = biome(0)
            .with_decoration(Decoration::Plant(flower.clone()), 0.1)
            .with_decoration(Decoration::Ground(flower), 0.2);
        assert!(matches!(biome.decoration(0.05), Some(Decoration::Plant(_))));
        assert!(matches!(biome.decoration(0.25), Some(Decoration::Ground(_))));
        assert!(biome.decoration(0.3).is_none());
        assert!(Biome::new("test:bare", BlockLayers::default()).decoration(0.0).is_none());
    }

    #[test]
    fn species_numbers_round_trip() {
        for species in TreeSpecies::ALL {
            assert_eq!(TreeSpecies::from_gpu(species.to_gpu()), Some(species));
        }
        assert_eq!(TreeSpecies::from_gpu(0), None);
        assert_eq!(TreeSpecies::from_gpu(TreeSpecies::COUNT as u32 + 1), None);
        assert_eq!(TreeSpecies::Crystal.to_gpu(), 10);
    }

    #[test]
    fn biomes_never_generate_outside_their_range() {
        let mut registry = BiosphereBiomesRegistry::new("test:biosphere");
        registry.register(&biome(0), params(50.0, 50.0, 50.0), BiomeRange::ANY.elevation(0.0..60.0));
        registry.register(&biome(1), params(60.0, 50.0, 10.0), BiomeRange::ANY.elevation(60.0..101.0));
        registry.construct_lookup_table();

        // A cold lowland is nearest biome 1's ideal, but outside its range.
        assert_eq!(biome_at(&registry, 50.0, 50.0, 10.0), 0);
        // High ground is nearest biome 0's ideal, but outside its range.
        assert_eq!(biome_at(&registry, 60.0, 50.0, 50.0), 1);
        assert_eq!(biome_at(&registry, 59.0, 50.0, 10.0), 0);
    }

    #[test]
    fn overlapping_ranges_split_by_nearest_ideal() {
        let mut registry = BiosphereBiomesRegistry::new("test:biosphere");
        registry.register(&biome(0), params(70.0, 50.0, 60.0), BiomeRange::ANY);
        registry.register(&biome(1), params(70.0, 50.0, 0.0), BiomeRange::ANY.temperature(0.0..50.0));
        registry.construct_lookup_table();

        assert_eq!(biome_at(&registry, 70.0, 50.0, 29.0), 1);
        assert_eq!(biome_at(&registry, 70.0, 50.0, 31.0), 0);
        assert_eq!(biome_at(&registry, 70.0, 50.0, 80.0), 0);
    }

    #[test]
    fn rare_biomes_only_generate_in_their_patch() {
        let mut registry = BiosphereBiomesRegistry::new("test:biosphere");
        registry.register(&biome(0), params(50.0, 50.0, 50.0), BiomeRange::ANY);
        registry.register(
            &biome(1),
            params(50.0, 50.0, 50.0),
            BiomeRange::ANY.temperature(0.0..60.0).rare_patch(3),
        );
        registry.construct_lookup_table();

        let at =
            |temperature: f32, patch: u8| registry.biome_from_index(registry.ideal_biome_index_for(params(50.0, 50.0, temperature), patch));
        assert_eq!(at(40.0, 0), 0);
        assert_eq!(at(40.0, 2), 0);
        assert_eq!(at(40.0, 3), 1);
        assert_eq!(at(70.0, 3), 0);
    }

    #[test]
    fn unpacks_what_the_shaders_pack() {
        // pack_biome_parameters(temperature 99, humidity 12, elevation 100, patch 5).
        let data = (99 << 16) | (12 << 8) | 100 | (1 << 7) | (1 << 23) | (1 << 25);
        let (params, patch) = unpack_biome(data);
        assert_eq!(
            (params.ideal_elevation, params.ideal_humidity, params.ideal_temperature),
            (100.0, 12.0, 99.0)
        );
        assert_eq!(patch, 5);
    }

    #[test]
    fn gaps_between_ranges_use_the_nearest_biome() {
        let mut registry = BiosphereBiomesRegistry::new("test:biosphere");
        registry.register(&biome(0), params(20.0, 50.0, 50.0), BiomeRange::ANY.elevation(0.0..40.0));
        registry.register(&biome(1), params(80.0, 50.0, 50.0), BiomeRange::ANY.elevation(60.0..101.0));
        registry.construct_lookup_table();

        assert_eq!(biome_at(&registry, 45.0, 50.0, 50.0), 0);
        assert_eq!(biome_at(&registry, 55.0, 50.0, 50.0), 1);
    }
}
