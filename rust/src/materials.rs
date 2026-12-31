// SPDX-License-Identifier: GPL-3.0-or-later
//! Named block states and seeded Terrain.java material selection.
use crate::block_properties::{CustomMaterials, Properties};
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, Materials, Sample, TerrainPalette},
    perlin::PerlinNoise,
    random::Random,
    terrain::Terrain,
};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicI64, Ordering},
    Arc, Mutex,
};

const STONE_OFFSETS: [i64; 3] = [145827825, 59606124, 87772192];

/// Terrain.STONE_MIX is a Java enum instance. The RNG and its seed must
/// stay together when a region worker switches between dimension seeds.
/// Scope the shared state to one export so unrelated exports stay isolated.
pub(crate) struct TerrainState {
    pub(crate) definitions: CustomMaterials,
    stone_seed: AtomicI64,
    stone_rng: Mutex<Random>,
}

impl TerrainState {
    pub(crate) fn new(definitions: CustomMaterials) -> Self {
        Self {
            definitions,
            // Java initialises graniteNoise with seed zero.
            stone_seed: AtomicI64::new(-STONE_OFFSETS[0]),
            stone_rng: Mutex::new(Random::unseeded()),
        }
    }

    fn upper_stone(&self, seed: i64, z: i32) -> bool {
        // A seed change resets RANDOM even outside the transition band.
        // Skip locking for ordinary stone/deepslate at the current seed.
        if !(-4..0).contains(&z) && self.stone_seed.load(Ordering::Acquire) == seed {
            return z >= 0;
        }
        let mut random = self.stone_rng.lock().unwrap_or_else(|e| e.into_inner());
        if self.stone_seed.load(Ordering::Relaxed) != seed {
            *random = Random::new(seed);
            self.stone_seed.store(seed, Ordering::Release);
        }
        z >= 0 || (z >= -4 && z >= -random.bounded(5))
    }
}

#[derive(Clone)]
struct Variant {
    key: Box<str>,
    value: Option<Box<str>>,
    material: MaterialId,
}

