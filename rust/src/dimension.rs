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

/// Inputs read by Dimension.getAutoBiome(Tile,...). TileSnapshot resolves
/// buffers on first access, so precedence also determines which reads occur.
pub enum BiomeInput {
    Layer(Layer),
    WaterLevel,
    Height,
    WaterTerrain,
    TerrainBiome,
}

#[inline]
pub fn infer_biome<E>(
    realm: Realm,
    default: i32,
    read: impl Fn(BiomeInput) -> Result<i32, E>,
) -> Result<i32, E> {
    match realm {
        Realm::Nether => return Ok(8),
        Realm::End => return Ok(9),
        Realm::Normal => (),
    }
    let has = |layer| read(BiomeInput::Layer(layer)).map(|n| n != 0);
    let forest = || -> Result<bool, E> { Ok(has(DECIDUOUS)? || has(PINE)?) };
    let depth = || -> Result<i32, E> {
        let n = read(BiomeInput::WaterLevel)?.wrapping_sub(read(BiomeInput::Height)?);
        Ok(if n > 0 && !has(FLOOD_WITH_LAVA)? {
            n
        } else {
            0
        })
    };
    if has(FROST)? {
        return Ok(if has(RIVER)? {
            11
        } else if forest()? || has(SWAMP)? || has(JUNGLE)? {
            30
        } else if read(BiomeInput::WaterTerrain)? != 0 {
            11
        } else {
            match depth()? {
                0 => 12,
                1..=5 => 11,
                _ => 10,
            }
        });
    }
    if has(RIVER)? {
        return Ok(7);
    }
    if has(SWAMP)? {
        return Ok(6);
    }
    if has(JUNGLE)? {
        return Ok(21);
    }
    match depth()? {
        1..=5 => return Ok(7),
        6..=20 => return Ok(0),
        21.. => return Ok(24),
        _ => (),
    }
    let base = match read(BiomeInput::TerrainBiome)? {
        -1 => default,
        id => id,
    };
    Ok(if forest()? && !matches!(base,2|17|37..=39|130|165..=167) {
        4
    } else {
        base
    })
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
        self.minimum.wrapping_add(round_height(variation))
    }
    pub fn subsurface(
        &self,
        x: i32,
        y: i32,
        height: i32,
        neighbour: impl Fn(i32, i32) -> Option<i32>,
    ) -> i32 {
        let mut top = height.wrapping_sub(self.depth(x, y, height));
        if self.cover_steep_terrain {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                if let Some(z) = neighbour(x.wrapping_add(dx), y.wrapping_add(dy)) {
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

/// Terrain.getDefaultBiome uses a process-wide custom material table in
/// scripts. Exports use the materials installed in their own project.
#[derive(Clone)]
pub struct TerrainBiomes([i32; 256]);
impl Default for TerrainBiomes {
    fn default() -> Self {
        Self(std::array::from_fn(|i| {
            Terrain(i as u8).default_biome().map_or(-1, i32::from)
        }))
    }
}
impl TerrainBiomes {
    pub fn set_custom(&mut self, index: usize, biome: i32) -> crate::anvil::Result<()> {
        if index >= 96 {
            return Err("invalid custom material index".into());
        }
        let terrain = Terrain::from_enum_name(&format!("CUSTOM_{}", index + 1))
            .ok_or("invalid custom terrain")?;
        self.0[terrain.0 as usize] = biome;
        Ok(())
    }
}

// Keep the origin tile available for FlatteningTile's local-coordinate
// neighbourhood queries even when the active region is far from (0,0).
struct FlattenedSource {
    full: Dimension,
    origin: std::sync::OnceLock<Option<Arc<Tile>>>,
}

/// A mapping can inspect a shared tile without copying its layer buffers.
/// Retain the exclusive borrow after the first write so subsequent pixels
/// do not repeat Arc's uniqueness check.
pub struct TileEdit<'a> {
    shared: Option<&'a mut Arc<Tile>>,
    edited: Option<&'a mut Tile>,
}
impl<'a> TileEdit<'a> {
    fn new(tile: &'a mut Arc<Tile>) -> Self {
        Self {
            shared: Some(tile),
            edited: None,
        }
    }
    pub fn write_script_value(
        &mut self,
        layer: Layer,
        u: usize,
        v: usize,
        value: i32,
    ) -> Result<bool, String> {
        // Tile.setLayerValue skips a default write to a missing buffer.
        // Avoid taking an exclusive reference for that case too.
        if self.edited.is_none() && value == i32::from(layer.default) && !self.has_layer(layer) {
            return Ok(false);
        }
        Tile::write_script_value(self, layer, u, v, value)
    }
}
impl std::ops::Deref for TileEdit<'_> {
    type Target = Tile;
    fn deref(&self) -> &Tile {
        self.edited
            .as_deref()
            .unwrap_or_else(|| self.shared.as_deref().unwrap())
    }
}
impl std::ops::DerefMut for TileEdit<'_> {
    fn deref_mut(&mut self) -> &mut Tile {
        self.edited
            .get_or_insert_with(|| Arc::make_mut(self.shared.take().unwrap()))
    }
}

