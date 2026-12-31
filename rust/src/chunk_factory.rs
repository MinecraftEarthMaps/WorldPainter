// SPDX-License-Identifier: GPL-3.0-or-later
//! Block-based WorldPainterChunkFactory. Dimension coordinates are (x,y,z);
//! output chunks use Minecraft (x,y,z), with Y as the vertical axis.
use crate::{
    anvil::Result,
    dimension::{Dimension, Realm},
    perlin::PerlinNoise,
    random::Random,
    terrain::Terrain,
    tile::{self, Layer, Tile},
};

pub type MaterialId = u16;

#[derive(Clone, Copy)]
pub struct Sample {
    pub terrain: Terrain,
    pub x: i32,
    pub y: i32,
    pub z: f32,
    pub surface: i32,
}

/// Vertical sampling plan shared by region exports and script-supplied chunks.
#[derive(Clone, Copy)]
pub struct TerrainColumn {
    pub base: i32,
    pub boundary: i32,
    pub max: i32,
    pub height: f32,
    pub surface: i32,
    pub water: i32,
    pub offset: i32,
}

/// Keep the Java overload until the sample reaches the terrain implementation.
pub enum TerrainLevel {
    Integer(i32),
    Float(f32),
}

pub enum ColumnBlock {
    Fluid,
    Terrain {
        level: TerrainLevel,
        surface: i32,
        double_slab: bool,
    },
}

impl TerrainColumn {
    pub fn blocks(self, top: bool) -> impl Iterator<Item = (i32, ColumnBlock)> {
        let Self {
            base,
            boundary,
            max,
            height,
            surface,
            water,
            offset,
        } = self;
        let range = if top {
            base.max(boundary + 1)..=surface.max(water).min(max - 1)
        } else {
            base..=boundary.min(max - 1)
        };
        range.map(move |z| {
            let block = if top && z > surface {
                ColumnBlock::Fluid
            } else {
                let precise = top && z == surface && offset == 0;
                ColumnBlock::Terrain {
                    level: if precise {
                        TerrainLevel::Float(height)
                    } else {
                        TerrainLevel::Integer(z.wrapping_add(offset))
                    },
                    surface: surface.wrapping_add(offset),
                    double_slab: top && z == surface && water <= surface && height > surface as f32,
                }
            };
            (z, block)
        })
    }
}

#[derive(Clone, Copy)]
pub struct Materials {
    pub air: MaterialId,
    pub bedrock: MaterialId,
    pub water: MaterialId,
    pub lava: MaterialId,
    pub sugar_cane: MaterialId,
}

/// A terrain palette owns the platform-specific states and procedural materials.
pub trait TerrainPalette {
    /// A constant result for every integer level strictly below the surface.
    /// Procedural and stateful samplers must keep their individual calls.
    fn fixed_subsurface(&mut self, _terrain: Terrain) -> Result<Option<MaterialId>> {
        Ok(None)
    }
    fn stored(&self, id: MaterialId) -> MaterialId {
        id
    }
    fn materials(&self) -> Materials;
    fn properties(&self, id: MaterialId) -> crate::block_properties::Properties;
    fn with_property(&mut self, id: MaterialId, key: &str, value: &str) -> Result<MaterialId>;
    fn cover_layers(&mut self, id: MaterialId, layers: u8) -> Result<MaterialId> {
        self.with_property(id, "layers", &layers.to_string())
    }
    fn material(&mut self, point: Sample) -> Result<MaterialId>;
    /// Floors and the parent dimension share block IDs but can have different terrain seeds.
    fn material_at_seed(&mut self, _seed: i64, point: Sample) -> Result<MaterialId> {
        self.material(point)
    }
    fn material_at_integer(
        &mut self,
        seed: i64,
        terrain: Terrain,
        x: i32,
        y: i32,
        z: i32,
        surface: i32,
    ) -> Result<MaterialId> {
        self.material_at_seed(
            seed,
            Sample {
                terrain,
                x,
                y,
                z: z as f32,
                surface,
            },
        )
    }
    fn solid(&self, id: MaterialId) -> bool;
    fn supports_cane(&self, id: MaterialId) -> bool;
    fn surface_object(
        &mut self,
        point: Sample,
        water_depth: i32,
    ) -> Result<Vec<Option<MaterialId>>>;
    fn surface_object_at_seed(
        &mut self,
        _seed: i64,
        point: Sample,
        water_depth: i32,
    ) -> Result<Vec<Option<MaterialId>>> {
        self.surface_object(point, water_depth)
    }
    fn submerged(&mut self, id: MaterialId) -> Result<Option<MaterialId>> {
        let info = self.properties(id);
        if info.contains_water {
            Ok(Some(id))
        } else if info.waterloggable {
            self.with_property(id, "waterlogged", "true").map(Some)
        } else {
            Ok(None)
        }
    }
    fn pattern_height(&self, _terrain: Terrain) -> Option<i32> {
        None
    }
    fn double_slab(&mut self, id: MaterialId) -> Result<MaterialId> {
        Ok(id)
    }
}