#[derive(Clone)]
pub struct NamedPalette {
    // Material.withProperty caches each variant on the source material.
    // Keep IDs palette-local, including across worker and ceiling palettes.
    variants: Vec<Vec<Variant>>,
    pub(crate) terrain_state: Arc<TerrainState>,
    numbers: Option<Vec<Option<u16>>>,
    exact_ids: HashMap<u16, MaterialId>,
    identity_ids: HashMap<MaterialId, MaterialId>,
    storage: Vec<MaterialId>,
    mc_region: bool,
    raised: HashMap<MaterialId, MaterialId>,
    seed: i64,
    legacy_path: bool,
    states: Vec<String>,
    properties: Vec<Properties>,
    ids: HashMap<String, MaterialId>,
    basic: Materials,
    noise: HashMap<i64, PerlinNoise>,
    mesa: HashMap<i64, [&'static str; 64]>,
    // Material IDs are palette-local, indexed here by terrain ordinal. Fill
    // entries on first use to preserve the order of block state allocation.
    fixed_ids: Box<[[Option<MaterialId>; 2]; 256]>,
    stone_ids: [[Option<MaterialId>; 4]; 2],
    stone_fields: Option<Box<(i64, [PerlinNoise; 3])>>,
    custom: Vec<Option<Box<crate::mixed_material::MixedMaterial>>>,
}

const MESA: [&str; 8] = [
    "red_sand",
    "terracotta",
    "white_terracotta",
    "light_gray_terracotta",
    "yellow_terracotta",
    "orange_terracotta",
    "red_terracotta",
    "brown_terracotta",
];
const FLOWERS: [&str; 16] = [
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "dandelion",
    "poppy",
];

impl NamedPalette {
    fn mesa_layers(seed: i64) -> [&'static str; 64] {
        let mut rng = Random::new(seed);
        let mut mesa = ["terracotta"; 64];
        for _ in 0..32 {
            let i = rng.bounded(63) as usize;
            mesa[i..=i + 1].fill(MESA[rng.bounded(8) as usize]);
        }
        mesa
    }
    pub fn new(seed: i64) -> Self {
        Self::with_terrain(
            seed,
            Arc::new(TerrainState::new(CustomMaterials::default())),
        )
    }
    pub(crate) fn with_terrain(seed: i64, terrain_state: Arc<TerrainState>) -> Self {
        let states: Vec<_> = [
            "air",
            "bedrock",
            "water[level=0]",
            "lava[level=0]",
            "sugar_cane[age=0]",
        ]
        .map(str::to_owned)
        .into();
        let ids = states
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i as u16))
            .collect();
        Self {
            numbers: None,
            legacy_path: false,
            exact_ids: HashMap::new(),
            identity_ids: HashMap::new(),
            variants: Vec::new(),
            storage: (0..states.len()).map(|i| i as MaterialId).collect(),
            mc_region: false,
            raised: HashMap::new(),
            seed,
            properties: states
                .iter()
                .map(|s| terrain_state.definitions.resolve(s))
                .collect(),
            terrain_state,
            states,
            ids,
            basic: Materials {
                air: 0,
                bedrock: 1,
                water: 2,
                lava: 3,
                sugar_cane: 4,
            },
            noise: HashMap::new(),
            mesa: HashMap::new(),
            fixed_ids: Box::new([[None; 2]; 256]),
            stone_ids: [[None; 4]; 2],
            stone_fields: None,
            custom: Vec::new(),
        }
    }
    pub fn for_platform(version: i32) -> Self {
        let mut p = Self::new(0);
        p.set_platform(version);
        p
    }
    pub fn script_material(&mut self, state: &str, index: i32) -> Result<MaterialId> {
        if self.numbered() && (0..4096).contains(&index) {
            self.exact_number(index as u16)
        } else {
            self.intern(state)
        }
    }
    pub fn script_index(&self, id: MaterialId) -> i32 {
        self.numbers
            .as_ref()
            .and_then(|v| v[id as usize])
            .map_or(-1, i32::from)
    }
    pub(crate) fn set_platform(&mut self, version: i32) {
        // Terrain.GRASS_PATH changed its surface identity after JAVA_ANVIL_1_15.
        self.variants.clear();
        self.legacy_path = version <= 2230;
        if version > 1343 {
            return;
        }
        // Platform selection precedes project materials. The built-ins are
        // already the canonical states of their block and data pairs.
        self.mc_region = version == 0;
        self.numbers = Some(
            self.states
                .iter()
                .map(|state| crate::numbered::numeric(state))
                .collect(),
        );
    }
    /// MCRegionChunk and MC12AnvilChunk scan only the low block ID byte,
    /// ignoring metadata and Add. Named chunks compare against AIR itself.
    pub(crate) fn highest_non_air(&self, column: &[MaterialId]) -> Option<usize> {
        if let Some(numbers) = &self.numbers {
            column
                .iter()
                .rposition(|&id| numbers[id as usize].is_none_or(|n| (n >> 4) as u8 != 0))
        } else {
            // Compare a section at a time through the empty sky. The top
            // section and any partial section still use exact block indices.
            let air = self.basic.air;
            let mut rest = column;
            while let Some((last, lower)) = rest.split_last_chunk::<16>() {
                if *last != [air; 16] {
                    break;
                }
                rest = lower;
            }
            rest.iter().rposition(|&id| id != air)
        }
    }
    pub(crate) fn numbered(&self) -> bool {
        self.numbers.is_some()
    }
    pub(crate) fn numbers(&self) -> &[Option<u16>] {
        self.numbers.as_deref().expect("numbered platform")
    }
    // Flowing and stationary fluids share a named state but have distinct
    // legacy IDs. Keep both entries so properties and lighting still work.
    pub(crate) fn exact_number(&mut self, combined: u16) -> Result<MaterialId> {
        if let Some(&id) = self.exact_ids.get(&combined) {
            return Ok(id);
        }
        let state = legacy_state((combined >> 4).into(), (combined & 15).into());
        let mut id = self.intern(&state)?;
        let canonical = match &self.numbers {
            Some(numbers) => numbers[id as usize],
            None => crate::numbered::exact_identity(&state),
        };
        if canonical != Some(combined) {
            let base = id;
            id = self.states.len().try_into()?;
            self.states.push(self.states[base as usize].clone());
            self.properties.push(self.properties[base as usize]);
            if let Some(numbers) = &mut self.numbers {
                numbers.push(Some(combined));
                self.register_storage(id)?;
            } else {
                // WPObjectExporter compares Material instances before placement.
                // Named chunks only need the shared state after that comparison.
                self.storage.push(base);
            }
        }
        self.exact_ids.insert(combined, id);
        Ok(id)
    }
    pub(crate) fn legacy_material(&mut self, block: i64, data: i64) -> Result<MaterialId> {
        if self.numbered() {
            if !(0..4096).contains(&block) || !(0..16).contains(&data) {
                return Err(format!("invalid legacy block {block}:{data}").into());
            }
            self.exact_number(((block << 4) | data) as u16)
        } else {
            self.intern(&legacy_state(block, data))
        }
    }
    pub(crate) fn project_material(
        &mut self,
        s: &crate::object_stream::Stream,
        h: crate::object_stream::Handle,
    ) -> Result<MaterialId> {
        let (state, number) = s.material_key(h)?;
        if self.numbered() {
            if let Some(n) = number {
                return self.exact_number(n);
            }
        }
        self.by_identity(&state)
    }
    // Material.get(Identity) is distinct from indexing LEGACY_MATERIALS
    // directly, e.g. for oak leaves with and without the decay check bit.
    pub(crate) fn by_identity(&mut self, state: &str) -> Result<MaterialId> {
        if !self.numbered() {
            return self.intern(state);
        }
        if let Some(n) = crate::numbered::exact_identity(state) {
            return self.exact_number(n);
        }
        let base = self.intern(state)?;
        if let Some(&id) = self.identity_ids.get(&base) {
            return Ok(id);
        }
        // Partial matches retain their extra properties until the chunk
        // stores the number. A direct terrain constant can use a different
        // legacy number for the same text, so keep its palette entry intact.
        let number = crate::numbered::identity_number(state);
        let id = if self.numbers()[base as usize] == number {
            base
        } else {
            let id = self.states.len().try_into()?;
            self.states.push(self.state(base).to_owned());
            self.properties.push(self.properties(base));
            self.numbers.as_mut().unwrap().push(number);
            self.register_storage(id)?;
            id
        };
        self.identity_ids.insert(base, id);
        Ok(id)
    }
    // Region workers and inverted dimensions can allocate new palette
    // entries in different orders. Keep the state and its actual number
    // together, including property variants with no legacy encoding.
    pub(crate) fn translate_from(&mut self, from: &Self, id: MaterialId) -> Result<MaterialId> {
        let state = from.state(id);
        let base = self.intern(state)?;
        if !self.numbered() || !from.numbered() {
            return Ok(base);
        }
        let number = from.numbers()[id as usize];
        if self.numbers()[base as usize] == number {
            return Ok(base);
        }
        let resolved = self.by_identity(state)?;
        if self.numbers()[resolved as usize] == number {
            return Ok(resolved);
        }
        // A direct legacy lookup can differ from both the generator's
        // constant and the number selected by Material.get(Identity).
        let exact = self.exact_number(number.ok_or("inconsistent legacy material mapping")?)?;
        Ok(if from.stored(id) == id {
            self.stored(exact)
        } else {
            exact
        })
    }

    pub fn intern(&mut self, state: &str) -> Result<MaterialId> {
        let state = state.strip_prefix("minecraft:").unwrap_or(state);
        if let Some(id) = self.ids.get(state) {
            return Ok(*id);
        }
        let id = self.states.len().try_into()?;
        if let Some(numbers) = &mut self.numbers {
            numbers.push(crate::numbered::numeric(state));
        }
        self.properties
            .push(self.terrain_state.definitions.resolve(state));
        self.states.push(state.to_owned());
        self.ids.insert(state.to_owned(), id);
        self.register_storage(id)?;
        Ok(id)
    }
    // Numbered chunks reconstruct Material.get(blockType, data) on read.
    // Keep the original identities for object transforms and replacement
    // rules. Only the placed state loses non-encodable properties.
    fn register_storage(&mut self, id: MaterialId) -> Result<()> {
        self.storage.push(id);
        let Some(n) = self.numbers.as_ref().and_then(|ids| ids[id as usize]) else {
            return Ok(());
        };
        let encoded = if self.mc_region { n & 0xfff } else { n };
        let stored = if !self.mc_region && (1..16).contains(&encoded) {
            // MC12AnvilChunk reads block zero as AIR even with stray data.
            // Preserve the nibble for the writer and palette translation.
            let alias = self.states.len().try_into()?;
            self.states.push(self.state(self.basic.air).to_owned());
            self.properties.push(self.properties(self.basic.air));
            self.numbers.as_mut().unwrap().push(Some(encoded));
            self.storage.push(alias);
            alias
        } else if let Some(&stored) = self.exact_ids.get(&encoded) {
            stored
        } else {
            let state = legacy_state((encoded >> 4).into(), (encoded & 15).into());
            if n == encoded && self.state(id) == state.strip_prefix("minecraft:").unwrap_or(&state)
            {
                id
            } else {
                self.exact_number(encoded)?
            }
        };
        self.storage[id as usize] = stored;
        Ok(())
    }
    pub fn properties(&self, id: MaterialId) -> Properties {
        self.properties[id as usize]
    }
    pub(crate) fn state_count(&self) -> usize {
        self.states.len()
    }
    pub fn state(&self, id: MaterialId) -> &str {
        &self.states[id as usize]
    }
    pub fn name(&self, id: MaterialId) -> &str {
        self.state(id).split('[').next().unwrap()
    }
    fn set_custom(&mut self, terrain: Terrain, mix: crate::mixed_material::MixedMaterial) {
        let index = terrain.0 as usize;
        if index >= self.custom.len() {
            self.custom.resize_with(index + 1, || None);
        }
        self.custom[index] = Some(Box::new(mix));
    }
    /// GetTerrainOp reads a standalone, gzip-compressed MixedMaterial.
    /// Java scripts install it into a custom slot before painting the tiles.
    pub fn install_terrain(&mut self, slot: u8, input: impl std::io::Read) -> Result<Terrain> {
        let terrain = Terrain::from_enum_name(&format!("CUSTOM_{slot}"))
            .ok_or("invalid custom terrain slot")?;
        let stream = crate::object_stream::Stream::read_one(flate2::read::GzDecoder::new(input))?;
        let &root = stream.roots.first().ok_or("empty terrain file")?;
        if stream.class_name(root) != Some("org.pepsoft.worldpainter.MixedMaterial") {
            return Err("terrain file does not contain a MixedMaterial".into());
        }
        let material = crate::mixed_material::MixedMaterial::load(&stream, root, self.seed, self)?;
        self.set_custom(terrain, material);
        Ok(terrain)
    }

    /// Bind a project material to a specific Terrain slot. TileRenderer uses
    /// Terrain.setCustomMaterial, which may remap slots across projects.
    pub fn bind_custom(
        &mut self,
        terrain: Terrain,
        world: &crate::world_io::World2,
        h: crate::object_stream::Handle,
    ) -> Result<()> {
        let material = if world.stream.class_name(h) == Some("org.pepsoft.minecraft.Material") {
            // MixedMaterial.create(JAVA_ANVIL, material) wraps a single
            // block without a biome override.
            crate::mixed_material::MixedMaterial::simple(self.project_material(&world.stream, h)?)
        } else {
            crate::mixed_material::MixedMaterial::load(&world.stream, h, self.seed, self)?
        };
        self.set_custom(terrain, material);
        Ok(())
    }
    pub fn load_custom(&mut self, world: &crate::world_io::World2) -> Result<()> {
        for (terrain, h) in world.stream.custom_terrains(world.source) {
            self.bind_custom(terrain, world, h)?;
        }
        if !world.repaired_terrains.is_empty() {
            let magenta = self.legacy_material(35, 2)?;
            for &(_, terrain) in &world.repaired_terrains {
                self.set_custom(
                    terrain,
                    crate::mixed_material::MixedMaterial::simple(magenta),
                );
            }
        }
        Ok(())
    }
    fn field(&mut self, seed: i64, offset: i64) -> &PerlinNoise {
        self.noise
            .entry(seed.wrapping_add(offset))
            .or_insert_with_key(|&key| PerlinNoise::new(key))
    }
    fn stone(&mut self, seed: i64, x: i32, y: i32, z: i32) -> Result<MaterialId> {
        const STATES: [[&str; 4]; 2] = [
            [
                "tuff",
                "deepslate[axis=x]",
                "deepslate[axis=z]",
                "deepslate[axis=y]",
            ],
            ["granite", "diorite", "andesite", "stone"],
        ];
        // Always advance the shared transition RNG before choosing a variety.
        let band = usize::from(self.terrain_state.upper_stone(seed, z));
        let init = || STONE_OFFSETS.map(|offset| PerlinNoise::new(seed.wrapping_add(offset)));
        let (current, fields) = self
            .stone_fields
            .get_or_insert_with(|| Box::new((seed, init())))
            .as_mut();
        if *current != seed {
            *current = seed;
            *fields = init();
        }
        let variety = PerlinNoise::first_above(fields, x, y, z, 0.22964191);
        if let Some(id) = self.stone_ids[band][variety] {
            return Ok(id);
        }
        let id = self.intern(STATES[band][variety])?;
        self.stone_ids[band][variety] = Some(id);
        Ok(id)
    }
    fn mesa(&mut self, seed: i64, p: Sample) -> &'static str {
        let n = self.field(seed, 110335839);
        let field = |scale: f32| n.at_2d(p.x as f32 / scale, p.y as f32 / scale);
        let offset =
            field(524.309) * 4. + field(131.101) + field(65.537) + field(16.411) / 4. + 3.125;
        self.mesa
            .entry(seed)
            .or_insert_with(|| Self::mesa_layers(seed))
            [((p.z + offset * 8.) as i32).rem_euclid(64) as usize]
    }
    fn beaches(&mut self, seed: i64, x: i32, y: i32, z: i32) -> &'static str {
        if self.field(seed, 161603308).sample(x, y, z) >= 0.23568356 {
            return "clay";
        }
        let sand = self.field(seed, 26796036);
        let n = sand.scaled(x, y, z, 131.101, 16.411) + sand.sample(x, y, z) * 0.5;
        if n >= 0.036789298 * 1.5 {
            "sand"
        } else if -n >= 0.12137771 * 1.5 {
            "gravel"
        } else {
            "grass_block[snowy=false]"
        }
    }
    fn resources(&mut self, seed: i64, x: i32, y: i32, z: i32) -> &'static str {
        // Terrain.RESOURCES predates the independently paintable Resources layer.
        for (name, offset, max, threshold) in [
            ("coal_ore", 81779663, i32::MAX, 0.2963676),
            ("dirt", 193567846, i32::MAX, 0.2963676),
            ("gravel", 19951397, i32::MAX, 0.2963676),
            ("redstone_ore[lit=false]", 48636151, 16, 0.30928707),
            ("iron_ore", 171021655, 48, 0.31477928),
            ("water[level=0]", 42845153, i32::MAX, 0.3581543),
            (
                "lava[level=0]",
                62452072,
                80,
                0.3581543 + z.wrapping_mul(z) as f32 / 65536.,
            ),
            ("gold_ore", 148503743, 32, 0.3581543),
            ("lapis_ore", 174377337, 32, 0.3581543),
            ("diamond_ore", 14554756, 16, 0.3581543),
        ] {
            if z > max {
                continue;
            }
            let scale = if matches!(name, "dirt" | "gravel") {
                16.411
            } else {
                4.099
            };
            if self.field(seed, offset).scaled(x, y, z, scale, scale) >= threshold {
                return name;
            }
        }
        "stone"
    }
    /// Terrain.getSurfaceObject chooses a plant before Plant.realise draws
    /// its variant. Both the scripting API and the chunk factory use this
    /// selector so the random draws take place exactly once per object.
    pub fn select_surface(
        &mut self,
        terrain: Terrain,
        seed: i64,
        x: i32,
        y: i32,
        depth: i32,
        name_based: bool,
    ) -> Option<SurfaceObject> {
        use SurfaceObject::*;
        let plant = |name| Some(Plant(name, 1));
        let mut rng = Random::new(seed.wrapping_add(x as i64 * 65537 + y as i64 * 4099));
        match terrain {
            Terrain::DESERT | Terrain::RED_DESERT if depth <= 0 => {
                let (range, shrub_limit) = if terrain == Terrain::DESERT {
                    (1000, 6)
                } else {
                    (2000, 12)
                };
                let r = rng.bounded(range);
                if r < 3 {
                    return Some(Plant("cactus", r + 1));
                }
                if r < shrub_limit {
                    return plant("dead_bush");
                }
            }
            Terrain::MESA if depth <= 0 && rng.bounded(500) < 3 => return plant("dead_bush"),
            Terrain::NETHERLIKE if depth <= 0 && rng.bounded(150) == 0 => return Some(Fire),
            Terrain::SNOW if depth == 0 => return Some(Snow),
            Terrain::GRASS | Terrain::BEACHES => {
                if depth < 0
                    || (depth > 0 && !name_based)
                    || (terrain == Terrain::BEACHES && depth == 0)
                {
                    return None;
                }
                if terrain == Terrain::GRASS && rng.bounded(10) == 0 && depth == 0 {
                    if self.field(seed, 145351781).sample(x, y, 1) > 0.2927792
                        || self.field(seed, 28286488).sample(x, y, 1) > 0.2927792
                    {
                        // RandomField widens SMALL_BLOBS before division, unlike
                        // the surrounding Terrain noise calls which divide floats.
                        let scale = f64::from(16.411_f32);
                        let (fx, fy) = (f64::from(x) / scale, f64::from(y) / scale);
                        let mut flower = 0;
                        for j in 0..4 {
                            flower = flower * 2
                                + usize::from(
                                    self.field(seed, 65226710 + j).at_double(fx, fy, 0.) > 0.,
                                );
                        }
                        return plant(FLOWERS[flower]);
                    }
                    return None;
                }
                let amount = self.field(seed, 169191195).sample(x, y, 1)
                    + (rng.next(24) as f32 / 16777216. * 0.3 - 0.15);
                if amount <= 0.17834687 {
                    return None;
                }
                let tall = self.field(seed, 31695680).sample(x, y, 1) > 0.;
                if depth > 0 {
                    if tall && amount > 0.22391343 {
                        return Some(Plant("kelp", rng.bounded(depth.min(26)) + 1));
                    }
                    let pair = if tall {
                        rng.bounded(4) != 0
                    } else {
                        amount > 0.2927792
                    };
                    return plant(if pair && depth >= 2 {
                        "tall_seagrass"
                    } else {
                        "seagrass"
                    });
                }
                let fern = if tall {
                    rng.bounded(4) == 0
                } else {
                    amount > 0.2927792
                };
                return plant(match (tall && amount > 0.22391343, fern) {
                    (true, true) => "large_fern",
                    (true, false) => "tall_grass",
                    (false, true) => "fern",
                    _ => "grass",
                });
            }
            _ => (),
        }
        None
    }
}