#[derive(Clone)]
pub struct Dimension {
    pub(crate) master: Option<Arc<crate::master::Master>>,
    pub(crate) minimum_layers: Vec<Layer>,
    pub(crate) combined_members: Arc<BTreeMap<Layer, Vec<Layer>>>,
    pub realm: Realm,
    pub(crate) inverted: bool,
    pub(crate) cave_floor: bool,
    pub top_relative: bool,
    pub(crate) subsurface_relative: bool,
    pub border: crate::border::Border,
    pub top_layer: TopLayer,
    pub bottomless: bool,
    pub populate: bool,
    pub subsurface: Terrain,
    pub underground_biome: Option<u8>,
    seed: i64,
    min: i32,
    max: i32,
    tiles: Arc<BTreeMap<(i32, i32), Arc<Tile>>>,
    // Keep stream order for colliding java.awt.Point keys. The spatial
    // index is sorted for range scans and cannot recover it afterwards.
    tile_order: Arc<Vec<(i32, i32)>>,
    // Once tiles have been removed, the Java hash table may be larger
    // than one constructed directly from the surviving coordinates.
    edited_order: Option<Box<crate::export::point_order::Table>>,
    // Region views enumerate only nearby tiles, but FlatteningDimension
    // permits coordinate queries anywhere in the original dimension.
    source: Option<Arc<FlattenedSource>>,
    pub(crate) terrain_biomes: TerrainBiomes,
}
impl Dimension {
    pub fn new(realm: Realm, seed: i64, min: i32, max: i32) -> Self {
        assert!((1..=65536).contains(&(i64::from(max) - i64::from(min))));
        Self {
            realm,
            inverted: false,
            cave_floor: false,
            top_relative: false,
            subsurface_relative: false,
            minimum_layers: Vec::new(),
            combined_members: Arc::default(),
            master: None,
            border: Default::default(),
            seed,
            min,
            max,
            tiles: Arc::default(),
            tile_order: Arc::default(),
            edited_order: None,
            source: None,
            top_layer: TopLayer::new(seed),
            bottomless: false,
            populate: false,
            subsurface: Terrain::STONE,
            underground_biome: None,
            terrain_biomes: TerrainBiomes::default(),
        }
    }
    pub fn seed(&self) -> i64 {
        self.seed
    }
    pub fn build_limits(&self) -> (i32, i32) {
        (self.min, self.max)
    }
    // Dimension setters change metadata independently of tile conversion.
    pub(crate) fn set_build_limits(&mut self, min: i32, max: i32) {
        self.min = min;
        self.max = max;
    }
    pub fn set_terrain_biome(&mut self, terrain: Terrain, biome: Option<u8>) {
        self.terrain_biomes.0[terrain.0 as usize] = biome.map_or(-1, i32::from);
    }
    pub(crate) fn has_layer(&self, l: Layer) -> bool {
        self.tiles().any(|t| t.layers().any(|v| v == l))
            || self.master.as_ref().is_some_and(|m| m.has_layer(l))
            || self
                .combined_members
                .values()
                .any(|members| members.contains(&l))
    }
    pub(crate) fn present(&self, x: i32, y: i32) -> bool {
        self.tiles.contains_key(&(x, y)) || self.master.as_ref().is_some_and(|m| m.present(x, y))
    }
    // Deleting every tile of a batch one by one must not scan the entire
    // insertion log each time. On reinsertion only the newest entry counts.
    fn live_tile_order(&self) -> Vec<(i32, i32)> {
        if self.tile_order.len() == self.tiles.len() {
            return self.tile_order.as_ref().clone();
        }
        let mut seen = std::collections::HashSet::with_capacity(self.tiles.len());
        let mut keys: Vec<_> = self
            .tile_order
            .iter()
            .rev()
            .copied()
            .filter(|p| self.tiles.contains_key(p) && seen.insert(*p))
            .collect();
        keys.reverse();
        keys
    }
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }
    /// Freeze the buffers at the end of the undo frame, keeping the
    /// snapshot's dimension settings from the time it was requested.
    pub fn capture_snapshot_tiles(&mut self, source: &Self) {
        self.tiles = source.tiles.clone();
        self.tile_order = source.tile_order.clone();
        self.edited_order = source.edited_order.clone();
    }

    /// DimensionSnapshot stores looked-up tiles in a fresh HashMap<Point, TileSnapshot>.
    pub fn snapshot_order(points: &mut [(i32, i32)]) {
        crate::export::point_order::sort(points);
    }
    pub fn snapshot_copy_order(points: &mut [(i32, i32)]) {
        crate::export::point_order::sort_copy(points);
    }
    pub fn visit_order(&self) -> Vec<(i32, i32)> {
        let mut coords = self.ordered_tiles();
        Self::snapshot_copy_order(&mut coords);
        coords
    }
    pub fn ordered_tiles(&self) -> Vec<(i32, i32)> {
        let mut keys = self.live_tile_order();
        if let Some(table) = &self.edited_order {
            table.sort(&mut keys)
        } else {
            crate::export::point_order::sort(&mut keys);
        }
        keys
    }
    pub(crate) fn coords(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.tiles.keys().copied().chain(
            self.master
                .iter()
                .flat_map(|m| m.coords())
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
        let mut tiles = BTreeMap::new();
        // CavesExporter scans whole tiles up to 132 blocks outside the region.
        for x in (x0 >> 3) - 2..=(x1 >> 3) + 2 {
            for y in (y0 >> 3) - 2..=(y1 >> 3) + 2 {
                if let Some(tile) = self.export_tile(x, y) {
                    tiles.insert((x, y), tile);
                }
            }
        }
        std::borrow::Cow::Owned(Self {
            master: None,
            tile_order: Arc::new(tiles.keys().copied().collect()),
            edited_order: None,
            tiles: Arc::new(tiles),
            source: Some(Arc::new(FlattenedSource {
                full: self.clone(),
                origin: Default::default(),
            })),
            ..self.clone()
        })
    }
    /// AbstractWorldExporter.getExportersForRegion includes a ring of
    /// neighbouring tiles even when the export selects individual tiles.
    pub(crate) fn region_layers(
        &self,
        (rx, ry): (i32, i32),
    ) -> BTreeMap<Layer, crate::layer_order::LayerOrigin> {
        use crate::{layer_order::LayerOrigin, object_stream::map_mask};
        let mut present = BTreeMap::new();
        for &layer in &self.minimum_layers {
            present.insert(layer, LayerOrigin::default());
        }
        let mut index = 0;
        for x in rx * 4 - 1..=rx * 4 + 4 {
            for y in ry * 4 - 1..=ry * 4 + 4 {
                let Some(tile) = self.export_tile(x, y) else {
                    continue;
                };
                index += 1;
                let bits = |l: Layer| matches!(l.size, DataSize::Bit | DataSize::BitPerChunk);
                let mut counts = [0; 2];
                for layer in tile.layers() {
                    counts[bits(layer) as usize] += 1;
                }
                let masks = counts.map(map_mask);
                for layer in tile.layers() {
                    let origin = LayerOrigin {
                        tile: index,
                        bits: bits(layer),
                        mask: masks[bits(layer) as usize],
                    };
                    if let Some(members) = self.combined_members.get(&layer) {
                        for &member in members {
                            present.entry(member).or_insert(origin);
                        }
                    } else {
                        present.entry(layer).or_insert(origin);
                    }
                }
            }
        }
        present
    }
    fn export_tile(&self, x: i32, y: i32) -> Option<Arc<Tile>> {
        let detail = self.tiles.get(&(x, y));
        if let Some(master) = self.master.as_ref().filter(|m| m.present(x, y)) {
            Some(master.flatten(x, y, detail))
        } else {
            detail.cloned()
        }
    }
    // Keep any remotely sampled tile alive only for the read. Fetching a
    // displaced anchor must not add that tile to a region's export passes.
    pub(crate) fn sample_tile<T>(
        &self,
        x: i32,
        y: i32,
        read: impl FnOnce(&Tile) -> T,
    ) -> Option<T> {
        if let Some(tile) = self.tile(x, y) {
            return Some(read(tile));
        }
        let source = self.source.as_ref()?;
        if (x, y) == (0, 0) {
            return source
                .origin
                .get_or_init(|| source.full.export_tile(0, 0))
                .as_deref()
                .map(read);
        }
        let tile = source.full.export_tile(x, y)?;
        Some(read(&tile))
    }
    pub(crate) fn sample_cell<T>(
        &self,
        x: i32,
        y: i32,
        read: impl FnOnce(&Tile, usize, usize) -> T,
    ) -> Option<T> {
        self.sample_tile(x >> 7, y >> 7, |tile| {
            read(tile, (x & 127) as usize, (y & 127) as usize)
        })
    }
    pub(crate) fn seed_handles(
        &mut self,
    ) -> impl Iterator<Item = &mut crate::object_stream::Handle> {
        Arc::make_mut(&mut self.tiles)
            .values_mut()
            .filter_map(|t| (t.seeds != Default::default()).then(|| &mut Arc::make_mut(t).seeds))
    }
    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.values().map(Arc::as_ref)
    }
    /// Edit independent tiles without changing insertion order. Only unshare
    /// tiles that are written inside the block rectangle (exclusive maxima).
    pub fn edit_tiles_in_parallel<E: Send>(
        &mut self,
        bounds: Option<[i64; 4]>,
        edit: impl Fn(TileEdit<'_>) -> Result<(), E> + Sync + Send,
    ) -> Result<(), E> {
        use rayon::prelude::*;
        Arc::make_mut(&mut self.tiles)
            .par_iter_mut()
            .try_for_each(|(&(tx, ty), tile)| {
                let (x, y) = (i64::from(tx) * 128, i64::from(ty) * 128);
                if bounds.is_none_or(|[left, top, right, bottom]| {
                    x < right && y < bottom && x + 128 > left && y + 128 > top
                }) {
                    edit(TileEdit::new(tile))?;
                }
                Ok(())
            })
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
            Arc::make_mut(&mut self.tiles)
                .entry((tx, ty))
                .or_insert_with(|| {
                    if let Some(table) = &mut self.edited_order {
                        table.insert((tx, ty));
                    }
                    Arc::make_mut(&mut self.tile_order).push((tx, ty));
                    Arc::new(Tile::new(tx, ty, self.min, self.max))
                }),
        )
    }
    pub fn insert_tile(&mut self, tile: Tile) {
        self.insert_shared((tile.x, tile.y), Arc::new(tile));
    }
    /// ScalingHelper borrows live Tile objects from potentially different
    /// dimensions. Only copy their buffers when custom layer IDs differ.
    pub fn add_scaling_source(
        &mut self,
        pos: (i32, i32),
        source: &Self,
        keys: &BTreeMap<Layer, Layer>,
        chunks: Option<u64>,
    ) -> bool {
        let Some(original) = source.tiles.get(&pos) else {
            return false;
        };
        let mut tile = Arc::clone(original);
        if keys.iter().any(|(a, b)| a != b) {
            Arc::make_mut(&mut tile).remap_layers(keys);
        }
        if let Some(mask) = chunks {
            self.ensure_tile(pos.0, pos.1)
                .overlay_chunks(&tile, |i| mask & (1u64 << i) != 0);
        } else {
            self.insert_shared(pos, tile);
        }
        true
    }
    fn insert_shared(&mut self, pos: (i32, i32), tile: Arc<Tile>) {
        if Arc::make_mut(&mut self.tiles).insert(pos, tile).is_none() {
            if let Some(table) = &mut self.edited_order {
                table.insert(pos);
            }
            Arc::make_mut(&mut self.tile_order).push(pos);
        }
    }
    pub fn remove_tile(&mut self, tx: i32, ty: i32) -> Option<Tile> {
        let tile = Arc::make_mut(&mut self.tiles).remove(&(tx, ty))?;
        self.edited_order
            .get_or_insert_with(|| {
                let mut table = crate::export::point_order::Table::new();
                for &p in self.tile_order.iter() {
                    table.insert(p)
                }
                Box::new(table)
            })
            .remove((tx, ty));
        if self.tile_order.len() > self.tiles.len().saturating_mul(2) + 64 {
            self.tile_order = Arc::new(self.live_tile_order());
        }
        Some(Arc::unwrap_or_clone(tile))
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
    pub fn edit_at(&mut self, x: i32, y: i32) -> Option<(TileEdit<'_>, usize, usize)> {
        let tile = Arc::make_mut(&mut self.tiles).get_mut(&(x >> 7, y >> 7))?;
        Some((TileEdit::new(tile), (x & 127) as usize, (y & 127) as usize))
    }
    pub fn at_mut(&mut self, x: i32, y: i32) -> Option<(&mut Tile, usize, usize)> {
        Some((
            Arc::make_mut(Arc::make_mut(&mut self.tiles).get_mut(&(x >> 7, y >> 7))?),
            (x & 127) as usize,
            (y & 127) as usize,
        ))
    }
    pub fn height_at(&self, x: i32, y: i32) -> f32 {
        // FlatteningDimension uses Java Float.MIN_VALUE (positive), while
        // Dimension returns -Float.MAX_VALUE outside its tiles.
        self.sample_cell(x, y, Tile::height).unwrap_or_else(|| {
            if self.source.is_some() {
                f32::from_bits(1)
            } else {
                f32::MIN
            }
        })
    }
    pub fn int_height_at(&self, x: i32, y: i32) -> Option<i32> {
        self.sample_cell(x, y, Tile::int_height)
    }
    pub fn water_at(&self, x: i32, y: i32) -> Option<i32> {
        self.sample_cell(x, y, Tile::water_level)
    }
    pub fn terrain_at(&self, x: i32, y: i32) -> Option<Terrain> {
        self.sample_cell(x, y, Tile::terrain).map(Terrain)
    }
    pub fn value(&self, layer: Layer, x: i32, y: i32) -> u8 {
        self.sample_cell(x, y, |t, u, v| t.value(layer, u, v))
            .unwrap_or(layer.default)
    }
    pub fn set_value(&mut self, layer: Layer, x: i32, y: i32, value: u8) {
        if let Some((t, u, v)) = self.at_mut(x, y) {
            t.set_value(layer, u, v, value);
        }
    }
    pub fn slope(&self, x: i32, y: i32) -> f32 {
        if inside_tile(x, y, 1) {
            return self
                .sample_tile(x >> 7, y >> 7, |t| {
                    slope(|dx, dy| t.height(((x & 127) + dx) as usize, ((y & 127) + dy) as usize))
                })
                .unwrap_or(0.);
        }
        slope(|dx, dy| self.height_at(x.wrapping_add(dx), y.wrapping_add(dy)))
    }
    // Dimension delegates an interior query to the current tile. The Java
    // FlatteningTile then calls its enclosing dimension's *At methods with
    // local coordinates, so the values come from (0,0). Queries spanning
    // multiple tiles instead stay in world coordinates.
    fn neighbourhood_tile<T>(&self, x: i32, y: i32, read: impl FnOnce(&Tile) -> T) -> Option<T> {
        let pos = (x >> 7, y >> 7);
        if let Some(source) = &self.source {
            if !source.full.present(pos.0, pos.1) {
                return None;
            }
            self.sample_tile(0, 0, read)
        } else {
            self.sample_tile(pos.0, pos.1, read)
        }
    }
    fn count_cells(
        &self,
        x: i32,
        y: i32,
        r: i32,
        matches: impl Fn(&Tile, usize, usize) -> bool,
    ) -> usize {
        if inside_tile(x, y, r) {
            return self
                .neighbourhood_tile(x, y, |t| {
                    square(r)
                        .filter(|&(a, b)| {
                            matches(t, ((x & 127) + a) as usize, ((y & 127) + b) as usize)
                        })
                        .count()
                })
                .unwrap_or(0);
        }
        square(r)
            .filter(|&(a, b)| self.sample_cell(x + a, y + b, &matches).unwrap_or(false))
            .count()
    }
    pub fn bit_count(&self, layer: Layer, x: i32, y: i32, r: i32) -> usize {
        self.count_cells(x, y, r, |t, u, v| t.bit(layer, u, v))
    }
    pub fn flooded_count(&self, x: i32, y: i32, r: i32, lava: bool) -> usize {
        if self.source.is_none() && inside_tile(x, y, r) {
            return self.count_cells(x, y, r, |t, u, v| t.flooded_cell(u, v, lava));
        }
        self.count_cells(x, y, r, |t, u, v| {
            t.water_level(u, v) > t.int_height(u, v) && t.bit(FLOOD_WITH_LAVA, u, v) == lava
        })
    }
    pub fn distance_to_edge(&self, layer: Layer, x: i32, y: i32, max: f32) -> f32 {
        if inside_tile(x, y, max.ceil() as i32) {
            return self
                .neighbourhood_tile(x, y, |t| {
                    edge_distance(max, |a, b| {
                        t.bit(layer, ((x & 127) + a) as usize, ((y & 127) + b) as usize)
                    })
                })
                .unwrap_or(0.);
        }
        edge_distance(max, |a, b| self.value(layer, x + a, y + b) != 0)
    }
    pub fn auto_biome(&self, x: i32, y: i32, default: u8) -> u8 {
        self.auto_biome_id(x, y, i32::from(default), &self.terrain_biomes) as u8
    }
    /// Java accepts arbitrary integer fallbacks, including -1. Apply the
    /// fallback before evaluating the forest exclusions.
    pub fn auto_biome_id(&self, x: i32, y: i32, default: i32, biomes: &TerrainBiomes) -> i32 {
        self.sample_cell(x, y, |t, u, v| {
            Self::classify_biome(self.realm, biomes, t, u, v, default)
        })
        .unwrap_or(match self.realm {
            Realm::Nether => 8,
            Realm::End => 9,
            Realm::Normal => default,
        })
    }
    pub fn classify_biome(
        realm: Realm,
        terrain_biomes: &TerrainBiomes,
        t: &Tile,
        u: usize,
        v: usize,
        default: i32,
    ) -> i32 {
        let Ok(id) = infer_biome(realm, default, |input| {
            Ok::<_, std::convert::Infallible>(match input {
                BiomeInput::Layer(l) => i32::from(t.value(l, u, v)),
                BiomeInput::WaterLevel => t.water_level(u, v),
                BiomeInput::Height => t.int_height(u, v),
                BiomeInput::WaterTerrain => i32::from(Terrain(t.terrain(u, v)) == Terrain::WATER),
                BiomeInput::TerrainBiome => terrain_biomes.0[t.terrain(u, v) as usize],
            })
        });
        id
    }
    /// Coordinates are in 4 x 4 biome cells.
    pub fn most_prevalent_biome(&self, x: i32, y: i32, default: u8) -> u8 {
        self.prevalent_biome_id(x, y, i32::from(default), &self.terrain_biomes)
            .unwrap_or(i32::from(default)) as u8
    }
    pub fn prevalent_biome_id(
        &self,
        x: i32,
        y: i32,
        default: i32,
        biomes: &TerrainBiomes,
    ) -> Result<i32, i32> {
        self.sample_tile(x >> 5, y >> 5, |tile| {
            Self::prevalent_in_tile(self.realm, biomes, tile, x, y, default)
        })
        .unwrap_or(Ok(default))
    }

    /// A four-block cell cannot straddle a chunk. Flattened views resolve
    /// its owner once, while the querying dimension still supplies the realm.
    pub fn prevalent_in_tile(
        realm: Realm,
        biomes: &TerrainBiomes,
        tile: &Tile,
        x: i32,
        y: i32,
        default: i32,
    ) -> Result<i32, i32> {
        // WPCore calls getAutoBiome(tile, x, y) with -1, then substitutes
        // the histogram fallback only for unresolved or invalid IDs.
        try_prevalent((0..16).map(|i| {
            let u = ((x & 31) * 4 + i / 4) as usize;
            let v = ((y & 31) * 4 + i % 4) as usize;
            let id = match tile.value(BIOME, u, v) {
                255 => match Self::classify_biome(realm, biomes, tile, u, v, -1) {
                    id @ 0..=254 => id,
                    _ => default,
                },
                id => i32::from(id),
            };
            if (0..255).contains(&id) {
                Ok(id as u16)
            } else {
                Err(id)
            }
        }))
        .map(i32::from)
    }
}

