// SPDX-License-Identifier: GPL-3.0-or-later
//! Rectangular vanilla MC Earth Maps raster exporter. All y indices start at -64.
mod light;
mod noise;
mod plants;
mod resources;
mod trees;
use fastnbt::{nbt, Value};
use flate2::{
    write::{GzEncoder, ZlibEncoder},
    Compression,
};
use std::{
    fs::{self, File},
    io::{BufReader, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tiff::decoder::{Decoder, DecodingResult};
use wp_slope::anvil::{self, Result};
#[cfg(test)]
use wp_slope::dimension::prevalent;
use wp_slope::dimension::{Dimension, Realm, TopLayer};
use wp_slope::mc118::packed;
use wp_slope::{
    chunk_factory::WorldPainterChunkFactory, materials::NamedPalette, terrain::Terrain, tile::BIOME,
};
#[derive(Clone, Copy)]
struct Grid {
    w: usize,
    d: usize,
    x: i32,
    z: i32,
}
impl Grid {
    fn new((w, d): (u32, u32), x: i32, z: i32) -> Result<Self> {
        if w == 0
            || d == 0
            || !w.is_multiple_of(16)
            || !d.is_multiple_of(16)
            || x % 16 != 0
            || z % 16 != 0
        {
            return Err("inputs and origin must be chunk aligned".into());
        }
        if i64::from(x) + i64::from(w) > 30_000_000
            || i64::from(z) + i64::from(d) > 30_000_000
            || x < -30_000_000
            || z < -30_000_000
        {
            return Err("outside Minecraft world".into());
        }
        Ok(Self {
            w: w as usize,
            d: d as usize,
            x,
            z,
        })
    }
    fn subsurface(self, heights: &[usize], i: usize, x: i32, z: i32, top: &TopLayer) -> usize {
        let floor = top.subsurface(x, z, heights[i] as i32 - 64, |a, b| {
            self.location(a - self.x, b - self.z)
                .map(|p| heights[p] as i32 - 64)
                .or_else(|| {
                    ((self.x >> 7..=(self.x + self.w as i32 - 1) >> 7).contains(&(a >> 7))
                        && (self.z >> 7..=(self.z + self.d as i32 - 1) >> 7).contains(&(b >> 7)))
                    .then_some(-64)
                })
        });
        (floor + 64).max(0) as usize
    }
    fn len(self) -> usize {
        self.w * self.d
    }
    fn location(self, x: i32, z: i32) -> Option<usize> {
        if (0..self.w as i32).contains(&x) && (0..self.d as i32).contains(&z) {
            Some(z as usize * self.w + x as usize)
        } else {
            None
        }
    }
}
const H: usize = 384;

const AIR: u16 = 0;
const DIRT: u16 = 2;
const GRASS: u16 = 3;
const WATER: u16 = 4;
const STONE: u16 = 5;
const SAND: u16 = 6;
const GRAVEL: u16 = 7;
const CLAY: u16 = 8;
const SANDSTONE: u16 = 9;
const DIRT_PATH: u16 = 17;
const LAVA: u16 = 18;
type Column = [u16; H];

fn base_palette() -> Vec<Value> {
    [
        "air",
        "bedrock",
        "dirt",
        "grass_block[snowy=false]",
        "water[level=0]",
        "stone",
        "sand",
        "gravel",
        "clay",
        "sandstone",
        "black_concrete",
        "quartz_bricks",
        "cobblestone",
        "coarse_dirt",
        "tuff",
        "cyan_terracotta",
        "deepslate",
        "dirt_path",
        "lava[level=0]",
    ]
    .map(state)
    .to_vec()
}

fn raster(grid: Grid, path: &Path) -> Result<Vec<u16>> {
    let mut d = Decoder::new(BufReader::new(
        File::open(path).map_err(|e| format!("{}: {e}", path.display()))?,
    ))?;
    if d.dimensions()? != (grid.w as u32, grid.d as u32) {
        return Err("raster dimensions differ from DEM".into());
    }
    let v = match d.read_image()? {
        DecodingResult::U8(v) => v.into_iter().map(u16::from).collect(),
        DecodingResult::U16(v) => v,
        _ => return Err("expected unsigned grayscale TIFF".into()),
    };
    if v.len() != grid.len() {
        return Err("expected one sample per pixel".into());
    }
    Ok(v)
}

struct Map {
    deferred: std::collections::BTreeMap<(i32, i32), Vec<trees::Stamp>>,
    grid: Grid,
    columns: Vec<Column>,
    heights: Vec<usize>,
    habitat: Vec<u16>,
    layered: Vec<bool>, // Road ground cover over the generated surface
    biomes: Vec<u16>,
    palette: Vec<Value>,
}
fn insert(tag: &mut Value, k: &str, v: Value) {
    if let Value::Compound(m) = tag {
        m.insert(k.into(), v);
    }
}
fn state(name: &str) -> Value {
    let (id, props) = name.split_once('[').unwrap_or((name, ""));
    let mut tag = nbt!({"Name":format!("minecraft:{}",id.trim_start_matches("minecraft:"))});
    if !props.is_empty() {
        let mut p = nbt!({});
        for attr in props.trim_end_matches(']').split(',') {
            let (k, v) = attr.split_once('=').expect("property");
            insert(&mut p, k, Value::String(v.into()));
        }
        insert(&mut tag, "Properties", p);
    }
    tag
}

fn snowy(b: u16) -> u16 {
    match b {
        1 | 2 | 35 | 129 | 252 => 12,
        4 | 5 | 21 | 23 | 27 | 32 | 132 | 155 | 160 | 168 => 30,
        6 | 29 | 38 | 246 | 247 => 250,
        37 | 131 | 163 => 253,
        7 => 11,
        16 => 26,
        _ => b,
    }
}
fn biome(id: u16) -> Result<Value> {
    let name = wp_slope::mc118::modern_id(id.try_into()?)
        .ok_or_else(|| format!("unregistered biome {id}"))?;
    Ok(Value::String(name.into()))
}
impl Map {
    fn load(
        dir: &Path,
        objects: &Path,
        x: i32,
        z: i32,
        sea: usize,
        city_details: bool,
        climate: bool,
    ) -> Result<Self> {
        let dimensions = Decoder::new(BufReader::new(File::open(dir.join("dem_modified.tif"))?))?
            .dimensions()?;
        let grid = Grid::new(dimensions, x, z)?;
        let read = |name: &str| raster(grid, &dir.join(format!("{name}.tif")));
        let heights: Vec<_> = read("dem_modified")?.into_iter().map(usize::from).collect();
        let mut habitat = vec![1; grid.len()];
        // Apply masks in the order used by the vanilla P3, P4 and P5 layers.
        for (mask, id) in [
            ("biomes/flowerforest_biome", 132),
            ("biomes/forest_biome", 4),
            ("biomes/mangrove_biome", 247),
            ("biomes/lushcaves_biome", 175),
            ("biomes/jungle_biome", 21),
            ("biomes/sparse_jungle_biome", 23),
            ("biomes/bamboo_jungle_biome", 168),
            ("biomes/birch_forest_biome", 27),
            ("biomes/old_growth_birch_forest_biome", 155),
            ("biomes/dark_forest_biome", 29),
            ("biomes/cherry_grove_biome", 246),
            ("biomes/meadow_biome", 252),
            ("meadow_osm_mask", 252),
            ("biomes/plains_biome", 1),
            ("biomes/swamp_biome", 6),
            ("biomes/taiga_biome", 5),
            ("biomes/savanna_biome", 35),
            ("biomes/windswept_savanna_biome", 163),
            ("biomes/sunflower_plains_biome", 129),
            ("biomes/old_growth_pine_taiga_biome", 32),
            ("biomes/old_growth_spruce_taiga_biome", 160),
            ("biomes/snowy_taiga_biome", 30),
            ("biomes/grove_biome", 250),
            ("glacier_osm_mask", 249),
            ("biomes/windswept_hills_biome", 3),
            ("biomes/windswept_gravelly_hills_biome", 131),
            ("biomes/desert_biome", 2),
            ("wetland_osm_mask", 6),
            ("wood_nonpolygons_osm_mask", 132),
            ("wood_polygons_osm_mask", 132),
        ] {
            for (b, m) in habitat.iter_mut().zip(read(mask)?) {
                if m == 1 {
                    *b = id;
                }
            }
        }
        let optional = |name: &str| {
            if dir.join(format!("{name}.tif")).exists() {
                read(name)
            } else {
                Ok(vec![0; grid.len()])
            }
        };
        let expanded = optional("expanded_surface_biomes")?;
        let snow = read("snow_height")?;
        let ocean = read("base_ocean_mask")?;
        let wet = read("bathymetry_mask")?;
        let temperature = read("sea_temperature_classes")?;
        let coral = read("coral_reefs")?;
        let ice = read("seaice_extent")?;
        let deep = read("deep_ocean_mask")?;
        let river = read("landmask_waterpland_water1")?;
        let arid = read("aridity_mask")?;
        let red = read("reddesert_mask")?;
        let wooded = read("biomes/wooded_badlands")?;
        let excluded = read("cactus_excluded")?;
        let snow_terrain = read("biomes/snow_terrain")?;
        let basin = read("waterbasins_osm_mask")?;
        let scrub = read("scrub_soil")?;

        let bare_rock = read("biomes/bare_biome")?;
        let rock = read("barerock_osm_mask")?;
        let beach = read("beaches_osm_mask")?;

        let bare = read("biomes/bare_biome_shrub")?;

        let roads = optional("roads_osm_mask")?;
        let buildings = optional("buildings_mask_osm_mask")?;
        let finish = read("surface_finish")?;

        let mut dimension = Dimension::new(Realm::Normal, noise::SEED, -64, 320);
        dimension.subsurface = Terrain::DIRT;
        // HeightMapImporter sets the complete DEM before DefaultFilter
        // samples slopes. With water level at the lower build limit, new
        // partial tiles retain their initial -64 height outside the image.
        for (i, &height) in heights.iter().enumerate() {
            if height >= H {
                return Err("terrain outside build range".into());
            }
            let x = grid.x + (i % grid.w) as i32;
            let z = grid.z + (i / grid.w) as i32;
            let tile = dimension.ensure_tile(x >> 7, z >> 7);
            tile.set_height((x & 127) as usize, (z & 127) as usize, height as f32 - 64.);
        }
        let mut materials = NamedPalette::new(noise::SEED);
        let mut install = |slot, name: &str| {
            materials.install_terrain(slot, File::open(objects.join(format!("{name}.terrain")))?)
        };
        let mixed = install(1, "mixed_desert_dirt_grass")?;
        let dirt = install(2, "dirt")?;
        let red_mixed = install(3, "mixed_reddesert_dirt_grass")?;
        if city_details {
            install(4, "quartz_bricks")?;
            install(5, "gray_concrete")?;
        }
        let mut road_cover = vec![false; grid.len()];

        for i in 0..grid.len() {
            let h = heights[i];
            let x = grid.x + (i % grid.w) as i32;
            let z = grid.z + (i / grid.w) as i32;
            let b = &mut habitat[i];
            let slope = dimension.slope(x, z);
            // P2, P5 and P6 paint terrain in sequence. The aridity
            // filters read the current custom slot after each operation.
            let mut top = if red[i] == 1 {
                red_mixed
            } else if bare[i] == 1 {
                dirt
            } else if bare_rock[i] == 1 {
                mixed
            } else if snow_terrain[i] == 1 {
                Terrain::DEEP_SNOW
            } else {
                Terrain::GRASS
            };
            let above = |deg: f64| slope >= (deg / (180. / std::f64::consts::PI)).tan() as f32;
            if rock[i] == 1 {
                top = Terrain::ROCK;
            }
            if bare_rock[i] == 1 {
                for (deg, terrain) in [
                    (45., Terrain::ROCK),
                    (55., Terrain::TUFF),
                    (65., Terrain::CYAN_STAINED_CLAY),
                    (75., Terrain::DEEPSLATE),
                    (89., Terrain::GRASS_PATH),
                ] {
                    if above(deg) {
                        top = terrain;
                    }
                }
            }
            if bare[i] == 1 && top == Terrain::DEEPSLATE && above(89.) {
                top = dirt;
            }
            if arid[i] == 1 && top != red_mixed {
                top = Terrain::DESERT;
                *b = 2;
            }
            if wooded[i] == 1 && top != red_mixed {
                top = mixed;
            }
            if arid[i] == 1 && top == red_mixed {
                *b = 37;
            }
            if wooded[i] == 1 {
                if top == red_mixed {
                    top = dirt;
                }
                *b = 38;
            }
            if arid[i] == 1 && top == red_mixed {
                top = Terrain::RED_DESERT;
            }
            if red[i] == 1 && above(60.) {
                top = Terrain::MESA;
                *b = 165;
            }
            if *b == 2 && above(15.) {
                top = Terrain::SANDSTONE;
            }
            if beach[i] == 1 {
                top = Terrain::SAND;
            }
            if matches!(river[i], 1 | 2) && h <= sea {
                top = Terrain::BEACHES;
            }
            for (mask, id) in [
                (beach[i], if above(18.) { 25 } else { 16 }),
                (river[i], if h <= sea && river[i] == 1 { 0 } else { 7 }),
                (ocean[i], 0),
                (expanded[i], expanded[i]),
            ] {
                if mask != 0 {
                    *b = id
                }
            }
            if *b >= 255 {
                return Err("invalid biome".into());
            }
            let biome = if !climate {
                *b
            } else if *b == 0 {
                match (coral[i], ice[i], temperature[i], deep[i] == 1) {
                    (1, _, _, _) => 44,
                    (_, 1, _, true) => 50,
                    (_, 1, _, false) => 10,
                    (_, _, 1, true) => 49,
                    (_, _, 1, false) => 46,
                    (_, _, 3, true) => 48,
                    (_, _, 3, false) => 45,
                    (_, _, _, true) => 24,
                    _ => 0,
                }
            } else if snow[i] == 1 {
                snowy(*b)
            } else {
                *b
            };
            // WorldPainterSupport.finish, then the scrub and city stages.
            top = match finish[i] {
                0 => top,
                1..=3 | 10 => Terrain::STONE,
                4 => Terrain::SANDSTONE,
                5 => Terrain::DESERT,
                6 => Terrain::MESA,
                7 => Terrain::SAND,
                8 => Terrain::GRAVEL,
                9 => Terrain::CLAY,
                _ => return Err("unsupported finish".into()),
            };
            match scrub[i] {
                1 => top = Terrain::GRASS,
                2 => top = Terrain::PERMADIRT,
                _ => {}
            }
            if city_details {
                top = match buildings[i] {
                    _ if basin[i] == 1 => Terrain::CUSTOM_4,
                    2 => Terrain::CUSTOM_5,
                    1 => Terrain::CUSTOM_4,
                    _ => top,
                };
            }
            if excluded[i] == 1 {
                top = match top {
                    Terrain::DESERT => Terrain::SAND,
                    Terrain::RED_DESERT => Terrain::RED_SAND,
                    _ => top,
                };
            }
            let (tile, u, v) = dimension.at_mut(x, z).unwrap();
            tile.set_water_level(u, v, if wet[i] != 0 { sea as i32 - 64 } else { -64 });
            tile.set_terrain(u, v, top.0);
            tile.set_value(BIOME, u, v, biome as u8);
            road_cover[i] = city_details && roads[i] != 0 && buildings[i] == 0;
        }
        let mut map = Self {
            deferred: Default::default(),
            grid,
            columns: vec![[AIR; H]; grid.len()],
            heights,
            habitat,
            layered: road_cover,
            biomes: Vec::with_capacity(grid.len() / 16),
            palette: base_palette(),
        };
        map.compose(&dimension, &mut materials)?;
        Ok(map)
    }

    // The MCEM object and lighting passes still index a flat NBT palette.
    // Translate each engine state once, preserving the factory's block order.
    fn compose(&mut self, dimension: &Dimension, materials: &mut NamedPalette) -> Result<()> {
        let mut factory = WorldPainterChunkFactory::new(dimension);
        let mut ids = Vec::new();
        let grid = self.grid;
        for z in (0..grid.d).step_by(16) {
            for x in (0..grid.w).step_by(16) {
                let chunk = factory
                    .create_chunk(
                        (grid.x + x as i32) >> 4,
                        (grid.z + z as i32) >> 4,
                        materials,
                    )?
                    .ok_or("missing MCEM chunk")?;
                // No underground biome overrides in the MCEM surface dimension.
                self.biomes.extend(chunk.biomes[0].map(u16::from));
                for (j, column) in chunk.columns.iter().enumerate() {
                    let i = (z + j / 16) * grid.w + x + j % 16;
                    for (y, &id) in column.iter().enumerate() {
                        while ids.len() <= id as usize {
                            ids.push(self.register(state(materials.state(ids.len() as u16)))?);
                        }
                        self.columns[i][y] = ids[id as usize];
                    }
                    if self.layered[i] {
                        self.columns[i][self.heights[i]] = 10;
                    }
                }
            }
        }
        Ok(())
    }

    fn water_profiles(&mut self, dir: &Path) -> Result<()> {
        use wp_slope::mixed_material::MixedMaterial;
        let settings: serde_json::Value =
            serde_json::from_reader(File::open(dir.join("surface_finish.json"))?)?;
        let sediment = settings["sediment"]
            .as_u64()
            .filter(|&n| n <= 3)
            .ok_or("invalid MCEM sediment depth")? as i32;
        let profiles = raster(self.grid, &dir.join("water_profiles.tif"))?;
        let mut layers: [Option<MixedMaterial>; 192] = std::array::from_fn(|_| None);
        let props = self.properties();
        for (i, code) in profiles.into_iter().enumerate() {
            if code == 0 {
                continue;
            }
            let water = i32::from(code % 64);
            let style = code / 64;
            if water == 0 || style > 2 {
                return Err("invalid water profile".into());
            }
            // WorldPainterSupport.profile constructs one sheer, terrain-anchored
            // negative ground cover per distinct depth and bed style.
            let slot = &mut layers[usize::from(code)];
            if slot.is_none() {
                let mut rows = vec![(WATER, water)];
                if sediment > 0 {
                    if style == 0 || sediment == 1 {
                        rows.push((CLAY, sediment));
                    } else {
                        let (cap, base) = if style == 1 {
                            (SAND, SANDSTONE)
                        } else {
                            (GRAVEL, STONE)
                        };
                        rows.extend([(cap, sediment - 1), (base, 1)]);
                    }
                }
                *slot = Some(MixedMaterial::layered(&rows)?);
            }
            let material = slot.as_mut().unwrap();
            let h = self.heights[i];
            let col = &mut self.columns[i];
            let base = props[col[h] as usize];
            if base.empty || base.insubstantial {
                continue;
            }
            let x = self.grid.x + (i % self.grid.w) as i32;
            let z = self.grid.z + (i / self.grid.w) as i32;
            let thickness = (water + sediment) as usize;
            for dy in 0..thickness.min(h) {
                if !props[col[h - dy] as usize].empty {
                    col[h - dy] = material.sample(x, z, (thickness - dy - 1) as f32);
                }
            }
        }
        Ok(())
    }
    fn properties(&self) -> Vec<wp_slope::block_properties::Properties> {
        self.palette
            .iter()
            .map(|value| {
                let mut key = trees::name(value)
                    .trim_start_matches("minecraft:")
                    .to_owned();
                if let Value::Compound(tag) = value {
                    if let Some(Value::Compound(properties)) = tag.get("Properties") {
                        let mut pairs = properties
                            .iter()
                            .filter_map(|(k, v)| match v {
                                Value::String(s) => Some(format!("{k}={s}")),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        pairs.sort();
                        key.push_str(&format!("[{}]", pairs.join(",")));
                    }
                }
                wp_slope::block_properties::Properties::resolve(&key)
            })
            .collect()
    }
    fn flows(&self, i: usize, h: usize) -> bool {
        let grid = self.grid;
        let col = &self.columns[i];
        if !matches!(col[h], WATER | LAVA) || h == 0 || col[h - 1] == col[h] {
            return false;
        }
        // Beyond the exported world the postprocessor sees air.
        if i < grid.w
            || i >= grid.len() - grid.w
            || i.is_multiple_of(grid.w)
            || i % grid.w == grid.w - 1
        {
            return true;
        }
        let mut exposed = false;
        grid.neighbors(i, h, |p, y| {
            let id = self.columns[p][y];
            exposed |=
                y <= h && id != col[h] && (id == LAVA || trees::soft(&self.palette[id as usize]));
        });
        exposed
    }
    fn chunk(
        &self,
        x: usize,
        z: usize,
        sky: &[[u8; H]],
        block_light: &[light::LightColumn],
        random: &mut wp_slope::random::Random,
    ) -> Result<Vec<u8>> {
        let grid = self.grid;
        let start = z * 16 * grid.w + x * 16;
        let cols: [&Column; 256] =
            std::array::from_fn(|i| &self.columns[start + i / 16 * grid.w + i % 16]);
        let offset = (z * (grid.w / 16) + x) * 16;
        let cells = &self.biomes[offset..offset + 16];
        // MC118AnvilChunk leaves all-air sections above uniform plains implicit.
        let count = if cells.iter().all(|&id| id == 1) {
            cols.iter()
                .filter_map(|c| c.iter().rposition(|&id| id != AIR))
                .max()
                .unwrap_or(0)
                / 16
                + 1
        } else {
            H / 16
        };
        let biomes = packed(cells.repeat(4), 1, biome)?;
        let mut sections = Vec::new();
        let mut ticks = Vec::new();
        for sy in 0..count {
            let blocks = packed(
                (0..4096).map(|j| cols[j % 256][sy * 16 + j / 256]),
                4,
                |i| Ok(self.palette[i as usize].clone()),
            )?;

            let mut section = nbt!({"Y":(sy as i8-4),"block_states":blocks,"biomes":biomes.clone(),"SkyLight":light::section(sky,start,sy,grid.w)});
            let mut emitted = None;
            for (j, col) in cols.iter().enumerate() {
                let i = start + j / 16 * grid.w + j % 16;
                for h in sy * 16..sy * 16 + 16 {
                    if let Some(value) = block_light[i].as_ref().map(|c| c[h]).filter(|v| *v != 0) {
                        let data = emitted.get_or_insert_with(|| vec![0i8; 2048]);
                        data[h % 16 * 128 + j / 2] |= (value as i8) << (4 * (j % 2));
                    }
                    if self.flows(i, h) {
                        ticks.push((
                            grid.x + (i % grid.w) as i32,
                            grid.z + (i / grid.w) as i32,
                            h as i32 - 64,
                            col[h],
                        ));
                    }
                }
            }
            if let (Some(data), Value::Compound(tags)) = (emitted, &mut section) {
                tags.insert(
                    "BlockLight".into(),
                    Value::ByteArray(fastnbt::ByteArray::new(data)),
                );
            }
            sections.push(section);
        }
        // Java1_15PostProcessor scans X, Z, then Y. The delay is randomized per tick.
        ticks.sort_unstable();
        let ticks: Vec<_> = ticks
            .into_iter()
            .map(|(x, z, y, fluid)| {
                let id = if fluid == LAVA {
                    "minecraft:lava"
                } else {
                    "minecraft:water"
                };
                let delay = random.bounded(30) + 1;
                nbt!({"i":id,"x":x,"y":y,"z":z,"t":delay,"p":0})
            })
            .collect();
        let tag = nbt!({"DataVersion":2860,"xPos":grid.x/16+x as i32,"zPos":grid.z/16+z as i32,"yPos":-4,"Status":"full","isLightOn":1i8,"LastUpdate":0i64,"InhabitedTime":0i64,"Heightmaps":{},"block_entities":[],"fluid_ticks":ticks,"sections":sections});
        let mut zip = ZlibEncoder::new(Vec::new(), Compression::default());
        zip.write_all(&fastnbt::to_bytes(&tag)?)?;
        Ok(zip.finish()?)
    }
    fn save(&self, out: &Path, sky: &[[u8; H]]) -> Result<()> {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        let region = out.join("region");
        fs::create_dir_all(&region)?;

        let grid = self.grid;
        let mut random = wp_slope::random::Random::new(ms);
        let block_light = self.block_light();
        anvil::regions(
            &region,
            [grid.x / 16, grid.z / 16],
            [grid.w / 16, grid.d / 16],
            (ms / 1000) as u32,
            |x, z| self.chunk(x, z, sky, &block_light, &mut random),
        )?;
        let mut zip = GzEncoder::new(File::create(out.join("level.dat"))?, Compression::default());
        let y = self.columns[grid.len() / 2 + grid.w / 2]
            .iter()
            .rposition(|&v| v != AIR)
            .unwrap();
        zip.write_all(&fastnbt::to_bytes(&anvil::mcem_level(
            "dem_modified",
            [
                grid.x + (grid.w / 2) as i32,
                y as i32 - 63,
                grid.z + (grid.d / 2) as i32,
            ],
            ms,
            noise::SEED,
        ))?)?;
        zip.finish()?;
        Ok(())
    }
}
fn main() -> Result<()> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let mut underground = "solid_stone".to_string();
    let mut replay = None;
    let mut resource_seed = None;
    let mut objects = None;
    let mut lava = false;
    let mut climate = true;
    let mut city = false;
    let mut level = 62i32;
    if args.len() >= 4 {
        let mut flags = args.split_off(4).into_iter();
        while let Some(arg) = flags.next() {
            match arg.as_str() {
                "--objects" => {
                    objects = Some(std::path::PathBuf::from(
                        flags.next().ok_or("missing objects path")?,
                    ))
                }
                "--city" => city = true,
                "--underground" => underground = flags.next().ok_or("missing underground mode")?,
                "--resource-seed" => {
                    resource_seed = Some(
                        flags
                            .next()
                            .ok_or("missing resource seed")?
                            .parse::<i64>()?,
                    )
                }
                "--resource-offsets" => replay = Some(flags.next().ok_or("missing offset file")?),
                "--lava" => lava = true,
                "--no-climate" => climate = false,
                "--water-level" => level = flags.next().ok_or("missing water level")?.parse()?,
                _ => args.push(arg),
            }
        }
    }
    if !(-62..=318).contains(&level) {
        return Err("water level must be between -62 and 318".into());
    }
    if replay.is_some() && resource_seed.is_some() {
        return Err("choose either a resource seed or captured offsets".into());
    }
    let sea = (level + 64) as usize;
    if !matches!(args.len(), 4 | 6) {
        return Err(
            "usage: mcem-native INPUTS WORLD TREE_ROOT SPECS [ORIGIN_X ORIGIN_Z] [--objects PATH] [--city] [--water-level Y] [--no-climate] [--underground MODE] [--resource-seed N | --resource-offsets FILE] [--lava]".into(),
        );
    }
    let (x, z) = if args.len() == 6 {
        (args[4].parse()?, args[5].parse()?)
    } else {
        (0, 0)
    };
    let objects = objects.unwrap_or_else(|| Path::new(&args[2]).join("../../worldpainter/objects"));
    let mut map = Map::load(Path::new(&args[0]), &objects, x, z, sea, city, climate)?;
    match underground.as_str() {
        "solid_stone" | "underilla" => {}
        "ores_stone" | "ores_dirt" => {
            let seed = resource_seed
                .unwrap_or(SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as i64);
            map.resources(seed, replay.as_deref().map(Path::new), lava)?;
        }
        _ => return Err(format!("unsupported underground mode {underground}").into()),
    }
    map.water_profiles(Path::new(&args[0]))?;
    map.decorate(Path::new(&args[0]))?;
    let sky = map.trees(Path::new(&args[0]), Path::new(&args[2]), &args[3])?;
    map.save(Path::new(&args[1]), &sky)
}
#[test]
fn ties() {
    assert_eq!(prevalent([30; 8].into_iter().chain([12; 8])), 30);
    assert_eq!(prevalent([30, 12, 30, 12].into_iter()), 12)
}

impl Grid {
    fn neighbors(self, i: usize, h: usize, mut visit: impl FnMut(usize, usize)) {
        if !i.is_multiple_of(self.w) {
            visit(i - 1, h)
        }
        if i % self.w < self.w - 1 {
            visit(i + 1, h)
        }
        if i >= self.w {
            visit(i - self.w, h)
        }
        if i < self.len() - self.w {
            visit(i + self.w, h)
        }
        if h > 0 {
            visit(i, h - 1)
        }
        if h < H - 1 {
            visit(i, h + 1)
        }
    }
}
#[test]
fn no_row_wrap_and_cross_chunk_neighbors() {
    let grid = Grid::new((512, 128), 0, 0).unwrap();
    let mut seen = vec![];
    grid.neighbors(grid.w - 1, 0, |i, y| seen.push((i, y)));
    assert_eq!(
        seen,
        [(grid.w - 2, 0), (2 * grid.w - 1, 0), (grid.w - 1, 1)]
    );
    grid.neighbors(15, H - 1, |i, y| seen.push((i, y)));
    assert!(seen.contains(&(16, H - 1)));
    assert!(!seen.contains(&(15, H)));
}

#[test]
fn five_bit_indices_do_not_cross_words() {
    let Value::Compound(p) = packed(0..17, 4, |v| Ok(Value::Int(v as i32))).unwrap() else {
        panic!()
    };
    let Value::LongArray(data) = &p["data"] else {
        panic!()
    };
    assert_eq!(data.len(), 2);
    assert_eq!(data[0] >> 55, 11);
    assert_eq!(data[1] & 31, 12);
    assert_eq!(data[1] >> 20, 16);
}