#[derive(Clone, Copy)]
pub enum SurfaceObject {
    Plant(&'static str, i32),
    Snow,
    Fire,
}

impl NamedPalette {
    fn fixed_layer(&mut self, terrain: Terrain, depth: usize) -> Result<Option<MaterialId>> {
        let index = terrain.0 as usize;
        if let Some(id) = self.fixed_ids[index][depth] {
            return Ok(Some(id));
        }
        let Some(layers) = terrain.fixed_layers() else {
            return Ok(None);
        };
        let id = self.intern(layers[depth])?;
        self.fixed_ids[index][depth] = Some(id);
        Ok(Some(id))
    }

    fn sample_terrain(&mut self, seed: i64, p: Sample, integer: Option<i32>) -> Result<MaterialId> {
        let (x, y) = (p.x, p.y);
        let z = integer.unwrap_or_else(|| crate::tile::round_height(p.z));
        if let Some(Some(mix)) = self.custom.get_mut(p.terrain.0 as usize) {
            let above = match integer {
                Some(level) => level.wrapping_sub(p.surface) > 0,
                None => p.z - p.surface as f32 >= 0.5,
            };
            return Ok(if above {
                self.basic.air
            } else {
                mix.sample_at_seed(seed, x, y, p.z)
            });
        }
        // Java dispatches to overrides before applying the base terrain's
        // height check. ROCK repeats that check, SNOW deliberately omits it.
        let dz = z.wrapping_sub(p.surface);
        let state = match p.terrain {
            Terrain::ROCK if dz > 0 => return Ok(self.basic.air),
            Terrain::ROCK | Terrain::SNOW => {
                if self.field(seed, 188434540).scaled(x, y, z, 4.099, 4.099) > 0. {
                    "stone"
                } else {
                    "cobblestone"
                }
            }
            Terrain::STONE_MIX => return self.stone(seed, x, y, z),
            Terrain::BEACHES | Terrain::BARE_BEACHES => self.beaches(seed, x, y, z),
            Terrain::MESA => self.mesa(seed, p),
            // Unlike flood water and the WATER/LAVA terrains, the older
            // Terrain.RESOURCES and NETHERLIKE fields return the active IDs.
            Terrain::RESOURCES => match self.resources(seed, x, y, z) {
                "water[level=0]" => return self.legacy_material(8, 0),
                "lava[level=0]" => return self.legacy_material(10, 0),
                state => state,
            },
            Terrain::NETHERLIKE => {
                if f64::from(self.field(seed, 57861047).sample(x, y, z)) > 0.4 {
                    "glowstone"
                } else if f64::from(self.field(seed, 81867522).sample(x, y, z)) > 0.4 {
                    "soul_sand"
                } else if f64::from(self.field(seed, 189831882).sample(x, y, z)) > 0.4 {
                    return self.legacy_material(10, 0);
                } else {
                    "netherrack"
                }
            }
            Terrain::GRASS_PATH if dz != 0 => "grass_block[snowy=false]",
            _ if dz > 0 => return Ok(self.basic.air),
            Terrain::GRASS_PATH if self.legacy_path => "grass_path",
            Terrain::GRASS_PATH => "dirt_path",
            terrain => {
                return self
                    .fixed_layer(terrain, usize::from(dz < 0))?
                    .ok_or_else(|| format!("Unconfigured terrain ordinal {}", terrain.0).into());
            }
        };
        self.intern(state)
    }
}

impl TerrainPalette for NamedPalette {
    fn fixed_subsurface(&mut self, terrain: Terrain) -> Result<Option<MaterialId>> {
        if self
            .custom
            .get(terrain.0 as usize)
            .is_some_and(Option::is_some)
        {
            return Ok(None);
        }
        self.fixed_layer(terrain, 1)
    }