/// All 256 vertical columns in x + 16 * z order. A single allocation
/// keeps adjacent columns together while retaining contiguous height slices.
#[derive(Clone, Default)]
pub struct Columns(Vec<MaterialId>);

impl Columns {
    pub fn filled(height: usize, id: MaterialId) -> Self {
        Self(vec![id; height * 256])
    }
    pub(crate) fn from_blocks(blocks: Vec<MaterialId>) -> Self {
        assert!(blocks.len() % 256 == 0);
        Self(blocks)
    }
    pub(crate) fn into_blocks(self) -> Vec<MaterialId> {
        self.0
    }
    pub fn height(&self) -> usize {
        self.0.len() / 256
    }
    pub fn iter(&self) -> std::slice::ChunksExact<'_, MaterialId> {
        self.0.chunks_exact(self.height().max(1))
    }
    pub fn iter_mut(&mut self) -> std::slice::ChunksExactMut<'_, MaterialId> {
        let height = self.height();
        self.0.chunks_exact_mut(height.max(1))
    }
}
impl std::ops::Index<usize> for Columns {
    type Output = [MaterialId];
    fn index(&self, i: usize) -> &Self::Output {
        let h = self.height();
        &self.0[i * h..][..h]
    }
}
impl std::ops::IndexMut<usize> for Columns {
    fn index_mut(&mut self, i: usize) -> &mut Self::Output {
        let h = self.height();
        &mut self.0[i * h..][..h]
    }
}

#[derive(Clone)]
pub struct Chunk {
    pub x: i32,
    pub z: i32,
    pub min: i32,
    pub max: i32,
    pub columns: Columns,
    pub heights: [i32; 256],
    pub biomes: Vec<[u8; 16]>,
    pub terrain_populated: bool,
    pub nbt: crate::mc118::ChunkData,
    pub land_area: u16,
    pub water_area: u16,
}
impl Chunk {
    /// BiomeUtils writes a 4x4x4 cell. InvertedChunk reflects the cell's
    /// bottom block before converting back to a biome coordinate.
    pub(crate) fn set_volume_biome(&mut self, x: i32, y: i32, z: i32, id: u8, name: Option<&str>) {
        let level = if let Some(view) = &self.nbt.ceiling {
            let Some(cell) = view.reflection.biome(z >> 2, self.nbt.named_biomes, true) else {
                return;
            };
            cell
        } else if (self.min..self.max).contains(&z) {
            z >> 2
        } else {
            return;
        };
        let level = (level - (self.min >> 2)) as usize;
        let cell = ((x & 15) / 4 + (y & 12)) as usize;
        if let Some(sections) = &mut self.nbt.biome_sections {
            let section = level / 4;
            if !sections[section] {
                sections[section] = true;
                // MC118AnvilChunk sets the entire section to the first
                // named biome. MC115AnvilChunk allocates a zeroed int array.
                if self.nbt.named_biomes {
                    let first = section * 4;
                    self.biomes[first..first + 4].fill([id; 16]);
                    if let Some(name) = name {
                        for i in section * 64..section * 64 + 64 {
                            self.nbt.biome_names.insert(i as i32, name.to_owned());
                        }
                    }
                    return;
                }
            }
        }
        let key = (level * 16 + cell) as i32;
        let section = level / 4;
        if self.nbt.named_biomes && !self.nbt.expanded_biomes.contains(&section) {
            // A mixed initial section already needs a cube. If it ever
            // becomes uniform, at least one cell must have changed name.
            let previous = self.nbt.biome_name(key, self.biomes[level][cell]);
            if previous != crate::mc118::modern_id(id).or(name) {
                self.nbt.expanded_biomes.push(section);
            }
        }
        self.biomes[level][cell] = id;
        if let Some(name) = name {
            let entry = self.nbt.biome_names.entry(key).or_default();
            if entry != name {
                name.clone_into(entry);
            }
        } else if !self.nbt.biome_names.is_empty() {
            self.nbt.biome_names.remove(&key);
        }
    }

