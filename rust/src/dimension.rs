// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore Dimension. Coordinates are WorldPainter X/Y with vertical Z.
use crate::{perlin::PerlinNoise, terrain::Terrain, tile::*};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Realm {
    Normal,
    Nether,
    End,
}

#[derive(Clone)]
pub struct TopLayer {
    pub minimum: i32,
    pub variation: i32,
    pub cover_steep_terrain: bool,
    noise: PerlinNoise,
}
impl TopLayer {
    pub fn new(seed: i64) -> Self {
        Self {
            minimum: 3,
            variation: 4,
            cover_steep_terrain: true,
            noise: PerlinNoise::new(seed.wrapping_add(180728193)),
        }
    }
    pub fn depth(&self, x: i32, y: i32, z: i32) -> i32 {
        let variation = (self.noise.sample(x, y, z) + 0.5) * self.variation as f32;
        self.minimum + (variation + 0.5).floor() as i32
    }
    pub fn subsurface(
        &self,
        x: i32,
        y: i32,
        height: i32,
        neighbour: impl Fn(i32, i32) -> Option<i32>,
    ) -> i32 {
        let mut top = height - self.depth(x, y, height);
        if self.cover_steep_terrain {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                if let Some(z) = neighbour(x + dx, y + dy) {
                    top = top.min(z);
                }
            }
        }
        top
    }
}

/// Height and water queries used by feature placement may refer to a
/// tunnel surface, while seed, build limits and painted layers are shared.
pub trait FeatureDimension {
    fn base(&self) -> &Dimension;
    fn int_height_at(&self, x: i32, y: i32) -> Option<i32>;
    fn water_at(&self, x: i32, y: i32) -> Option<i32>;
}
impl FeatureDimension for Dimension {
    fn base(&self) -> &Dimension {
        self
    }
    fn int_height_at(&self, x: i32, y: i32) -> Option<i32> {
        Dimension::int_height_at(self, x, y)
    }
    fn water_at(&self, x: i32, y: i32) -> Option<i32> {
        Dimension::water_at(self, x, y)
    }
}