    fn stored(&self, id: MaterialId) -> MaterialId {
        self.storage[id as usize]
    }
    fn cover_layers(&mut self, id: MaterialId, layers: u8) -> Result<MaterialId> {
        if self.numbered() {
            // GroundCoverLayerExporter replaces the entire legacy data nibble.
            let combined = self.numbers()[id as usize].ok_or_else(|| {
                format!(
                    "missing legacy block ID for smooth cover {}",
                    self.state(id)
                )
            })?;
            self.exact_number((combined & !15) | u16::from(layers - 1))
        } else {
            self.with_property(id, "layers", &layers.to_string())
        }
    }
    fn properties(&self, id: MaterialId) -> Properties {
        NamedPalette::properties(self, id)
    }
    fn with_property(&mut self, id: MaterialId, key: &str, value: &str) -> Result<MaterialId> {
        NamedPalette::with_property(self, id, key, value)
    }
    fn materials(&self) -> Materials {
        self.basic
    }
    fn pattern_height(&self, t: Terrain) -> Option<i32> {
        self.custom.get(t.0 as usize)?.as_ref()?.pattern_height()
    }
    fn material(&mut self, p: Sample) -> Result<MaterialId> {
        self.material_at_seed(self.seed, p)
    }
    /// Terrain.getMaterial(..., int z, int height) compares Java ints before
    /// converting the height to float for noise, even beyond 2^24 blocks.
    fn material_at_integer(
        &mut self,
        seed: i64,
        terrain: Terrain,
        x: i32,
        y: i32,
        z: i32,
        surface: i32,
    ) -> Result<MaterialId> {
        self.sample_terrain(
            seed,
            Sample {
                terrain,
                x,
                y,
                z: z as f32,
                surface,
            },
            Some(z),
        )
    }

