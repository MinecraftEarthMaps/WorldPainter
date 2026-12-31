// SPDX-License-Identifier: GPL-3.0-or-later
//! TreesExporter and the built-in TreeType renderers. Horizontal coordinates
//! follow WorldPainter (x,y), with height on z.
use crate::{
    anvil::Result,
    block_properties::Properties,
    chunk_factory::{MaterialId, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    perlin::{level_for_promillage, PerlinNoise},
    random::Random,
    tile::{Layer, DECIDUOUS, GARDEN_CATEGORY, JUNGLE, PINE, SWAMP},
};
pub type Pos = (i32, i32, i32);
const DIR: [(i32, i32, &str); 4] = [
    (0, -1, "north"),
    (1, 0, "east"),
    (0, 1, "south"),
    (-1, 0, "west"),
];

#[derive(Clone)]
pub struct TreesExporter {
    layer: Layer,
    priority: i32,
    hash: i64,
    minimum: i32,
    chance: i32,
    depth: i32,
    cap: i32,
    incidence: i32,
    threshold: f32,
}
pub(crate) struct TreeDefaults {
    pub chance: i32,
    pub incidence: i32,
    pub depth: i32,
    pub cap: i32,
    pub threshold: f32,
}
impl TreeDefaults {
    pub fn new(layer: Layer) -> Self {
        let swamp = layer == SWAMP;
        Self {
            chance: if swamp {
                7680
            } else if layer == JUNGLE {
                640
            } else {
                1280
            },
            incidence: if swamp { 10 } else { 25 },
            depth: i32::from(swamp),
            cap: if layer == JUNGLE { 9 } else { i32::MAX },
            threshold: level_for_promillage(if swamp { 200. } else { 10. }),
        }
    }
}
pub trait TreeTerrain {
    fn minimum(&self) -> i32;
    fn maximum(&self) -> i32;
    fn height(&self, x: i32, y: i32) -> Result<i32>;
    fn occupied(&self, x: i32, y: i32) -> Result<bool>;
}
struct NativeTerrain<'a>(&'a dyn crate::dimension::FeatureDimension);
impl TreeTerrain for NativeTerrain<'_> {
    fn minimum(&self) -> i32 {
        self.0.base().build_limits().0
    }
    fn maximum(&self) -> i32 {
        self.0.base().build_limits().1
    }
    fn height(&self, x: i32, y: i32) -> Result<i32> {
        Ok(self.0.int_height_at(x, y).unwrap_or(i32::MIN))
    }
    fn occupied(&self, x: i32, y: i32) -> Result<bool> {
        Ok(self.0.base().value(GARDEN_CATEGORY, x, y) != 0)
    }
}
impl TreesExporter {
    pub fn load(
        s: &Stream,
        h: Handle,
        d: &Dimension,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        Self::load_in(s, h, d, crate::world_export::LayerScope::Main)
    }
    pub(crate) fn load_in(
        s: &Stream,
        h: Handle,
        d: &Dimension,
        scope: crate::world_export::LayerScope,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        let settings = s.entries(s.reference(h, "layerSettings"))?;
        let mut result: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
        for (layer, class, id, priority) in [
            (DECIDUOUS, "DeciduousForest", "Deciduous", 40),
            (PINE, "PineForest", "Pine", 41),
            (SWAMP, "SwampLand", "Swamp", 42),
            (JUNGLE, "Jungle", "Jungle", 43),
        ] {
            let setting = settings
                .iter()
                .find(|(k, _)| s.class_name(*k).and_then(|v| v.rsplit('.').next()) == Some(class))
                .map(|&(_, v)| v)
                .unwrap_or_default();
            let minimum = s.int(setting, "minimumLevel", 0);
            if minimum == 0 && !d.has_layer(layer) {
                continue;
            }
            for _ in 0..scope.feature_count(d, layer, minimum > 0) {
                result.push(Box::new(Self::read(
                    s, setting, layer, id, priority, minimum,
                )?));
            }
        }
        Ok(result)
    }
    pub(crate) fn read(
        s: &Stream,
        setting: Handle,
        layer: Layer,
        id: &str,
        priority: i32,
        minimum: i32,
    ) -> Result<Self> {
        let defaults = TreeDefaults::new(layer);
        // TreeLayerSettings.readObject migrates all fields except minimumLevel
        // together when loading an older project without treeChance.
        let setting = if s.int(setting, "treeChance", 0) == 0 {
            Handle::default()
        } else {
            setting
        };
        let chance = s.int(setting, "treeChance", defaults.chance);
        let incidence = s.int(setting, "mushroomIncidence", defaults.incidence);
        if chance <= 0 || incidence <= 0 || !(0..=15).contains(&minimum) {
            return Err(format!("invalid {id} settings").into());
        }
        let hash = id
            .encode_utf16()
            .fold(0i32, |v, c| v.wrapping_mul(31).wrapping_add(c as i32)) as i64;
        Ok(Self {
            layer,
            priority,
            hash,
            minimum,
            chance,
            incidence,
            depth: s.int(setting, "maxWaterDepth", defaults.depth),
            cap: s.int(setting, "layerStrengthCap", defaults.cap),
            threshold: s.real(setting, "mushroomChance", defaults.threshold as f64) as f32,
        })
    }
    pub(crate) fn incidental(
        &self,
        d: &dyn crate::dimension::FeatureDimension,
        region: &mut Region,
        palette: &mut NamedPalette,
        [x, y, z]: [i32; 3],
        intensity: i32,
    ) -> Result<()> {
        let (min, max) = d.base().build_limits();
        let mut w = World {
            region,
            palette,
            min,
            max,
            dimension_max: max,
            floor: min + i32::from(!d.base().bottomless),
        };
        self.apply_at(
            &mut w,
            &NativeTerrain(d),
            d.base().seed(),
            [x, y, z],
            intensity,
            || Ok(d.water_at(x, y).unwrap_or(i32::MIN)),
        )
    }