fn inside_tile(x: i32, y: i32, radius: i32) -> bool {
    let interior = radius..=127 - radius;
    interior.contains(&(x & 127)) && interior.contains(&(y & 127))
}

// Dimension.doGetDistanceToEdge and Tile.getDistanceToEdge visit each
// square ring from its axes outward. The first gap is the closest in that ring.
fn edge_distance(max: f32, set: impl Fn(i32, i32) -> bool) -> f32 {
    if !set(0, 0) {
        return 0.;
    }
    let mut distance = max;
    for i in 1..=max.ceil() as i32 {
        if i as f32 >= distance {
            break;
        }
        if !set(-i, 0) || !set(i, 0) || !set(0, -i) || !set(0, i) {
            return i as f32;
        }
        for d in 1..=i {
            if !set(-i, -d)
                || !set(d, -i)
                || !set(i, d)
                || !set(-d, i)
                || (d < i && (!set(-i, d) || !set(-d, -i) || !set(i, -d) || !set(d, i)))
            {
                distance = distance.min(((i as f64).powi(2) + (d as f64).powi(2)).sqrt() as f32);
                break;
            }
        }
    }
    distance
}

fn square(radius: i32) -> impl Iterator<Item = (i32, i32)> {
    (-radius..=radius).flat_map(move |dx| (-radius..=radius).map(move |dy| (dx, dy)))
}