    fn material_at_seed(&mut self, seed: i64, p: Sample) -> Result<MaterialId> {
        self.sample_terrain(seed, p, None)
    }
    fn solid(&self, id: MaterialId) -> bool {
        !self.properties(id).very_insubstantial
    }
    fn double_slab(&mut self, id: MaterialId) -> Result<MaterialId> {
        if let Some(&result) = self.raised.get(&id) {
            return Ok(result);
        }
        // WorldPainterChunkFactory.applyTopLayer uses Material.get(blockType - 1,
        // material.data). The upper-half bit matters, e.g. 44:8 becomes smooth stone.
        let number = match &self.numbers {
            Some(ids) => ids[id as usize],
            None => crate::numbered::numeric(self.state(id)),
        };
        let result = match number {
            Some(n) if matches!(n >> 4, 44 | 126 | 182) => {
                self.legacy_material(i64::from(n >> 4) - 1, i64::from(n & 15))?
            }
            _ => id,
        };
        self.raised.insert(id, result);
        Ok(result)
    }
    fn supports_cane(&self, id: MaterialId) -> bool {
        // WorldPainterChunkFactory checks blockType, including the coarse
        // dirt and podzol variants of block 3 and both colours of sand.
        let number = match &self.numbers {
            Some(ids) => ids[id as usize],
            None => crate::numbered::numeric(self.state(id)),
        };
        number.is_some_and(|n| matches!(n >> 4, 2 | 3 | 12 | 83))
    }
    fn surface_object(&mut self, p: Sample, depth: i32) -> Result<Vec<Option<MaterialId>>> {
        self.surface_object_at_seed(self.seed, p, depth)
    }
    fn surface_object_at_seed(
        &mut self,
        seed: i64,
        p: Sample,
        depth: i32,
    ) -> Result<Vec<Option<MaterialId>>> {
        match self.select_surface(p.terrain, seed, p.x, p.y, depth, !self.numbered()) {
            Some(SurfaceObject::Plant(name, growth)) => crate::plants::surface(self, name, growth),
            Some(SurfaceObject::Fire) => Ok(vec![Some(self.legacy_material(51, 0)?)]),
            Some(SurfaceObject::Snow) => Ok(vec![Some(self.legacy_material(78, 0)?)]),
            None => Ok(vec![]),
        }
    }
}

/// Resolve the block identity stored in Material, including older block ID/data pairs.
impl crate::object_stream::Stream {
    pub fn material_state(&self, material: crate::object_stream::Handle) -> Result<String> {
        Ok(self.material_key(material)?.0)
    }
    // Material.equals compares both the named identity and the legacy pair.
    // Preserve explicit pre-Identity numbers even for duplicate named states.
    pub(crate) fn material_key(
        &self,
        material: crate::object_stream::Handle,
    ) -> Result<(String, Option<u16>)> {
        let identity = self.reference(material, "identity");
        if let Some(name) = self.string_field(identity, "name") {
            let mut properties = Vec::new();
            for (key, value) in self.entries(self.reference(identity, "properties"))? {
                let key = self.text(key).ok_or("missing material property name")?;
                let value = self.text(value).ok_or("missing material property value")?;
                properties.push(format!("{key}={value}"));
            }
            let state = named_state(name, properties);
            let number = crate::numbered::exact_identity(&state);
            return Ok((state, number));
        }
        let block = self
            .number(material, "blockType")
            .ok_or("material has no identity or legacy ID")?;
        let data = self.number(material, "data").unwrap_or(0);
        if block < 0 || !(0..16).contains(&data) {
            return Err(format!("invalid legacy block {block}:{data}").into());
        }
        Ok((
            legacy_state(block, data),
            (block < 4096).then(|| (block * 16 + data) as u16),
        ))
    }
}

pub(crate) fn named_state(name: &str, mut properties: Vec<String>) -> String {
    if properties.is_empty() {
        return name.to_owned();
    }
    properties.sort_unstable();
    format!("{name}[{}]", properties.join(","))
}

pub fn legacy_state(block: i64, data: i64) -> String {
    crate::numbered::legacy_name(block, data)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("legacy:block_{block}[data_value={data}]"))
}