    pub fn column_mut(&mut self, x: usize, z: usize) -> &mut [MaterialId] {
        assert!(x < 16 && z < 16);
        &mut self.columns[x + z * 16]
    }
    pub fn material(&self, x: usize, y: i32, z: usize) -> MaterialId {
        assert!(x < 16 && z < 16 && (self.min..self.max).contains(&y));
        self.columns[x + z * 16][(y - self.min) as usize]
    }
    pub fn render_object(
        &mut self,
        idx: usize,
        y: i32,
        object: &[Option<MaterialId>],
        palette: &mut dyn TerrainPalette,
    ) -> Result<()> {
        if y < self.min || i64::from(y) + object.len() as i64 >= i64::from(self.max) {
            return Ok(());
        }
        let limit = self.write_limit();
        let col = &mut self.columns[idx];
        for (dy, block) in object.iter().enumerate() {
            if y + dy as i32 >= limit {
                break;
            }
            if let Some(id) = *block {
                let existing = &mut col[(y - self.min) as usize + dy];
                if palette.properties(*existing).water {
                    if let Some(submerged) = palette.submerged(id)? {
                        self.nbt.replace_block(
                            self.min,
                            y + dy as i32,
                            existing,
                            palette.stored(submerged),
                        );
                    }
                } else {
                    self.nbt
                        .replace_block(self.min, y + dy as i32, existing, palette.stored(id));
                }
            }
        }
        Ok(())
    }
}

dyn_clone::clone_trait_object!(FirstPassLayerExporter);
pub trait FirstPassLayerExporter: dyn_clone::DynClone + Send {
    fn layer(&self) -> Layer;
    fn priority(&self) -> i32;
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        crate::layer_order::LayerOrder::builtin(
            self.priority(),
            self.export_index(),
            Some(self.layer()),
        )
    }
    fn export_index(&self) -> Option<i32> {
        None
    }
    fn apply_everywhere(&self) -> bool;
    fn render_above(
        &mut self,
        d: &Dimension,
        t: &Tile,
        c: &mut Chunk,
        p: &mut dyn TerrainPalette,
        _bottoms: &[i32; 256],
    ) -> Result<()> {
        self.render(d, t, c, p)
    }
    fn render(
        &mut self,
        d: &Dimension,
        tile: &Tile,
        chunk: &mut Chunk,
        palette: &mut dyn TerrainPalette,
    ) -> Result<()>;
}

/// Tile.doGetLayers and FloatingLayerExporter both build a TreeSet.
/// Pick a representative only among exporters active on this tile.
pub(crate) fn render_tile_layers(
    exporters: &mut [Box<dyn FirstPassLayerExporter + '_>],
    tile: &Tile,
    mut render: impl FnMut(&mut dyn FirstPassLayerExporter) -> Result<()>,
) -> Result<()> {
    for group in exporters.chunk_by_mut(|a, b| a.order().compare(b.order()).is_eq()) {
        // TreeSet(additionalLayers) takes precedence. Equal painted
        // layers are then encountered in Tile.getLayers order.
        let selected = if let [only] = group {
            (only.apply_everywhere() || tile.has_layer(only.layer())).then_some(0)
        } else {
            group.iter().position(|e| e.apply_everywhere()).or_else(|| {
                tile.layers()
                    .find_map(|key| group.iter().position(|e| e.layer() == key))
            })
        };
        if let Some(index) = selected {
            render(group[index].as_mut())?;
        }
    }
    Ok(())
}

pub(crate) enum ColumnMode {
    Surface,
    CaveFloor,
    Floating(i32),
}
#[derive(Clone)]
pub struct WorldPainterChunkFactory<'a> {
    pub dimension: &'a Dimension,
    pub roof: Option<MaterialId>,
    pub top_relative: bool,
    pub subsurface_relative: bool,
    pub supports_population: bool,
    pub(crate) mc_region: bool,
    pub(crate) column_biomes: bool,
    pub(crate) numbered_biomes: bool,
    pub(crate) named_biomes: bool,
    pub(crate) custom_biomes: Option<&'a std::collections::HashMap<u8, String>>,
    pub max_height: i32,
    cane: PerlinNoise,
    pub(crate) exporters: Vec<Box<dyn FirstPassLayerExporter + 'a>>,
}