pub fn slope(height: impl Fn(i32, i32) -> f32) -> f32 {
    let diff = |x, y| (height(x, y) - height(-x, -y)).abs();
    (diff(1, 0).max(diff(0, 1)) / 2.).max(diff(1, 1).max(diff(-1, 1)) / 8f32.sqrt())
}

pub fn prevalent(ids: impl Iterator<Item = u16>) -> u16 {
    try_prevalent(ids.map(Ok::<_, std::convert::Infallible>)).unwrap()
}

fn try_prevalent<E>(ids: impl Iterator<Item = Result<u16, E>>) -> Result<u16, E> {
    let mut counts = [0u8; 256];
    let mut best = 0;
    for id in ids {
        let id = id?;
        let i = id as usize;
        counts[i] += 1;
        if counts[i] == 8 {
            return Ok(id);
        }
        if counts[i] > counts[best] || (counts[i] == counts[best] && i < best) {
            best = i
        }
    }
    Ok(best as u16)
}

impl Dimension {
    pub(crate) fn exchange_buffers(
        &mut self,
        saved: &mut Self,
        removed: &std::collections::HashSet<(i32, i32)>,
    ) -> Vec<(i32, i32, u8)> {
        if Arc::ptr_eq(&self.tiles, &saved.tiles) {
            return Vec::new();
        }
        let mut changes = Vec::new();
        // Undo registrations follow Tile identities, not coordinates. Never
        // resurrect a removed tile or overwrite its subsequent replacement.
        for (&pos, old) in saved.tiles.iter() {
            if removed.contains(&pos) {
                continue;
            }
            if let Some(now) = self.tiles.get(&pos) {
                if Arc::ptr_eq(old, now) {
                    continue;
                }
                let mask = now.changed_buffers(old);
                if mask != 0 {
                    changes.push((pos.0, pos.1, mask));
                }
            }
        }
        if !changes.is_empty() {
            let current = Arc::make_mut(&mut self.tiles);
            let prior = Arc::make_mut(&mut saved.tiles);
            for &(x, y, _) in &changes {
                std::mem::swap(
                    current.get_mut(&(x, y)).unwrap(),
                    prior.get_mut(&(x, y)).unwrap(),
                );
            }
        }
        changes
    }
}

/// A Tile can register with UndoManager independently of its Dimension.
/// Retain just that tile, including when it lives on a detached grid.
pub struct TileFrame(Arc<Tile>);

impl Dimension {
    pub fn tile_frame(&self, x: i32, y: i32) -> Option<TileFrame> {
        self.tiles.get(&(x, y)).cloned().map(TileFrame)
    }

    pub fn exchange_tile(&mut self, frame: &mut TileFrame) -> Option<u8> {
        let pos = (frame.0.x, frame.0.y);
        let current = self.tiles.get(&pos)?;
        if Arc::ptr_eq(current, &frame.0) {
            return Some(0);
        }
        let mask = current.changed_buffers(&frame.0);
        if mask != 0 {
            std::mem::swap(Arc::make_mut(&mut self.tiles).get_mut(&pos)?, &mut frame.0);
        }
        Some(mask)
    }
}