    pub fn configured(
        layer: Layer,
        hash: i32,
        minimum: i32,
        chance: i32,
        depth: i32,
        cap: i32,
        incidence: i32,
        threshold: f32,
    ) -> Result<Self> {
        if chance <= 0 || incidence <= 0 {
            return Err("tree and mushroom random bounds must be positive".into());
        }
        Ok(Self {
            layer,
            hash: hash as i64,
            priority: 0,
            minimum,
            chance,
            depth,
            cap,
            incidence,
            threshold,
        })
    }

    pub fn apply_at(
        &self,
        w: &mut World<impl TreeBlocks>,
        d: &impl TreeTerrain,
        seed: i64,
        [x, y, z]: [i32; 3],
        intensity: i32,
        water: impl FnOnce() -> Result<i32>,
    ) -> Result<()> {
        let seed = seed.wrapping_add(x as i64 * 65537 + y as i64 * 4099 + z as i64 + self.hash);
        let mut rng = Random::new(seed);
        let strength = intensity.wrapping_mul(15) / 100;
        let h = z.wrapping_sub(1);
        if strength > 0
            && rng.bounded(self.chance) <= strength.min(self.cap).wrapping_pow(2)
            && water()?.wrapping_sub(h) <= self.depth
            && self.room(w, d, (x, y, h))?
        {
            self.plant(
                w,
                (x, y, h),
                strength,
                rng,
                &PerlinNoise::new(seed.wrapping_add(61380672)),
            )?;
        }
        Ok(())
    }

