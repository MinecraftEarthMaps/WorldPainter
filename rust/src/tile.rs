// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless storage from WPCore Tile and Layer.DataSize.
//! Coordinates inside a tile are WorldPainter X/Y, with height on Z.
use std::collections::BTreeMap;

// Java Math.round(float) breaks ties toward positive infinity. Widen
// before adding so the float just below 0.5 does not round up to 1.
pub(crate) fn round_height(value: f32) -> i32 {
    (f64::from(value) + 0.5).floor() as i32
}

pub const SIZE: usize = 128;
pub const AREA: usize = SIZE * SIZE;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum DataSize {
    Bit,
    BitPerChunk,
    Nibble,
    Byte,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum LayerId {
    Builtin(&'static str),
    Project(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Layer {
    pub id: LayerId,
    pub size: DataSize,
    pub default: u8,
    project_hash: u32,
}
impl Layer {
    pub const fn new(id: &'static str, size: DataSize, default: u8) -> Self {
        match size {
            DataSize::Bit | DataSize::BitPerChunk => assert!(default == 0),
            DataSize::Nibble => assert!(default < 16),
            DataSize::Byte => (),
        }
        Self {
            id: LayerId::Builtin(id),
            project_hash: 0,
            size,
            default,
        }
    }
    pub fn project(index: usize, id: &str, size: DataSize, default: u8) -> Self {
        Self {
            id: LayerId::Project(index),
            size,
            default,
            project_hash: crate::object_stream::string_hash(id),
        }
    }
    // Layer.hashCode uses the persistent ID, even after a rename.
    pub(crate) fn spread(self) -> u32 {
        let hash = match self.id {
            LayerId::Builtin(id) => crate::object_stream::string_hash(id),
            LayerId::Project(_) => self.project_hash,
        };
        hash ^ (hash >> 16)
    }
    fn map_index(self) -> usize {
        usize::from(matches!(self.size, DataSize::Bit | DataSize::BitPerChunk))
    }
    fn default_byte(self) -> u8 {
        match self.size {
            DataSize::Bit | DataSize::BitPerChunk => 0,
            DataSize::Nibble => self.default << 4 | self.default,
            DataSize::Byte => self.default,
        }
    }
    // Tile.prepareForSaving compares both nibbles of a packed byte.
    pub(crate) fn empty_buffer(self, bytes: &[u8]) -> bool {
        let default = self.default_byte();
        bytes.iter().all(|&b| b == default)
    }
    fn storage_len(self) -> usize {
        match self.size {
            DataSize::Bit => AREA / 8,
            DataSize::BitPerChunk => AREA / 256 / 8,
            DataSize::Nibble => AREA / 2,
            DataSize::Byte => AREA,
        }
    }
    fn storage(self) -> Vec<u8> {
        vec![self.default_byte(); self.storage_len()]
    }
    fn address(self, x: usize, y: usize) -> (usize, usize, u8) {
        let i = index(x, y);
        match self.size {
            DataSize::Bit => (i >> 3, i & 7, 1),
            DataSize::BitPerChunk => (y >> 4, x >> 4, 1),
            DataSize::Nibble => (i >> 1, (i & 1) * 4, 15),
            DataSize::Byte => (i, 0, 255),
        }
    }
}
pub const GARDEN_CATEGORY: Layer = Layer::new("Category", DataSize::Nibble, 0);
pub const BIOME: Layer = Layer::new("Biome", DataSize::Byte, 255);
pub const RESOURCES: Layer = Layer::new("Resources", DataSize::Nibble, 0);
pub const ANNOTATIONS: Layer = Layer::new("Annotations", DataSize::Nibble, 0);
pub const CAVES: Layer = Layer::new("Caves", DataSize::Nibble, 0);
pub const CAVERNS: Layer = Layer::new("Caverns", DataSize::Nibble, 0);
pub const CHASMS: Layer = Layer::new("Chasms", DataSize::Nibble, 0);
pub const FROST: Layer = Layer::new("Frost", DataSize::Bit, 0);
pub const RIVER: Layer = Layer::new("River", DataSize::Bit, 0);
pub const FLOOD_WITH_LAVA: Layer = Layer::new("FloodWithLava", DataSize::Bit, 0);
pub const PINE: Layer = Layer::new("Pine", DataSize::Nibble, 0);
pub const DECIDUOUS: Layer = Layer::new("Deciduous", DataSize::Nibble, 0);
pub const SWAMP: Layer = Layer::new("Swamp", DataSize::Nibble, 0);
pub const JUNGLE: Layer = Layer::new("Jungle", DataSize::Nibble, 0);
pub const READ_ONLY: Layer = Layer::new("ReadOnly", DataSize::BitPerChunk, 0);
pub const SELECTION_BLOCK: Layer = Layer::new("SelectionBlock", DataSize::Bit, 0);
pub const SELECTION_CHUNK: Layer = Layer::new("SelectionChunk", DataSize::BitPerChunk, 0);
pub const NOT_PRESENT: Layer = Layer::new("NotPresent", DataSize::BitPerChunk, 0);
pub const NOT_PRESENT_BLOCK: Layer = Layer::new("NotPresentBlock", DataSize::Bit, 0);
pub const POPULATE: Layer = Layer::new("Populate", DataSize::BitPerChunk, 0);
pub const VOID: Layer = Layer::new("Void", DataSize::Bit, 0);

fn index(x: usize, y: usize) -> usize {
    assert!(x < SIZE && y < SIZE);
    x | (y << 7)
}

#[derive(Clone)]
enum Elevations {
    Standard { height: Vec<u16>, water: Vec<u8> },
    Tall { height: Vec<i32>, water: Vec<u16> },
}

/// Tile.getLayers traverses layerData before bitLayerData and sorts stably.
/// Retain each Java HashMap's bucket order, including insertion order within
/// a bucket and capacity after removal. Update only on membership changes.
#[derive(Clone)]
struct LayerKeys {
    mask: u32,
    keys: Vec<Layer>,
}
impl Default for LayerKeys {
    fn default() -> Self {
        Self {
            mask: 15,
            keys: Vec::new(),
        }
    }
}
impl LayerKeys {
    fn insert(&mut self, layer: Layer) {
        let hash = layer.spread();
        let mut mask = self
            .mask
            .max(crate::object_stream::map_mask(self.keys.len() + 1));
        // HashMap.treeifyBin resizes small tables on the ninth collision.
        if self.mask < 63
            && self.keys.len() >= 8
            && self
                .keys
                .iter()
                .filter(|k| k.spread() & self.mask == hash & self.mask)
                .count()
                >= 8
        {
            mask = self.mask * 2 + 1;
        }
        if mask != self.mask {
            self.mask = mask;
            self.keys.sort_by_key(|k| k.spread() & mask);
        }
        let pos = self
            .keys
            .partition_point(|k| k.spread() & mask <= hash & mask);
        self.keys.insert(pos, layer);
    }
}

#[derive(Clone)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
    min: i32,
    max: i32,
    // Garden seed objects belong to the tile, including while detached.
    pub(crate) seeds: crate::object_stream::Handle,
    elevations: Elevations,
    terrain: Vec<u8>,
    layers: BTreeMap<Layer, Vec<u8>>,
    layer_keys: [LayerKeys; 2],
}

impl Elevations {
    fn new(tall: bool) -> Self {
        if tall {
            Self::Tall {
                height: vec![0; AREA],
                water: vec![0; AREA],
            }
        } else {
            Self::Standard {
                height: vec![0; AREA],
                water: vec![0; AREA],
            }
        }
    }
}

impl Tile {
    pub fn new(x: i32, y: i32, min: i32, max: i32) -> Self {
        assert!((1..=65536).contains(&(i64::from(max) - i64::from(min))));
        let elevations = Elevations::new(max - min > 256);
        Self {
            x,
            y,
            min,
            max,
            seeds: Default::default(),
            elevations,
            terrain: vec![0; AREA],
            layers: BTreeMap::new(),
            layer_keys: Default::default(),
        }
    }
    pub fn build_limits(&self) -> (i32, i32) {
        (self.min, self.max)
    }
    /// Tile.setMinMaxHeight. A missing transform denotes HeightTransform.IDENTITY.
    /// Keep the terrain and layer buffers intact when the elevation width changes.
    pub fn set_min_max_height(
        &mut self,
        min: i32,
        max: i32,
        transform: Option<(f32, i32)>,
    ) -> crate::anvil::Result<()> {
        if !(1..=65536).contains(&(i64::from(max) - i64::from(min))) {
            return Err("invalid tile height range".into());
        }
        if self.build_limits() == (min, max) && transform.is_none() {
            return Ok(());
        }
        let old_min = self.min;
        let delta = old_min.wrapping_sub(min);
        let tall = max - min > 256;
        let changing = tall != matches!(self.elevations, Elevations::Tall { .. });
        let old = changing.then(|| std::mem::replace(&mut self.elevations, Elevations::new(tall)));
        self.min = min;
        self.max = max;
        for x in 0..SIZE {
            for y in 0..SIZE {
                let i = index(x, y);
                let (mut height, mut water) = match &old {
                    // The Java width conversion reads the short[] directly.
                    Some(Elevations::Tall { height, water }) => (
                        height[i] as f32 / 256.0 + old_min as f32,
                        old_min.wrapping_add(water[i] as i16 as i32),
                    ),
                    Some(Elevations::Standard { height, water }) => (
                        height[i] as f32 / 256.0 + old_min as f32,
                        old_min.wrapping_add(water[i] as i32),
                    ),
                    None => (
                        self.height(x, y) + delta as f32,
                        self.water_level(x, y).wrapping_add(delta),
                    ),
                };
                if let Some((factor, offset)) = transform {
                    height = height * factor + offset as f32;
                    water = round_height(water as f32 * factor + offset as f32);
                }
                self.set_height(x, y, height.clamp(min as f32, (max - 1) as f32));
                self.set_water_level(x, y, water.clamp(min, max - 1));
            }
        }
        Ok(())
    }
    pub fn raw_height(&self, x: usize, y: usize) -> i32 {
        let i = index(x, y);
        match &self.elevations {
            Elevations::Standard { height, .. } => height[i] as i32,
            Elevations::Tall { height, .. } => height[i],
        }
    }
    pub fn set_raw_height(&mut self, x: usize, y: usize, raw: i32) {
        let i = index(x, y);
        match &mut self.elevations {
            Elevations::Standard { height, .. } => height[i] = raw as u16,
            Elevations::Tall { height, .. } => height[i] = raw,
        }
    }
    pub fn height(&self, x: usize, y: usize) -> f32 {
        self.raw_height(x, y) as f32 / 256. + self.min as f32
    }
    pub fn int_height(&self, x: usize, y: usize) -> i32 {
        round_height(self.height(x, y))
    }
    pub fn set_height(&mut self, x: usize, y: usize, z: f32) {
        self.set_raw_height(x, y, ((z - self.min as f32) * 256.) as i32);
    }
    pub fn water_level(&self, x: usize, y: usize) -> i32 {
        let i = index(x, y);
        self.min.wrapping_add(match &self.elevations {
            Elevations::Standard { water, .. } => water[i] as i32,
            Elevations::Tall { water, .. } => water[i] as i32,
        })
    }
    // Tile.getFloodedCount compares raw levels. Its tall-water short is
    // signed here, whereas getWaterLevel masks the same short with 0xffff.
    pub(crate) fn flooded_cell(&self, x: usize, y: usize, lava: bool) -> bool {
        let i = index(x, y);
        let level = match &self.elevations {
            Elevations::Standard { water, .. } => i32::from(water[i]),
            Elevations::Tall { water, .. } => i32::from(water[i] as i16),
        };
        let height = self.raw_height(x, y) as f32 / 256.;
        level > round_height(height) && self.bit(FLOOD_WITH_LAVA, x, y) == lava
    }
    pub fn set_water_level(&mut self, x: usize, y: usize, z: i32) {
        let i = index(x, y);
        let raw = z.wrapping_sub(self.min);
        match &mut self.elevations {
            Elevations::Standard { water, .. } => water[i] = raw as u8,
            Elevations::Tall { water, .. } => water[i] = raw as u16,
        }
    }
    /// Raw painted biome IDs in row order. A missing buffer is entirely
    /// automatic, just as for individual getLayerValue(Biome) calls.
    pub(crate) fn painted_biomes(&self) -> &[u8] {
        self.layers
            .get(&BIOME)
            .map_or(&[BIOME.default; AREA], Vec::as_slice)
    }
    pub fn terrain_ordinals(&self) -> &[u8] {
        &self.terrain
    }
    pub fn terrain(&self, x: usize, y: usize) -> u8 {
        self.terrain[index(x, y)]
    }
    pub fn set_terrain(&mut self, x: usize, y: usize, ordinal: u8) {
        self.terrain[index(x, y)] = ordinal;
    }
    pub(crate) fn packed_layers(&self) -> impl Iterator<Item = (Layer, &[u8])> {
        self.layers().map(|key| (key, self.layers[&key].as_slice()))
    }
    /// Tile.readObject leaves the raw buffers intact. The caller validates
    /// array lengths and handles legacy build limit conversions separately.
    pub(crate) fn read_raw_elevations(&mut self, heights: &[u8], levels: &[u8]) {
        fn read_shorts(dst: &mut [u16], src: &[u8]) {
            for (n, bytes) in dst.iter_mut().zip(src.chunks_exact(2)) {
                *n = u16::from_be_bytes([bytes[0], bytes[1]]);
            }
        }
        match &mut self.elevations {
            Elevations::Standard { height, water } => {
                read_shorts(height, heights);
                water.copy_from_slice(levels);
            }
            Elevations::Tall { height, water } => {
                for (n, bytes) in height.iter_mut().zip(heights.chunks_exact(4)) {
                    *n = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                }
                read_shorts(water, levels);
            }
        }
    }
    pub(crate) fn read_terrain(&mut self, ordinals: &[u8]) {
        self.terrain.copy_from_slice(ordinals);
    }
    pub(crate) fn elevation_arrays(&self) -> [crate::object_stream::ArrayView<'_>; 2] {
        use crate::object_stream::ArrayView::*;
        match &self.elevations {
            Elevations::Standard { height, water } => [Shorts(height), Bytes(water)],
            Elevations::Tall { height, water } => [Ints(height), Shorts(water)],
        }
    }
    pub fn has_layer(&self, layer: Layer) -> bool {
        self.layers.contains_key(&layer)
    }
    pub fn layers(&self) -> impl Iterator<Item = Layer> + '_ {
        self.layer_keys
            .iter()
            .flat_map(|map| map.keys.iter().copied())
    }
    // JDK 17 HashMap.readObject ignores the capacity in the stream. It
    // adds one after dividing by loadFactor, before rounding up to a
    // power of two. At 12 entries this starts at 32, unlike a fresh map.
    pub(crate) fn prepare_layer_load(&mut self, numeric: usize, bits: usize) {
        for (map, len) in self.layer_keys.iter_mut().zip([numeric, bits]) {
            map.mask = (len * 4 / 3 + 1).next_power_of_two().max(16) as u32 - 1;
            map.keys.reserve(len);
        }
    }
    pub(crate) fn load_layer(
        &mut self,
        layer: Layer,
        mut data: Vec<u8>,
    ) -> crate::anvil::Result<()> {
        let len = layer.storage_len();
        if matches!(layer.size, DataSize::Bit | DataSize::BitPerChunk) {
            // BitSet omits trailing zero words, but can retain unused capacity.
            if data
                .get(len..)
                .is_some_and(|tail| tail.iter().any(|&b| b != 0))
            {
                return Err("bit layer exceeds tile".into());
            }
            data.resize(len, 0);
        } else if data.len() != len {
            return Err("invalid tile layer length".into());
        }
        self.put_layer(layer, data);
        Ok(())
    }
    fn put_layer(&mut self, layer: Layer, data: Vec<u8>) {
        if self.layers.insert(layer, data).is_none() {
            self.layer_keys[layer.map_index()].insert(layer);
        }
    }
    fn layer_buffer(&mut self, layer: Layer) -> &mut Vec<u8> {
        self.layers.entry(layer).or_insert_with(|| {
            self.layer_keys[layer.map_index()].insert(layer);
            layer.storage()
        })
    }
    /// Translate project-local keys together, including when IDs are swapped.
    pub fn remap_layers(&mut self, mapping: &BTreeMap<Layer, Layer>) {
        let mut data = std::mem::take(&mut self.layers);
        let maps = std::mem::take(&mut self.layer_keys);
        for (map, old) in self.layer_keys.iter_mut().zip(&maps) {
            map.mask = old.mask;
        }
        for key in maps.into_iter().flat_map(|map| map.keys) {
            self.put_layer(
                mapping.get(&key).copied().unwrap_or(key),
                data.remove(&key).unwrap(),
            );
        }
    }
    pub fn clear_layer(&mut self, layer: Layer) {
        if self.layers.remove(&layer).is_some() {
            self.layer_keys[layer.map_index()]
                .keys
                .retain(|&k| k != layer);
        }
    }
    /// Bit y in column x marks a painted candidate. Scan only eight bytes
    /// per row and leave the exporter's X-major random draw order intact.
    pub(crate) fn painted_columns(&self, layer: Layer, cx: i32, cy: i32) -> [u16; 16] {
        let mut columns = [0u16; 16];
        let Some(values) = self.layers.get(&layer) else {
            return columns;
        };
        let x = (cx & 7) as usize * 16;
        let y = (cy & 7) as usize * 16;
        for row in 0..16 {
            let start = index(x, y + row) / 2;
            let mut packed = u64::from_le_bytes(values[start..start + 8].try_into().unwrap());
            while packed != 0 {
                let col = packed.trailing_zeros() / 4;
                columns[col as usize] |= 1 << row;
                packed &= !(15 << (4 * col));
            }
        }
        columns
    }

    /// Resolve the packed layer once for a scan within this tile.
    pub(crate) fn layer_reader(&self, layer: Layer) -> Option<impl Fn(usize, usize) -> u8 + '_> {
        let values = self.layers.get(&layer)?;
        Some(move |x, y| {
            let (offset, shift, mask) = layer.address(x, y);
            (values[offset] >> shift) & mask
        })
    }
    pub fn value(&self, layer: Layer, x: usize, y: usize) -> u8 {
        let (offset, shift, mask) = layer.address(x, y);
        self.layers
            .get(&layer)
            .map_or(layer.default, |values| (values[offset] >> shift) & mask)
    }
    pub fn set_value(&mut self, layer: Layer, x: usize, y: usize, value: u8) {
        self.write_layer_value(layer, x, y, value);
    }
    /// Tile.setLayerValue allocates the packed buffer before checking the
    /// supplied range. Scripts catching the exception can see that layer,
    /// but no layerDataChanged event is delivered for the failed write.
    pub(crate) fn write_script_value(
        &mut self,
        layer: Layer,
        x: usize,
        y: usize,
        value: i32,
    ) -> Result<bool, String> {
        let (_, _, mask) = layer.address(x, y);
        if !(0..=i32::from(mask)).contains(&value) {
            self.include_layer(layer);
            let size = match layer.size {
                DataSize::Nibble => "nibble",
                DataSize::Byte => "byte",
                _ => "bit",
            };
            return Err(format!("Illegal value {value} for {size} sized layer"));
        }
        Ok(self.write_layer_value(layer, x, y, value as u8))
    }
    /// Whether Tile.setLayerValue would notify its listeners. Writing the
    /// default to a missing buffer is the one case which skips notification.
    pub fn write_layer_value(&mut self, layer: Layer, x: usize, y: usize, value: u8) -> bool {
        let (offset, shift, mask) = layer.address(x, y);
        assert!(value <= mask);
        if value == layer.default && !self.layers.contains_key(&layer) {
            return false;
        }
        let byte = &mut self.layer_buffer(layer)[offset];
        *byte = (*byte & !(mask << shift)) | (value << shift);
        true
    }
    pub fn bit(&self, layer: Layer, x: usize, y: usize) -> bool {
        assert!(matches!(layer.size, DataSize::Bit | DataSize::BitPerChunk));
        self.value(layer, x, y) != 0
    }
    pub fn clear_layer_at(&mut self, layer: Layer, x: usize, y: usize) {
        self.set_value(layer, x, y, layer.default)
    }
    pub(crate) fn include_layer(&mut self, key: Layer) {
        self.layer_buffer(key);
    }
    /// FlatteningDimension.FlatteningTile snapshots a source index per chunk.
    /// A lower read-only chunk overrides even a present higher chunk. The
    /// final tile is only a fallback, so its flags never override a selection.
    pub fn flattening_sources(tiles: &[&Self]) -> [usize; 64] {
        let last = tiles.len() - 1;
        std::array::from_fn(|i| {
            let (x, y) = ((i >> 3) << 4, (i & 7) << 4);
            let mut owner = last;
            for (index, tile) in tiles[..last].iter().enumerate() {
                if tile.bit(READ_ONLY, x, y) {
                    return index;
                }
                if owner == last && !tile.bit(NOT_PRESENT, x, y) {
                    owner = index;
                }
            }
            owner
        })
    }

    /// FlatteningTile exposes the union of layer keys, even where a
    /// higher-priority tile supplies all values for a particular chunk.
    pub(crate) fn overlay_detail(&mut self, detail: &Tile) {
        let owners = Self::flattening_sources(&[detail, self]);
        self.overlay_chunks(detail, |index| owners[index] == 0);
    }
    pub(crate) fn overlay_chunks(&mut self, detail: &Tile, selected: impl Fn(usize) -> bool) {
        for key in detail.layers() {
            self.include_layer(key);
        }
        for cx in 0..8 {
            for cy in 0..8 {
                let (x, y) = (cx * 16, cy * 16);
                if !selected(cx * 8 + cy) {
                    continue;
                }
                for u in x..x + 16 {
                    for v in y..y + 16 {
                        self.set_raw_height(u, v, detail.raw_height(u, v));
                        self.set_water_level(u, v, detail.water_level(u, v));
                        self.set_terrain(u, v, detail.terrain(u, v));
                    }
                }
                // Each 16-block row starts on a byte boundary for all
                // per-block storage formats. Missing layers use their defaults.
                for (&key, data) in &mut self.layers {
                    let src = detail.layers.get(&key);
                    if key.size == DataSize::BitPerChunk {
                        let mask = 1 << cx;
                        data[cy] = (data[cy] & !mask) | src.map_or(0, |bits| bits[cy] & mask);
                        continue;
                    }
                    let width = data.len() / SIZE / 8;
                    let default = key.default_byte();
                    for row in y..y + 16 {
                        let start = key.address(x, row).0;
                        let bytes = start..start + width;
                        if let Some(src) = src {
                            data[bytes.clone()].copy_from_slice(&src[bytes]);
                        } else {
                            data[bytes].fill(default);
                        }
                    }
                }
            }
        }
    }
    pub fn chunk_present(&self, x: usize, y: usize) -> bool {
        !self.bit(READ_ONLY, x, y) && !self.bit(NOT_PRESENT, x, y)
    }
}

// Tile.transform rotates around the boundary between block -1 and 0.
// Complementing an i32 implements -v-1, including at Java's integer limits.
impl Tile {
    pub fn transformed(
        &self,
        stream: &mut crate::object_stream::Stream,
        turns: u8,
        dx: i32,
        dy: i32,
    ) -> crate::anvil::Result<Self> {
        use crate::object_stream::Field::Number;
        if turns > 3 || (turns != 0 && (dx != 0 || dy != 0)) {
            return Err("Expected a quarter turn rotation or translation".into());
        }
        let transform = |x: i32, y: i32| match turns {
            1 => (!y, x),
            2 => (!x, !y),
            3 => (y, !x),
            _ => (x.wrapping_add(dx), y.wrapping_add(dy)),
        };
        let (x, y) = transform(self.x << 7, self.y << 7);
        let mut out = if turns == 0 {
            Self {
                x: x >> 7,
                y: y >> 7,
                ..self.clone()
            }
        } else {
            let mut target = Self::new(x >> 7, y >> 7, self.min, self.max);
            let local = |u: usize, v: usize| {
                let (a, b) = transform(u as i32, v as i32);
                (a as usize & (SIZE - 1), b as usize & (SIZE - 1))
            };
            for v in 0..SIZE {
                for u in 0..SIZE {
                    let (a, b) = local(u, v);
                    target.set_raw_height(a, b, self.raw_height(u, v));
                    target.set_water_level(a, b, self.water_level(u, v));
                    target.set_terrain(a, b, self.terrain(u, v));
                }
            }
            // Skip defaults even if a painted layer was later cleared.
            for (layer, bytes) in self.packed_layers() {
                let step = if layer.size == DataSize::BitPerChunk {
                    16
                } else {
                    1
                };
                for v in (0..SIZE).step_by(step) {
                    for u in (0..SIZE).step_by(step) {
                        let (offset, shift, mask) = layer.address(u, v);
                        let value = (bytes[offset] >> shift) & mask;
                        if value != layer.default {
                            let (a, b) = local(u, v);
                            target.set_value(layer, a, b, value);
                        }
                    }
                }
            }
            target
        };
        // Java copies the seed set shallowly. Seed.transform mutates each
        // shared location, leaving its vertical coordinate unchanged.
        out.seeds = if self.seeds == Default::default() {
            self.seeds
        } else {
            stream.copy_object(self.seeds)?
        };
        for seed in stream.set_elements(self.seeds)? {
            let pos = stream.reference(seed, "location");
            let x = stream.number(pos, "x").ok_or("missing seed x")? as i32;
            let y = stream.number(pos, "y").ok_or("missing seed y")? as i32;
            let (a, b) = transform(x, y);
            stream.set_field(pos, "x", Number(a.into()))?;
            stream.set_field(pos, "y", Number(b.into()))?;
        }
        Ok(out)
    }
}

impl Tile {
    /// Floor dimensions use the inverse of the tunnel's per-block mask.
    pub fn floor_mask(&self, layer: Layer) -> Vec<u8> {
        self.layers.get(&layer).map_or_else(
            || vec![255; AREA / 8],
            |data| data.iter().map(|b| !b).collect(),
        )
    }
    pub fn update_floor_mask(&mut self, mask: Vec<u8>) -> (bool, bool) {
        let any = mask.iter().any(|&b| b != 255);
        let changed = self
            .layers
            .get(&NOT_PRESENT_BLOCK)
            .map_or_else(|| mask.iter().any(|&b| b != 0), |old| old != &mask);
        if changed {
            self.put_layer(NOT_PRESENT_BLOCK, mask);
        }
        (any, changed)
    }
}

impl Tile {
    /// Tile.bufferChanged categories in the order consumed by undo.js.
    pub(crate) fn changed_buffers(&self, old: &Self) -> u8 {
        let (height, water) = match (&self.elevations, &old.elevations) {
            (
                Elevations::Standard {
                    height: h,
                    water: w,
                },
                Elevations::Standard {
                    height: a,
                    water: b,
                },
            ) => (h != a, w != b),
            (
                Elevations::Tall {
                    height: h,
                    water: w,
                },
                Elevations::Tall {
                    height: a,
                    water: b,
                },
            ) => (h != a, w != b),
            _ => (true, true),
        };
        let limits = self.build_limits() != old.build_limits();
        let mut mask = u8::from(height || limits)
            | (u8::from(self.terrain != old.terrain) << 1)
            | (u8::from(water || limits) << 2)
            | (u8::from(self.seeds != old.seeds) << 5);
        for layer in self.layers.keys().chain(old.layers.keys()) {
            if self.layers.get(layer) != old.layers.get(layer) {
                mask |= if matches!(layer.size, DataSize::Bit | DataSize::BitPerChunk) {
                    8
                } else {
                    16
                };
                if mask & 24 == 24 {
                    break;
                }
            }
        }
        mask
    }
}