impl NamedPalette {
    pub fn with_property(&mut self, id: MaterialId, key: &str, value: &str) -> Result<MaterialId> {
        self.edit_property(id, key, Some(value))
    }
    pub(crate) fn without_property(&mut self, id: MaterialId, key: &str) -> Result<MaterialId> {
        self.edit_property(id, key, None)
    }
    fn edit_property(
        &mut self,
        id: MaterialId,
        key: &str,
        value: Option<&str>,
    ) -> Result<MaterialId> {
        if let Some(variants) = self.variants.get(id as usize) {
            if let Some(hit) = variants
                .iter()
                .find(|v| v.key.as_ref() == key && v.value.as_deref() == value)
            {
                return Ok(hit.material);
            }
        }
        let (name, props) = self
            .state(id)
            .split_once('[')
            .unwrap_or((self.state(id), ""));
        let mut fields: Vec<_> = props
            .trim_end_matches(']')
            .split(',')
            .filter(|v| !v.is_empty() && v.split('=').next() != Some(key))
            .map(str::to_owned)
            .collect();
        if let Some(value) = value {
            fields.push(format!("{key}={value}"));
        }
        let state = named_state(name, fields);
        // Even an unchanged property must resolve through Material.get:
        // several numeric block/data combinations can share a named state.
        let material = self.by_identity(&state)?;
        if self.variants.len() <= id as usize {
            self.variants.resize_with(id as usize + 1, Vec::new);
        }
        self.variants[id as usize].push(Variant {
            key: key.into(),
            value: value.map(Into::into),
            material,
        });
        Ok(material)
    }
}