    /// The script API accepts unaligned rectangles. Start the full 16x16
    /// scan at the supplied origin, but derive the seed from its chunk.
    pub fn chunk(
        &self,
        w: &mut World<impl TreeBlocks>,
        d: &impl TreeTerrain,
        seed: i64,
        [left, top]: [i32; 2],
        pads: bool,
        height: impl Fn(i32, i32) -> Result<i32>,
        value: impl Fn(i32, i32) -> Result<i32>,
        water: impl Fn(i32, i32) -> Result<i32>,
    ) -> Result<()> {
        let seed = seed
            .wrapping_add(i64::from(left >> 4) * 65537 + i64::from(top >> 4) * 4099 + self.hash);
        let mut rng = Random::new(seed.wrapping_add(i64::from(pads)));
        let mut noise = None;
        let max_z = d.maximum() - 1;
        for x in left..left.wrapping_add(16) {
            for y in top..top.wrapping_add(16) {
                let z = height(x, y)?;
                if z == i32::MIN {
                    continue;
                }
                if pads {
                    let level = water(x, y)?;
                    if level <= z || level >= max_z {
                        continue;
                    }
                    let strength = self.minimum.max(value(x, y)?);
                    if strength > 0 && rng.bounded(3840) <= strength.wrapping_pow(2) {
                        let id = w.id((x, y, level))?;
                        if w.palette.name(id) == "water" && w.props((x, y, level + 1))?.empty {
                            w.place((x, y, level + 1), "lily_pad")?;
                        }
                    }
                } else if z < max_z {
                    let strength = self.minimum.max(value(x, y)?);
                    if strength > 0
                        && rng.bounded(self.chance) <= strength.min(self.cap).wrapping_pow(2)
                        && water(x, y)?.wrapping_sub(z) <= self.depth
                        && self.room(w, d, (x, y, z))?
                    {
                        self.plant(
                            w,
                            (x, y, z),
                            strength,
                            Random::new(seed.wrapping_add(x as i64 * 65537 + y as i64)),
                            noise.get_or_insert_with(|| {
                                PerlinNoise::new(seed.wrapping_add(61380672))
                            }),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
    fn room(
        &self,
        w: &mut World<impl TreeBlocks>,
        d: &impl TreeTerrain,
        (x, y, z): Pos,
    ) -> Result<bool> {
        let below = w.id((x, y, z))?;
        let above = w.id((x, y, z + 1))?;
        if w.palette.properties(below).empty
            || w.palette.name(below) == "water"
            || w.palette.name(above) == "lava"
            || !w.palette.properties(above).very_insubstantial
        {
            return Ok(false);
        }
        for u in x - 1..=x + 1 {
            for v in y - 1..=y + 1 {
                let h = d.height(u, v)?;
                if h < d.minimum()
                    || h >= d.maximum() - 1
                    || w.props((u, v, h + 1))?.sustains_leaves
                    || d.occupied(u, v)?
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    fn plant(
        &self,
        w: &mut World<impl TreeBlocks>,
        p: Pos,
        strength: i32,
        mut rng: Random,
        noise: &PerlinNoise,
    ) -> Result<()> {
        let kind = match self.layer {
            PINE => Kind::Pine,
            SWAMP => Kind::Swamp,
            JUNGLE => match rng.bounded(20) {
                0 => Kind::Oak,
                1..=9 => Kind::Jungle,
                _ => Kind::Bush,
            },
            _ => {
                if rng.bounded(10) == 0 {
                    Kind::Birch
                } else {
                    Kind::Oak
                }
            }
        };
        let tree = Tree::new(kind, w.palette)?;
        tree.render(w, p, strength, &mut rng)?;
        let (x, y, z) = p;
        if z > w.max - 2 {
            return Ok(());
        }
        let r = (((2 + strength / 3).min(5) + rng.bounded(3)) / 2).min(3);
        for u in x - r..=x + r {
            for v in y - r..=y + r {
                if (u, v) == (x, y)
                    || rng.bounded(self.incidence) != 0
                    || w.props((u, v, z))?.empty
                    || !w.props((u, v, z + 1))?.empty
                {
                    continue;
                }
                let chance = noise.sample(u, v, z);
                let name = if chance > self.threshold {
                    "brown_mushroom"
                } else if chance < -self.threshold {
                    "red_mushroom"
                } else {
                    continue;
                };
                w.place((u, v, z + 1), name)?;
            }
        }
        Ok(())
    }
}
impl SecondPassLayerExporter for TreesExporter {
    fn timing_layer(&self) -> Option<crate::tile::Layer> {
        Some(self.layer)
    }
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        (self.minimum == 0).then_some(self.layer)
    }
    fn priority(&self) -> i32 {
        self.priority
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        region: &mut Region,
        palette: &mut NamedPalette,
    ) -> Result<()> {
        let (min, max) = d.build_limits();
        let mut w = World {
            region,
            palette,
            min,
            max,
            dimension_max: max,
            floor: min + i32::from(!d.bottomless),
        };
        let chunks: Vec<_> = w.region.chunks.keys().copied().collect();
        // SwampLandExporter runs the lily pad pass after every tree has been rendered.
        for pads in [false, true] {
            if pads && self.layer != SWAMP {
                break;
            }
            for &(cx, cy) in &chunks {
                let Some(tile) = d.tile(cx >> 3, cy >> 3) else {
                    continue;
                };
                let read = tile.layer_reader(self.layer);
                if self.minimum == 0 && read.is_none() {
                    continue;
                }
                let local = |n: i32| (n & 127) as usize;
                self.chunk(
                    &mut w,
                    &NativeTerrain(d),
                    d.seed(),
                    [cx * 16, cy * 16],
                    pads,
                    |x, y| Ok(tile.int_height(local(x), local(y))),
                    |x, y| {
                        Ok(read
                            .as_ref()
                            .map_or(self.layer.default, |value| value(local(x), local(y)))
                            as i32)
                    },
                    |x, y| Ok(tile.water_level(local(x), local(y))),
                )?;
            }
        }
        Ok(())
    }
}
/// The same renderers target native regions and script-supplied MinecraftWorlds.
pub trait TreeBlocks {
    fn read(&mut self, pos: Pos, palette: &mut NamedPalette) -> Result<MaterialId>;
    fn write(&mut self, pos: Pos, id: MaterialId, palette: &NamedPalette) -> Result<()>;
}

impl TreeBlocks for Region {
    fn read(&mut self, (x, y, z): Pos, p: &mut NamedPalette) -> Result<MaterialId> {
        Ok(self.block(x, y, z).unwrap_or(p.materials().air))
    }
    fn write(&mut self, (x, y, z): Pos, id: MaterialId, _: &NamedPalette) -> Result<()> {
        self.set_block(x, y, z, id);
        Ok(())
    }
}

pub struct World<'a, W: TreeBlocks> {
    pub region: &'a mut W,
    pub palette: &'a mut NamedPalette,
    pub min: i32,
    pub max: i32,
    pub floor: i32,
    pub dimension_max: i32,
}
impl<W: TreeBlocks> World<'_, W> {
    fn id(&mut self, p: Pos) -> Result<MaterialId> {
        self.region.read(p, self.palette)
    }
    fn props(&mut self, p: Pos) -> Result<Properties> {
        let id = self.id(p)?;
        Ok(self.palette.properties(id))
    }
    fn free(&mut self, p: Pos) -> Result<bool> {
        let m = self.props(p)?;
        Ok(m.air || m.insubstantial)
    }
    fn set(&mut self, x: i32, y: i32, z: i32, id: MaterialId) -> Result<()> {
        self.region.write((x, y, z), id, self.palette)
    }
    fn place(&mut self, (x, y, z): Pos, state: &str) -> Result<()> {
        let id = self.palette.intern(state)?;
        self.set(x, y, z, self.palette.stored(id))
    }
    fn mushroom(&mut self, p: Pos, rng: &mut Random) -> Result<()> {
        self.place(
            p,
            if rng.next(1) != 0 {
                "red_mushroom"
            } else {
                "brown_mushroom"
            },
        )
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Oak,
    Birch,
    Pine,
    Swamp,
    Jungle,
    Bush,
}
pub struct Tree {
    kind: Kind,
    log: MaterialId,
    cap: MaterialId,
    leaves: MaterialId,
}
impl Tree {
    pub fn new(kind: Kind, p: &mut NamedPalette) -> Result<Self> {
        let wood = match kind {
            Kind::Pine => "spruce",
            Kind::Jungle => "jungle",
            Kind::Birch => "birch",
            _ => "oak",
        };
        let mut placed = |suffix: &str| -> Result<MaterialId> {
            let id = p.intern(&format!("{wood}_{suffix}"))?;
            Ok(p.stored(id))
        };
        Ok(Self {
            kind,
            log: placed("log[axis=y]")?,
            cap: placed("wood[axis=y]")?,
            leaves: placed("leaves[persistent=false]")?,
        })
    }
    pub fn render(
        &self,
        w: &mut World<impl TreeBlocks>,
        p: Pos,
        strength: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let (x, y, z) = p;
        if self.kind == Kind::Jungle && strength <= 0 {
            return Err("bound must be positive".into());
        }
        let size = match self.kind {
            Kind::Bush => {
                w.set(x, y, z + 1, self.log)?;
                let r = if strength < 2 {
                    2
                } else {
                    2 + rng.bounded(strength.min(6) / 2)
                };
                for dz in -r..=r {
                    if z + dz < w.floor || z + dz >= w.dimension_max {
                        break;
                    }
                    self.ring(
                        w,
                        (x, y, z + dz),
                        r,
                        (4 - (dz - 1).abs()).min(r),
                        dz - 1,
                        true,
                        rng,
                    )?;
                }
                return Ok(());
            }
            Kind::Jungle => (rng.bounded(strength) as f64
                + rng.fraction().powi(4) * strength as f64 * 3.)
                .round() as i32,
            Kind::Pine => (5 + strength / 2).min(7) + rng.bounded(3),
            _ => (2 + strength / 3).min(5) + rng.bounded(3),
        };
        if z + size >= w.max {
            return Ok(());
        }
        let (lo, hi) = if size < 12 {
            (0, 0)
        } else if size < 32 {
            (0, 1)
        } else {
            (-1, 2)
        };
        for dx in lo..=hi {
            for dy in lo..=hi {
                if lo < 0 && (dx == lo || dx == hi) && (dy == lo || dy == hi) {
                    continue;
                }
                if size >= 12 {
                    w.place((x + dx, y + dy, z), "dirt")?;
                }
                for dz in 1..size {
                    w.set(x + dx, y + dy, z + dz, self.log)?;
                }
                w.set(x + dx, y + dy, z + size, self.cap)?;
            }
        }
        if self.kind == Kind::Jungle {
            return self.jungle(w, p, size, rng);
        }
        if self.kind == Kind::Pine {
            let top = (size + 5).min(size * 25 / 16) - rng.bounded(2);
            let start = (size / 2 + 1).min(4 + rng.bounded(3));
            for dz in start..=top.min(w.max - 1 - z) {
                let r = (top - dz + 1) * 4 / 10;
                self.ring(
                    w,
                    (x, y, z + dz),
                    r,
                    (4 - dz + size).min(r),
                    0,
                    dz > size,
                    rng,
                )?;
            }
        } else {
            let r = (size / 2 + 1).clamp(1, 4);
            for dz in 0..=(size + r).min(w.max - 1 - z) {
                self.ring(
                    w,
                    (x, y, z + dz),
                    r,
                    (4 - (dz - size).abs()).min(r),
                    dz - size - 1,
                    dz > size,
                    rng,
                )?;
            }
            if self.kind == Kind::Swamp {
                self.vines(w, p, size, rng)?;
            }
        }
        Ok(())
    }
    pub fn set_leaves(&mut self, leaves: MaterialId) {
        self.leaves = leaves
    }
    fn ring(
        &self,
        w: &mut World<impl TreeBlocks>,
        (x, y, z): Pos,
        r: i32,
        limit: i32,
        vertical: i32,
        centre: bool,
        rng: &mut Random,
    ) -> Result<()> {
        let jungle = self.kind == Kind::Jungle;
        let mut leaf = |u: i32, v: i32, distance: f32, rng: &mut Random| -> Result<()> {
            if !w.props((u, v, z))?.empty {
                return Ok(());
            }
            let allowed = if jungle {
                distance <= r as f32
            } else {
                1.5 + if r > 0 { rng.bounded(r) as f32 } else { 0. } >= distance
            };
            if allowed {
                w.set(u, v, z, self.leaves)?;
            }
            Ok(())
        };
        if centre {
            leaf(x, y, vertical.abs() as f32, rng)?;
        }
        for d in 1..=limit {
            for i in 0..d {
                let a = d - i;
                let distance = ((a * a + i * i + vertical * vertical) as f32).sqrt();
                for (dx, dy) in [(-a, -i), (i, -a), (a, i), (-i, a)] {
                    let distance = if jungle {
                        distance.round() + rng.bounded(2) as f32
                    } else {
                        distance
                    };
                    leaf(x + dx, y + dy, distance, rng)?;
                }
            }
        }
        Ok(())
    }
    fn vines(
        &self,
        w: &mut World<impl TreeBlocks>,
        (x, y, z): Pos,
        size: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let (incidence, base, variation) = if self.kind == Kind::Jungle {
            (3, 5, 5)
        } else {
            (5, 3, 4)
        };
        let r = (size / 2 + 1).clamp(1, 4);
        for h in z..=(z + size + r).min(w.max - 1) {
            for u in x - r..=x + r {
                for v in y - r..=y + r {
                    if rng.bounded(incidence) != 0 || !w.free((u, v, h))? {
                        continue;
                    }
                    let (dx, dy, dir) = DIR[rng.bounded(4) as usize];
                    let adjacent = w.props((u + dx, v + dy, h))?;
                    if !adjacent.leaf && !adjacent.sustains_leaves {
                        continue;
                    }
                    for i in 0..rng.bounded(variation) + base {
                        let p = (u, v, h - i);
                        if h - i <= w.min {
                            break;
                        }
                        let id = w.id(p)?;
                        let vine = if w.palette.name(id) == "vine" {
                            id
                        } else if w.palette.properties(id).empty {
                            w.palette.intern("vine[down=false,east=false,north=false,south=false,up=false,west=false]")?
                        } else {
                            break;
                        };
                        // TreeType.addVine also adds missing faces to partial block states.
                        let attached = w.palette.with_property(vine, dir, "true")?;
                        w.set(u, v, h - i, w.palette.stored(attached))?;
                    }
                }
            }
        }
        Ok(())
    }
    fn jungle_canopy(
        &self,
        w: &mut World<impl TreeBlocks>,
        (x, y, z): Pos,
        size: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let r = size.clamp(2, 4);
        for dz in (size - r).max(1)..=(size + r).min(w.max - 1 - z) {
            self.ring(
                w,
                (x, y, z + dz),
                r,
                (4 - (dz - size).abs()).min(r),
                (dz - size) * 2,
                true,
                rng,
            )?;
        }
        Ok(())
    }
    fn jungle(
        &self,
        w: &mut World<impl TreeBlocks>,
        p: Pos,
        size: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let (x, y, z) = p;
        let centres: &[(i32, i32)] = if size < 12 {
            &[(0, 0)]
        } else if size < 32 {
            &[(0, 0), (1, 0), (0, 1), (1, 1)]
        } else {
            &[(-1, 0), (1, -1), (2, 1), (0, 2)]
        };
        for &(dx, dy) in centres {
            self.jungle_canopy(w, (x + dx, y + dy, z), size, rng)?;
        }
        for _ in 0..=size / 10 {
            self.branch(w, p, size, rng)?;
        }
        for h in 4..size - 2 {
            if rng.bounded(5) == 0 {
                self.branch(w, p, h, rng)?;
            }
        }
        if size >= 24 {
            for _ in 0..=size / 10 {
                self.root(w, p, size, rng)?;
            }
        }
        self.vines(w, p, size, rng)?;
        if size < 12 && rng.bounded(5) == 0 {
            for (dx, dy, dir) in [DIR[1], DIR[2], DIR[3], DIR[0]] {
                for h in 1..=size {
                    let pos = (x - dx, y - dy, z + h);
                    if rng.bounded(15) == 0 && w.free(pos)? {
                        w.place(pos, &format!("cocoa[age={},facing={dir}]", rng.bounded(3)))?;
                    }
                }
            }
        }
        Ok(())
    }
    fn branch(
        &self,
        w: &mut World<impl TreeBlocks>,
        (x, y, z): Pos,
        size: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let angle = (rng.fraction() * std::f64::consts::TAU) as f32 as f64;
        let len = (size as f32 / 5.).round() as i32;
        let quarter = std::f64::consts::FRAC_PI_4;
        let axis = if angle < quarter
            || (angle > 3. * quarter && angle < 5. * quarter)
            || angle > 7. * quarter
        {
            "z"
        } else {
            "x"
        };
        let log = w.palette.intern(&format!("jungle_log[axis={axis}]"))?;
        let log = w.palette.stored(log);
        let slope = rng.next(24) as f32 / 16777216. / 10. - 0.5;
        for i in 1..len {
            let (u, v) = offset(x, y, angle, i);
            let base = z + (i as f32 * slope) as i32;
            let above = (u, v, base + size + 1);
            if !w.props(above)?.very_insubstantial {
                continue;
            }
            w.set(u, v, base + size, if i < len - 1 { log } else { self.cap })?;
            if rng.bounded(25) == 0 {
                w.mushroom(above, rng)?;
            }
            if (i > 1 && (i - 1) % 3 == 0) || i == len - 1 {
                self.jungle_canopy(w, (u, v, base), size, rng)?;
            }
        }
        Ok(())
    }
    fn root(
        &self,
        w: &mut World<impl TreeBlocks>,
        (x, y, z): Pos,
        size: i32,
        rng: &mut Random,
    ) -> Result<()> {
        let angle = (rng.fraction() * std::f64::consts::TAU) as f32 as f64;
        let mut height = (size as f32 / 5.).round() as i32;
        let mut previous = None;
        let mut i = 0;
        let mut max_depth = -1;
        while height > 0 {
            i += 1;
            let (u, v) = offset(x, y, angle, i);
            if previous == Some((u, v)) {
                continue;
            }
            previous = Some((u, v));
            let mut depth = 0;
            for h in (w.min + 1..=z + height).rev() {
                if !w.props((u, v, h))?.very_insubstantial {
                    depth += 1;
                }
                w.set(u, v, h, if h == z + height { self.cap } else { self.log })?;
                if depth > max_depth {
                    break;
                }
            }
            if rng.bounded(15) == 0 {
                w.mushroom((u, v, z + height + 1), rng)?;
            }
            height -= rng.bounded(2) + 1;
            max_depth += 1;
        }
        Ok(())
    }
}
fn offset(x: i32, y: i32, angle: f64, i: i32) -> (i32, i32) {
    let delta = |v: f64| (v * i as f64 + 0.5).floor() as i32;
    (x + delta(angle.sin()), y + delta(angle.cos()))
}