#[derive(Clone)]
pub struct Dimension {
    pub(crate) master: Option<Arc<crate::master::Master>>,
    pub realm: Realm,
    pub border: crate::border::Border,
    pub top_layer: TopLayer,
    pub bottomless: bool,
    pub populate: bool,
    pub subsurface: Terrain,
    pub underground_biome: Option<u8>,
    seed: i64,
    min: i32,
    max: i32,
    tiles: BTreeMap<(i32, i32), Arc<Tile>>,
    terrain_biomes: [Option<u8>; 256],
}
impl Dimension {
    pub fn new(realm: Realm, seed: i64, min: i32, max: i32) -> Self {
        assert!((1..=65536).contains(&(i64::from(max) - i64::from(min))));
        Self {
            realm,
            master: None,
            border: Default::default(),
            seed,
            min,
            max,
            tiles: BTreeMap::new(),
            top_layer: TopLayer::new(seed),
            bottomless: false,
            populate: false,
            subsurface: Terrain::STONE,
            underground_biome: None,
            terrain_biomes: std::array::from_fn(|i| Terrain(i as u8).default_biome()),
        }
    }
    pub fn seed(&self) -> i64 {
        self.seed
    }
    pub fn build_limits(&self) -> (i32, i32) {
        (self.min, self.max)
    }
    pub fn set_terrain_biome(&mut self, terrain: Terrain, biome: Option<u8>) {
        self.terrain_biomes[terrain.0 as usize] = biome;
    }
    pub(crate) fn has_layer(&self, l: Layer) -> bool {
        self.tiles().any(|t| t.layers().any(|v| v == l))
            || self.master.as_ref().is_some_and(|m| m.has_layer(l))
    }
    pub(crate) fn present(&self, x: i32, y: i32) -> bool {
        self.tiles.contains_key(&(x, y))
            || self
                .master
                .as_ref()
                .is_some_and(|m| m.source.tile(x >> 4, y >> 4).is_some())
    }
    pub(crate) fn coords(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.tiles.keys().copied().chain(
            self.master
                .iter()
                .flat_map(|m| m.source.tiles())
                .flat_map(|t| {
                    (0..16).flat_map(move |x| (0..16).map(move |y| (t.x * 16 + x, t.y * 16 + y)))
                })
                .filter(|pos| !self.tiles.contains_key(pos)),
        )
    }
    pub(crate) fn region_view(
        &self,
        [x0, y0]: [i32; 2],
        [x1, y1]: [i32; 2],
    ) -> std::borrow::Cow<'_, Self> {
        if self.master.is_none() {
            return std::borrow::Cow::Borrowed(self);
        };
        let mut view = Self {
            realm: self.realm,
            master: None,
            top_layer: self.top_layer.clone(),
            bottomless: self.bottomless,
            populate: self.populate,
            border: self.border.clone(),
            subsurface: self.subsurface,
            underground_biome: self.underground_biome,
            seed: self.seed,
            min: self.min,
            max: self.max,
            tiles: BTreeMap::new(),
            terrain_biomes: self.terrain_biomes,
        };
        // CavesExporter scans whole tiles up to 132 blocks outside the region.
        for x in (x0 >> 3) - 2..=(x1 >> 3) + 2 {
            for y in (y0 >> 3) - 2..=(y1 >> 3) + 2 {
                self.copy_export_tile(&mut view, x, y);
            }
        }
        std::borrow::Cow::Owned(view)
    }
    pub(crate) fn copy_export_tile(&self, view: &mut Self, x: i32, y: i32) {
        let Some(master) = &self.master else { return };
        if view.tiles.contains_key(&(x, y)) {
            return;
        }
        let detail = self.tiles.get(&(x, y));
        if master.source.tile(x >> 4, y >> 4).is_some() {
            view.tiles.insert((x, y), master.flatten(x, y, detail));
        } else if let Some(t) = detail {
            view.tiles.insert((x, y), t.clone());
        }
    }
    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.values().map(Arc::as_ref)
    }
    pub(crate) fn tiles_in(
        &self,
        [x0, y0]: [i32; 2],
        [x1, y1]: [i32; 2],
    ) -> impl Iterator<Item = &Tile> {
        self.tiles
            .range((x0, i32::MIN)..=(x1, i32::MAX))
            .filter(move |((_, y), _)| (y0..=y1).contains(y))
            .map(|(_, tile)| tile.as_ref())
    }
    pub fn ensure_tile(&mut self, tx: i32, ty: i32) -> &mut Tile {
        Arc::make_mut(
            self.tiles
                .entry((tx, ty))
                .or_insert_with(|| Arc::new(Tile::new(tx, ty, self.min, self.max))),
        )
    }
    pub fn remove_tile(&mut self, tx: i32, ty: i32) -> Option<Tile> {
        self.tiles.remove(&(tx, ty)).map(Arc::unwrap_or_clone)
    }
    pub fn tile(&self, tx: i32, ty: i32) -> Option<&Tile> {
        self.tiles.get(&(tx, ty)).map(Arc::as_ref)
    }
    pub fn at(&self, x: i32, y: i32) -> Option<(&Tile, usize, usize)> {
        Some((
            self.tile(x >> 7, y >> 7)?,
            (x & 127) as usize,
            (y & 127) as usize,
        ))
    }
    pub fn at_mut(&mut self, x: i32, y: i32) -> Option<(&mut Tile, usize, usize)> {
        Some((
            Arc::make_mut(self.tiles.get_mut(&(x >> 7, y >> 7))?),
            (x & 127) as usize,
            (y & 127) as usize,
        ))
    }
    pub fn height_at(&self, x: i32, y: i32) -> f32 {
        self.at(x, y).map_or(f32::MIN, |(t, u, v)| t.height(u, v))
    }
    pub fn int_height_at(&self, x: i32, y: i32) -> Option<i32> {
        self.at(x, y).map(|(t, u, v)| t.int_height(u, v))
    }
    pub fn water_at(&self, x: i32, y: i32) -> Option<i32> {
        self.at(x, y).map(|(t, u, v)| t.water_level(u, v))
    }
    pub fn terrain_at(&self, x: i32, y: i32) -> Option<Terrain> {
        self.at(x, y).map(|(t, u, v)| Terrain(t.terrain(u, v)))
    }
    pub fn value(&self, layer: Layer, x: i32, y: i32) -> u8 {
        self.at(x, y)
            .map_or(layer.default, |(t, u, v)| t.value(layer, u, v))
    }
    pub fn set_value(&mut self, layer: Layer, x: i32, y: i32, value: u8) {
        if let Some((t, u, v)) = self.at_mut(x, y) {
            t.set_value(layer, u, v, value);
        }
    }
    pub fn slope(&self, x: i32, y: i32) -> f32 {
        if (1..127).contains(&(x & 127)) && (1..127).contains(&(y & 127)) && self.at(x, y).is_none()
        {
            return 0.;
        }
        slope(|dx, dy| self.height_at(x + dx, y + dy))
    }
    pub fn bit_count(&self, layer: Layer, x: i32, y: i32, r: i32) -> usize {
        square(r)
            .filter(|&(a, b)| self.value(layer, x + a, y + b) != 0)
            .count()
    }
    pub fn flooded_count(&self, x: i32, y: i32, r: i32, lava: bool) -> usize {
        square(r)
            .filter(|&(a, b)| {
                self.at(x + a, y + b).is_some_and(|(t, u, v)| {
                    t.water_level(u, v) > t.int_height(u, v) && t.bit(FLOOD_WITH_LAVA, u, v) == lava
                })
            })
            .count()
    }
    pub fn distance_to_edge(&self, layer: Layer, x: i32, y: i32, max: f32) -> f32 {
        let mut best = max * max;
        for (a, b) in square(max.ceil() as i32) {
            let d = (a as f32).powi(2) + (b as f32).powi(2);
            if d < best && self.value(layer, x + a, y + b) == 0 {
                best = d;
                if best == 0. {
                    break;
                }
            }
        }
        best.sqrt()
    }
    pub fn auto_biome(&self, x: i32, y: i32, default: u8) -> u8 {
        match self.realm {
            Realm::Nether => return 8,
            Realm::End => return 9,
            Realm::Normal => (),
        }
        let Some((t, u, v)) = self.at(x, y) else {
            return default;
        };
        let has = |layer| t.value(layer, u, v) != 0;
        let terrain = Terrain(t.terrain(u, v));
        let forest = has(DECIDUOUS) || has(PINE);
        let depth = if has(FLOOD_WITH_LAVA) {
            0
        } else {
            t.water_level(u, v) - t.int_height(u, v)
        };
        if has(FROST) {
            if has(RIVER) {
                11
            } else if forest || has(SWAMP) || has(JUNGLE) {
                30
            } else if terrain == Terrain::WATER || (1..=5).contains(&depth) {
                11
            } else if depth > 5 {
                10
            } else {
                12
            }
        } else if has(RIVER) {
            7
        } else if has(SWAMP) {
            6
        } else if has(JUNGLE) {
            21
        } else if depth > 20 {
            24
        } else if depth > 5 {
            0
        } else if depth > 0 {
            7
        } else {
            let base = self.terrain_biomes[terrain.0 as usize].unwrap_or(default);
            if forest && !matches!(base,2|17|37..=39|130|165..=167) {
                4
            } else {
                base
            }
        }
    }
    /// Coordinates are in 4 x 4 biome cells.
    pub fn most_prevalent_biome(&self, x: i32, y: i32, default: u8) -> u8 {
        let Some(tile) = self.tile(x >> 5, y >> 5) else {
            return default;
        };
        prevalent((0..16).map(|i| {
            let a = x * 4 + i / 4;
            let b = y * 4 + i % 4;
            match tile.value(BIOME, (a & 127) as usize, (b & 127) as usize) {
                // Dimension.getMostPrevalentBiome accepts only IDs 0..254
                // from automatic terrain selection. A custom material may
                // itself return the automatic sentinel.
                255 => match self.auto_biome(a, b, default) {
                    255 => default as u16,
                    biome => biome as u16,
                },
                id => id as u16,
            }
        })) as u8
    }
}

fn square(radius: i32) -> impl Iterator<Item = (i32, i32)> {
    (-radius..=radius).flat_map(move |dx| (-radius..=radius).map(move |dy| (dx, dy)))
}

pub fn slope(height: impl Fn(i32, i32) -> f32) -> f32 {
    let diff = |x, y| (height(x, y) - height(-x, -y)).abs();
    (diff(1, 0).max(diff(0, 1)) / 2.).max(diff(1, 1).max(diff(-1, 1)) / 8f32.sqrt())
}

pub fn prevalent(ids: impl Iterator<Item = u16>) -> u16 {
    let mut counts = [0u8; 256];
    let mut best = 0;
    for id in ids {
        let i = id as usize;
        counts[i] += 1;
        if counts[i] == 8 {
            return id;
        }
        if counts[i] > counts[best] || (counts[i] == counts[best] && i < best) {
            best = i
        }
    }
    best as u16
}