pub fn sugar_cane_field(noise: &PerlinNoise, x: i32, y: i32) -> bool {
    let z = y & 15;
    noise.scaled(x, y, z, 4.099, 4.099) * noise.sample(x, y, z) > 0.06643391
}

impl<'a> WorldPainterChunkFactory<'a> {
    pub fn new(dimension: &'a Dimension) -> Self {
        Self {
            dimension,
            roof: None,
            top_relative: dimension.top_relative,
            subsurface_relative: dimension.subsurface_relative,
            supports_population: false,
            mc_region: false,
            column_biomes: false,
            numbered_biomes: false,
            named_biomes: true,
            custom_biomes: None,
            max_height: dimension.build_limits().1,
            cane: PerlinNoise::new(dimension.seed().wrapping_add(127411424)),
            exporters: vec![],
        }
    }
    pub(crate) fn chunk_data(&self) -> crate::mc118::ChunkData {
        // Anvil chunk constructors set LightPopulated/isLightOn even when
        // the exporter is asked to skip one or both lighting calculations.
        crate::mc118::ChunkData {
            light_on: !self.mc_region,
            named_biomes: self.named_biomes,
            ..Default::default()
        }
    }
    pub fn add_exporter(&mut self, exporter: Box<dyn FirstPassLayerExporter + 'a>) {
        self.exporters.push(exporter);
        self.exporters.sort_by(|a, b| a.order().compare(b.order()));
    }
    fn copy_biomes(&self, d: &Dimension, c: &mut Chunk) -> Result<()> {
        if d.inverted || self.mc_region {
            return Ok(());
        }
        let default = match d.realm {
            Realm::Normal => 1,
            Realm::Nether => 8,
            Realm::End => 9,
        };
        let x0 = c.x * 16;
        let y0 = c.z * 16;
        if self.numbered_biomes {
            c.nbt.column_ids = Some(Box::new(std::array::from_fn(|i| {
                let (x, z) = (x0 + (i % 16) as i32, y0 + (i / 16) as i32);
                match d.value(tile::BIOME, x, z) {
                    255 => d.auto_biome(x, z, default),
                    v => v,
                }
            })));
            return Ok(());
        }
        // The 1.15 platform requests 2D samples, but MC115AnvilChunk
        // implements only set3DBiome. BiomeUtils fills the vertical column
        // on every write, leaving the final (3,3) sample in each 4x4 cell.
        if self.column_biomes {
            for x in 0..4 {
                for z in 0..4 {
                    let (a, b) = (x0 + x * 4 + 3, y0 + z * 4 + 3);
                    let id = match d.value(tile::BIOME, a, b) {
                        255 => d.auto_biome(a, b, default),
                        v => v,
                    };
                    for cells in &mut c.biomes {
                        cells[(x + 4 * z) as usize] = id;
                    }
                }
            }
            return Ok(());
        }
        // WorldPainterChunkFactory samples the first 4x4 square for the
        // underground transition and rounds towards zero in units of four.
        let split = d.underground_biome.map(|_| {
            (0..16)
                .map(|j| {
                    let (x, y) = (x0 + j / 4, y0 + j % 4);
                    let h = d.int_height_at(x, y).unwrap();
                    h.wrapping_sub(d.top_layer.depth(x, y, h))
                })
                .min()
                .unwrap()
                / 4
        });
        let below = split.map_or(0, |level| {
            (level - c.min.div_euclid(4)).clamp(0, c.biomes.len() as i32) as usize
        });
        let mut resolve = |id: u8| -> Result<()> {
            let Some(registry) = self.custom_biomes else {
                return Ok(());
            };
            if self.named_biomes && crate::mc118::modern_id(id).is_none() {
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    c.nbt.surface_names.entry(id)
                {
                    let name = registry.get(&id).ok_or_else(|| {
                        format!("unregistered biome {id} in chunk {}, {}", c.x, c.z)
                    })?;
                    entry.insert(name.clone());
                }
            }
            Ok(())
        };
        let (underground, surface) = c.biomes.split_at_mut(below);
        if let Some(id) = d.underground_biome.filter(|_| !underground.is_empty()) {
            resolve(id)?;
            underground.fill([id; 16]);
        }
        if !surface.is_empty() {
            let mut layer = [0; 16];
            for x in 0..4 {
                for y in 0..4 {
                    let id = d.most_prevalent_biome(c.x * 4 + x, c.z * 4 + y, default);
                    resolve(id)?;
                    layer[(x + 4 * y) as usize] = id;
                }
            }
            surface.fill(layer);
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_column(
        &self,
        d: &Dimension,
        tile: &Tile,
        chunk: &mut Chunk,
        [u, v]: [usize; 2],
        mode: ColumnMode,
        random: &mut Random,
        palette: &mut dyn TerrainPalette,
    ) -> Result<()> {
        let (min, max) = (chunk.min, chunk.max);
        let normal = matches!(mode, ColumnMode::Surface);
        let only_solid = matches!(mode, ColumnMode::CaveFloor);
        let bottom = match mode {
            ColumnMode::Floating(z) => z,
            _ => min,
        };
        let (x, y) = (tile.x * 128 + u as i32, tile.y * 128 + v as i32);
        let idx = (u & 15) + (v & 15) * 16;
        let ids = palette.materials();
        let h = tile.int_height(u, v);
        let water = tile.water_level(u, v);
        let flooded = water > h;
        let lava = flooded && tile.bit(tile::FLOOD_WITH_LAVA, u, v);
        if normal && flooded {
            chunk.water_area += 1;
        } else if normal {
            chunk.land_area += 1;
        }
        let terrain = Terrain(tile.terrain(u, v));
        let point = Sample {
            terrain,
            x,
            y,
            z: tile.height(u, v),
            surface: h,
        };
        let limit = chunk.write_limit();
        let col = &mut chunk.columns[idx];
        if normal && !d.bottomless {
            col[0] = ids.bedrock;
        }
        let base = bottom.max(min + i32::from(!d.bottomless));
        let boundary = d.top_layer.subsurface(x, y, h, |a, b| {
            if (a >> 7, b >> 7) == (tile.x, tile.y) {
                Some(tile.int_height((a & 127) as usize, (b & 127) as usize))
            } else {
                d.int_height_at(a, b)
            }
        });
        let offset = |terrain, relative: bool| {
            if relative {
                palette
                    .pattern_height(terrain)
                    .map_or(0, |size| size - 1 - h)
            } else {
                0
            }
        };
        let sub = offset(d.subsurface, self.subsurface_relative);
        let top = offset(terrain, self.top_relative);
        for (is_top, source, offset) in [(false, d.subsurface, sub), (true, terrain, top)] {
            if only_solid && !is_top {
                continue;
            }
            // Both integer arguments receive the same pattern offset, so
            // their wrapping difference is z - h throughout this span.
            let last = boundary.min(max - 1);
            if !is_top && base <= last && last < h && h.checked_sub(base).is_some() {
                if let Some(id) = palette.fixed_subsurface(source)? {
                    let stored = palette.stored(id);
                    // Keep replace_block's section history for writes of air.
                    if stored != ids.air {
                        let end = (last + 1).min(limit);
                        if base < end {
                            col[(base - min) as usize..(end - min) as usize].fill(stored);
                        }
                        continue;
                    }
                }
            }
            let column = TerrainColumn {
                base,
                boundary,
                max,
                height: point.z,
                surface: h,
                water,
                offset,
            };
            for (z, block) in column.blocks(is_top) {
                if only_solid && !palette.solid(col[(z - min) as usize]) {
                    continue;
                }
                // Fluids form the tail of the top pass. Keep the write limit
                // and the per-block history for cave floors and stored air.
                if !only_solid && matches!(block, ColumnBlock::Fluid) {
                    let fluid = palette.stored(if lava { ids.lava } else { ids.water });
                    if fluid != 0 {
                        let end = water.min(max - 1).min(limit - 1);
                        if z <= end {
                            col[(z - min) as usize..=(end - min) as usize].fill(fluid);
                        }
                        break;
                    }
                }
                let id = match block {
                    ColumnBlock::Fluid if lava => ids.lava,
                    ColumnBlock::Fluid => ids.water,
                    ColumnBlock::Terrain {
                        level,
                        surface,
                        double_slab,
                    } => {
                        let id = match level {
                            TerrainLevel::Integer(level) => palette.material_at_integer(
                                d.seed(),
                                source,
                                x,
                                y,
                                level,
                                surface,
                            )?,
                            TerrainLevel::Float(level) => palette.material_at_seed(
                                d.seed(),
                                Sample {
                                    terrain: source,
                                    z: level,
                                    surface,
                                    ..point
                                },
                            )?,
                        };
                        if double_slab {
                            palette.double_slab(id)?
                        } else {
                            id
                        }
                    }
                };
                if z < limit {
                    chunk.nbt.replace_block(
                        min,
                        z,
                        &mut col[(z - min) as usize],
                        palette.stored(id),
                    );
                }
            }
        }
        if !only_solid && !lava && (min..max).contains(&h) {
            let eligible = matches!(
                terrain,
                Terrain::GRASS | Terrain::DESERT | Terrain::RED_DESERT | Terrain::BEACHES
            );
            let object = if !flooded
                && eligible
                && sugar_cane_field(&self.cane, x, y)
                && adjacent_water(tile, u, v, h)
                && random.bounded(5) > 0
                && palette.supports_cane(col[(h - min) as usize])
            {
                vec![Some(ids.sugar_cane); random.bounded(3) as usize + 1]
            } else {
                palette.surface_object_at_seed(d.seed(), point, (water - h).max(0))?
            };
            chunk.render_object(idx, h + 1, &object, palette)?;
        }
        if normal {
            chunk.heights[idx] = (h.max(water) + 1).min(max - 1);
        }
        Ok(())
    }
    pub fn create_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        palette: &mut dyn TerrainPalette,
    ) -> Result<Option<Chunk>> {
        self.create_chunk_in(self.dimension, cx, cz, palette, None)
    }
    pub(crate) fn create_chunk_in(
        &mut self,
        d: &Dimension,
        cx: i32,
        cz: i32,
        palette: &mut dyn TerrainPalette,
        mut stats: Option<&mut crate::export::ExportStats>,
    ) -> Result<Option<Chunk>> {
        use crate::export::ExportStage;
        use std::time::Instant;
        let Some(tile) = d.tile(cx >> 3, cz >> 3) else {
            return Ok(None);
        };
        let (ox, oy) = (((cx & 7) * 16) as usize, ((cz & 7) * 16) as usize);
        if !tile.chunk_present(ox, oy) {
            return Ok(None);
        }
        let (min, limit) = d.build_limits();
        let max = self.max_height.min(limit);
        if max <= min {
            return Err("Empty build range".into());
        }
        let ids = palette.materials();
        let start = stats.as_ref().map(|_| Instant::now());
        let mut chunk = Chunk {
            x: cx,
            z: cz,
            min,
            max,
            columns: Columns::filled((max - min) as usize, ids.air),
            heights: [min; 256],
            biomes: vec![[0; 16]; ((max - 1).div_euclid(4) - min.div_euclid(4) + 1) as usize],
            terrain_populated: !(self.supports_population
                && (d.populate || tile.bit(tile::POPULATE, ox, oy))),
            nbt: self.chunk_data(),
            land_area: 0,
            water_area: 0,
        };
        self.copy_biomes(d, &mut chunk)?;
        let mut random = Random::new(d.seed().wrapping_add((ox * 3 + oy * 5) as i64));
        for dx in 0..16 {
            for dy in 0..16 {
                let (u, v) = (ox + dx, oy + dy);
                let idx = dx + dy * 16;
                if !tile.bit(tile::VOID, u, v) {
                    self.apply_column(
                        d,
                        tile,
                        &mut chunk,
                        [u, v],
                        ColumnMode::Surface,
                        &mut random,
                        palette,
                    )?;
                }
                if let Some(roof) = self.roof {
                    chunk.columns[idx][(max - min - 1) as usize] = roof;
                    chunk.heights[idx] = max - 1;
                }
            }
        }
        if let (Some(stats), Some(start)) = (stats.as_deref_mut(), start) {
            stats.record(ExportStage::Terrain, start.elapsed());
        }
        render_tile_layers(&mut self.exporters, tile, |exporter| {
            let start = stats.as_ref().map(|_| Instant::now());
            exporter.render(d, tile, &mut chunk, palette)?;
            if let (Some(stats), Some(start)) = (stats.as_deref_mut(), start) {
                stats.record(ExportStage::Layer(exporter.layer()), start.elapsed());
            }
            Ok(())
        })?;
        Ok(Some(chunk))
    }
}

fn adjacent_water(tile: &Tile, x: usize, y: usize, height: i32) -> bool {
    [(-1, 0), (1, 0), (0, -1), (0, 1)]
        .into_iter()
        .any(|(dx, dy)| {
            let (a, b) = ((x as i32 + dx) as usize, (y as i32 + dy) as usize);
            a < tile::SIZE
                && b < tile::SIZE
                && tile.water_level(a, b) == height
                && !tile.bit(tile::FLOOD_WITH_LAVA, a, b)
                && !tile.bit(tile::FROST, a, b)
                && tile.int_height(a, b) < height
        })
}
