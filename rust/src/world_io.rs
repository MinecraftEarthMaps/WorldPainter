// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldIO.load, World2 dimension anchors and Tile's persistent buffers.
mod attributes;
pub mod configuration;
pub mod custom_biomes;
pub mod generator;
mod history;
pub mod import;
pub mod import_theme;
mod layer_settings;
mod migration;
pub mod platform;
mod properties;
mod save;
pub mod undo;
pub use save::SaveCleanup;
pub mod scaling;
pub mod script_combined;
pub mod script_custom;
mod script_dimensions;
pub mod script_heights;
pub mod script_material;
pub mod script_objects;
pub mod script_theme;
pub mod script_tunnel;
pub mod scripted;
use crate::{
    anvil::Result,
    dimension::{Dimension, Realm},
    object_stream::{Handle, Node, Stream},
    terrain::Terrain,
    tile::*,
};
use flate2::read::GzDecoder;
use std::{
    collections::{BTreeMap, HashMap},
    io::{Cursor, Read, Seek},
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Anchor {
    pub dim: i32,
    pub role: String,
    pub invert: bool,
    pub id: i32,
}

#[derive(Clone)]
pub struct ProjectDimension {
    pub dimension: Dimension,
    pub minecraft_seed: i64,
    pub ceiling_height: i32,
    pub custom_biomes: HashMap<u8, String>,
    pub source: Handle,
}
pub struct World2 {
    pub name: String,
    pub spawn: [i32; 2],
    pub dimensions: BTreeMap<Anchor, ProjectDimension>,
    pub layers: HashMap<String, (Layer, Handle)>,
    pub source: Handle,
    pub stream: Stream,
    /// One-based CUSTOM_n slots repaired by World2.readObject.
    pub repaired_terrains: Vec<(usize, Terrain)>,
}
impl World2 {
    /// A script progress receiver may re-enter the engine. Keep its actions
    /// independent of the export in flight. Dimension tile buffers use COW.
    pub fn export_snapshot(&self) -> Self {
        Self {
            name: self.name.clone(),
            spawn: self.spawn,
            dimensions: self.dimensions.clone(),
            layers: self.layers.clone(),
            source: self.source,
            stream: self.stream.export_snapshot(),
            repaired_terrains: self.repaired_terrains.clone(),
        }
    }
}

impl Stream {
    pub(crate) fn legacy_world(&self, h: Handle) -> bool {
        self.class_name(h) == Some("org.pepsoft.worldpainter.World")
    }
    pub(crate) fn roof_type(&self, h: Handle) -> Option<&str> {
        if self.int(h, "wpVersion", 0) < 5 && self.int(h, "darkLevel", 0) != 0 {
            Some("BEDROCK")
        } else {
            self.string_field(h, "roofType")
        }
    }
    pub(crate) fn string_field(&self, h: Handle, name: &str) -> Option<&str> {
        self.text(self.reference(h, name))
    }
    pub(crate) fn int(&self, h: Handle, name: &str, default: i32) -> i32 {
        self.number(h, name).map_or(default, |n| n as i32)
    }
    pub(crate) fn array(&self, h: Handle, name: &str, code: u8) -> Result<&[u8]> {
        match self.node(self.reference(h, name)) {
            Node::PrimitiveArray(kind, bytes, _) if *kind == code => Ok(bytes),
            _ => Err(format!("missing or invalid array {name}").into()),
        }
    }
}

pub(crate) type Layers = HashMap<String, (Layer, Handle)>;
impl Stream {
    pub fn builtin_layer(&self, h: Handle) -> Option<Layer> {
        let class = self.class_name(h)?;
        Some(
            match class
                .strip_prefix("org.pepsoft.worldpainter.layers.")
                .unwrap_or(class)
            {
                "Biome" => BIOME,
                "GardenCategory" => GARDEN_CATEGORY,
                "Annotations" => ANNOTATIONS,
                "Caves" => CAVES,
                "Caverns" => CAVERNS,
                "Chasms" => CHASMS,
                "Frost" => FROST,
                "Resources" => RESOURCES,
                "River" => RIVER,
                "FloodWithLava" => FLOOD_WITH_LAVA,
                "PineForest" => PINE,
                "DeciduousForest" => DECIDUOUS,
                "SwampLand" => SWAMP,
                "Jungle" => JUNGLE,
                "ReadOnly" => READ_ONLY,
                "org.pepsoft.worldpainter.selection.SelectionBlock" => SELECTION_BLOCK,
                "org.pepsoft.worldpainter.selection.SelectionChunk" => SELECTION_CHUNK,
                "NotPresent" => NOT_PRESENT,
                "NotPresentBlock" => NOT_PRESENT_BLOCK,
                "Populate" => POPULATE,
                "Void" => VOID,
                _ => return None,
            },
        )
    }
}
pub(crate) fn layer(s: &Stream, h: Handle, layers: &mut Layers) -> Result<Layer> {
    s.class_name(h).ok_or("missing layer class")?;
    let id = s.layer_id(h)?;
    if let Some(&(key, _)) = layers.get(id) {
        return Ok(key);
    }
    let key = match s.builtin_layer(h) {
        Some(key) => key,
        _ => {
            let size = match s.string_field(h, "dataSize") {
                Some("BIT") => DataSize::Bit,
                Some("BIT_PER_CHUNK") => DataSize::BitPerChunk,
                Some("NIBBLE") => DataSize::Nibble,
                Some("BYTE") => DataSize::Byte,
                _ => return Err(format!("unknown data size for {id}").into()),
            };
            Layer::project(layers.len(), id, size, 0)
        }
    };
    layers.insert(id.into(), (key, h));
    Ok(key)
}

fn read_tile(
    s: &Stream,
    h: Handle,
    dimension: Handle,
    d: &mut Dimension,
    layers: &mut Layers,
    saved: Option<&HashMap<String, Handle>>,
) -> Result<()> {
    let mut tile_layer = |key| -> Result<Layer> {
        // Layer.equals uses the saved ID. A compartmentalised region
        // repeats the dimension's custom layers in its own handle space.
        let key = if let Some(saved) = saved {
            saved
                .get(s.layer_id(key)?)
                .copied()
                .filter(|&h| s.class_name(h) == s.class_name(key))
                .unwrap_or(key)
        } else {
            key
        };
        layer(s, key, layers)
    };
    let (min, max) = d.build_limits();
    let x = s.int(h, "x", 0);
    let y = s.int(h, "y", 0);
    if !(-16777216..=16777215).contains(&x) || !(-16777216..=16777215).contains(&y) {
        return Err("tile outside coordinate range".into());
    }
    let tile = d.ensure_tile(x, y);
    let seeds = s.reference(h, "seeds");
    // Tile.init drops empty seed sets on deserialisation.
    if seeds != Handle::default() && s.elements(seeds).next().is_some() {
        tile.seeds = seeds;
    }
    let terrain = s.array(h, "terrain", b'B')?;
    // Tile.init resets tall on legacy tiles without a saved height limit.
    let tall = s.int(h, "maxHeight", 0) != 0 && s.int(h, "tall", 0) != 0;
    let (height, water, step) = if tall {
        (
            s.array(h, "tallHeightMap", b'I')?,
            s.array(h, "tallWaterLevel", b'S')?,
            2,
        )
    } else {
        (
            s.array(h, "heightMap", b'S')?,
            s.array(h, "waterLevel", b'B')?,
            1,
        )
    };
    if terrain.len() != AREA || height.len() != AREA * step * 2 || water.len() != AREA * step {
        return Err("invalid tile dimensions".into());
    }
    let base = s.int(h, "minHeight", min);
    tile.read_terrain(terrain);
    if base == min && s.int(h, "maxHeight", 0) == max && tall == (max - min > 256) {
        tile.read_raw_elevations(height, water);
    } else {
        let delta = i64::from(base) - i64::from(min);
        for i in 0..AREA {
            let (u, v) = (i % SIZE, i / SIZE);
            let (raw, level) = if tall {
                (
                    i32::from_be_bytes(height[4 * i..4 * i + 4].try_into()?),
                    u16::from_be_bytes(water[2 * i..2 * i + 2].try_into()?) as i32,
                )
            } else {
                (
                    u16::from_be_bytes(height[2 * i..2 * i + 2].try_into()?) as i32,
                    water[i] as i32,
                )
            };
            let raw = (i64::from(raw) + delta * 256).clamp(0, i64::from(max - min) * 256 - 1);
            tile.set_raw_height(u, v, raw as i32);
            tile.set_water_level(u, v, base.saturating_add(level).clamp(min, max - 1));
        }
    }
    let numeric = s.entries(s.reference(h, "layerData"))?;
    let bits = s.entries(s.reference(h, "bitLayerData"))?;
    tile.prepare_layer_load(numeric.len(), bits.len());
    for (key, value) in numeric {
        let Node::PrimitiveArray(b'B', data, _) = s.node(value) else {
            return Err("expected layer bytes".into());
        };
        let l = tile_layer(key)?;
        if l == BIOME
            // WorldIO transfers old World tiles directly. Preserve full
            // byte buffers and unpack only the historical nibble format.
            && (!s.legacy_world(dimension) || data.len() == AREA / 2)
            && s.int(dimension, "wpVersion", 0) < 1
            && s.int(dimension, "biomesConverted", 0) == 0
        {
            tile.load_layer(l, data.iter().flat_map(|&b| [b & 15, b >> 4]).collect())?;
        } else {
            tile.load_layer(l, data.clone())?;
        }
    }
    for (key, value) in bits {
        let mut data = s.array(value, "bits", b'J')?.to_vec();
        for word in data.chunks_exact_mut(8) {
            word.reverse();
        }
        tile.load_layer(tile_layer(key)?, data)?;
    }
    Ok(())
}

fn read_dimension(
    s: &Stream,
    h: Handle,
    layers: &mut Layers,
) -> Result<(Anchor, ProjectDimension)> {
    let a = s.reference(h, "anchor");
    let version = s.int(h, "wpVersion", 0);
    let legacy = s.int(h, "dim", 0);
    // Dimension.readObject replaces even a stale anchor for the six old
    // dimension numbers. Inverted dimensions use the complement of dim.
    let anchor = if version < 6 && (-3..=2).contains(&legacy) {
        Anchor {
            dim: if legacy < 0 { !legacy } else { legacy },
            role: "DETAIL".into(),
            invert: legacy < 0,
            id: 0,
        }
    } else {
        Anchor {
            dim: s.int(a, "dim", legacy),
            role: s.string_field(a, "role").unwrap_or("DETAIL").into(),
            invert: s.int(a, "invert", 0) != 0,
            id: s.int(a, "id", 0),
        }
    };
    if matches!(
        anchor.role.as_str(),
        "MASTER" | "CAVE_FLOOR" | "FLOATING_FLOOR"
    ) {
        let theme = s.reference(s.reference(h, "tileFactory"), "theme");
        let snow = s.reference(theme, "snowLayer");
        if snow != Handle::default() {
            layer(s, snow, layers)?;
        }
        for (_, key) in s.entries(s.reference(theme, "layerMap"))? {
            layer(s, key, layers)?;
        }
    }
    let realm = match anchor.dim {
        0 => Realm::Normal,
        1 => Realm::Nether,
        2 => Realm::End,
        _ => return Err("unknown realm".into()),
    };
    // WorldIO.migrate creates one normal detail dimension. Its vertical
    // bounds and terrain seed come from the old world's tile factory.
    let old_world = s.legacy_world(h);
    let factory = if old_world {
        s.reference(h, "tileFactory")
    } else {
        h
    };
    let min = s.int(factory, "minHeight", 0);
    let saved_max = match s.int(factory, "maxHeight", 128) {
        0 if version < 1 => 128,
        n => n,
    };
    // Dimension.readObject sets ceilingHeight before it repairs a stale
    // maxHeight from the first embedded tile. Region files in a ZIP are
    // attached later, and WorldIO.migrate takes its limits from the factory.
    let tiles = s.entries(s.reference(h, "tiles"))?;
    let ceiling_height = if version < 3 {
        saved_max
    } else {
        s.int(h, "ceilingHeight", saved_max)
    };
    let max = match tiles.first() {
        Some(&(_, tile)) if !old_world => match s.int(tile, "maxHeight", 0) {
            0 => 128,
            n => n,
        },
        _ => saved_max,
    };
    if !(1..=65536).contains(&(i64::from(max) - i64::from(min))) {
        return Err("invalid dimension height".into());
    }
    if old_world && (min != 0 || !(32..=2048).contains(&max)) {
        return Err("invalid MCRegion tile factory build limits".into());
    }
    // ObjectInputStream zero-initialises missing primitive fields. Only
    // World.readObject recognises Long.MIN_VALUE as the old seed sentinel.
    let seed = s.number(factory, "seed").unwrap_or(0);
    let minecraft_seed = match s.number(h, "minecraftSeed").unwrap_or(0) {
        i64::MIN if old_world => s.number(h, "seed").unwrap_or(0),
        value => value,
    };
    let mut d = Dimension::new(realm, seed, min, max);
    d.inverted = anchor.invert;
    d.cave_floor = anchor.role == "CAVE_FLOOR";
    // Before version four both material layers were anchored to bedrock.
    if version >= 4 {
        d.top_relative = s.string_field(h, "topLayerAnchor") == Some("TERRAIN");
        d.subsurface_relative = s.string_field(h, "subsurfaceLayerAnchor") == Some("TERRAIN");
    }
    // Dimension.getMinimumLayers includes these even when the selected
    // tiles contain no paint for them. They participate in export setup.
    let mut resources = Handle::default();
    for (key, settings) in s.entries(s.reference(h, "layerSettings"))? {
        let field = match s.class_name(key).and_then(|c| c.rsplit('.').next()) {
            Some("Caves") => "cavesEverywhereLevel",
            Some("Caverns") => "cavernsEverywhereLevel",
            Some("Chasms") => "chasmsEverywhereLevel",
            Some("Frost") => "frostEverywhere",
            Some("Resources") => {
                resources = settings;
                continue;
            }
            Some("PineForest" | "DeciduousForest" | "Jungle" | "SwampLand") => "minimumLevel",
            _ => continue,
        };
        if s.int(settings, field, 0) > 0 {
            d.minimum_layers.push(layer(s, key, layers)?);
        }
    }
    if crate::resources::configured_minimum(s, h, resources).is_some_and(|n| n > 0) {
        d.minimum_layers.push(RESOURCES);
    }
    d.border = crate::border::Border::load(s, h)?;
    // WorldIO constructs a fresh Dimension for a World. A saved Dimension
    // bypasses constructor defaults and gets only the readObject repairs.
    d.top_layer.minimum = s.int(h, "topLayerMinDepth", 0);
    d.top_layer.variation = s.int(h, "topLayerVariation", 0);
    if old_world || (version < 1 && d.top_layer.minimum == 0) {
        d.top_layer.minimum = 3;
        d.top_layer.variation = 4;
    }
    d.top_layer.cover_steep_terrain = old_world || s.int(h, "coverSteepTerrain", 0) != 0;
    d.bottomless = s.int(h, "bottomless", 0) != 0;
    d.populate = s.int(h, "populate", 0) != 0;
    d.underground_biome = s
        .number(s.reference(h, "undergroundBiome"), "value")
        .map(u8::try_from)
        .transpose()?;
    let sub = s
        .string_field(h, "subsurfaceMaterial")
        .unwrap_or(if old_world { "STONE" } else { "STONE_MIX" });
    let sub = if version < 1 && sub == "RESOURCES" {
        "STONE"
    } else {
        sub
    };
    d.subsurface =
        Terrain::from_enum_name(sub).ok_or_else(|| format!("unknown subsurface material {sub}"))?;
    let mut custom_biomes = HashMap::new();
    for b in s.list(s.reference(h, "customBiomes"))? {
        let Ok(id) = u8::try_from(s.int(b, "id", -1)) else {
            continue;
        };
        custom_biomes.insert(
            id,
            s.string_field(b, "name")
                .ok_or("missing custom biome name")?
                .into(),
        );
    }
    for (_, tile) in tiles {
        read_tile(s, tile, h, &mut d, layers, None)?;
    }
    Ok((
        anchor,
        ProjectDimension {
            dimension: d,
            minecraft_seed,
            ceiling_height,
            custom_biomes,
            source: h,
        },
    ))
}

impl World2 {
    pub fn load(mut input: impl Read) -> Result<Self> {
        let mut prefix = [0; 2];
        input.read_exact(&mut prefix)?;
        let mut input = Cursor::new(prefix).chain(input);
        if &prefix == b"PK" {
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            return Self::load_zip(Cursor::new(bytes));
        }
        Self::decode(Stream::read(GzDecoder::new(input))?, None)
    }
    /// Script worlds retain their editable tiles and layer objects across
    /// operations. Drop the duplicate Java tile buffers before exposing any
    /// object handles to the script host.
    pub fn load_script_file(input: impl Read + Seek) -> Result<Self> {
        Self::load_file(input)?.into_script_world()
    }
    /// WorldIO.load reads a GZIPInputStream at its current position.
    pub fn load_script_stream(input: impl Read) -> Result<Self> {
        Self::load_script_with_metadata(input, |_, _| {})
    }

    /// WorldIO reads one object, then one more only if the first is a map.
    /// Hand the caller the metadata before parsing a possibly damaged world.
    pub fn load_script_with_metadata(
        input: impl Read,
        mut metadata: impl FnMut(&Stream, Handle),
    ) -> Result<Self> {
        let mut s = Stream::empty();
        let mut header = false;
        let mut complete = false;
        s.roots = s.read_until(GzDecoder::new(input), |stream, h| {
            if !header
                && ([
                    "java.util.HashMap",
                    "java.util.TreeMap",
                    "java.util.Hashtable",
                    "java.util.concurrent.ConcurrentHashMap",
                    "java.util.Collections$UnmodifiableMap",
                    "java.util.Collections$SynchronizedMap",
                    "java.util.Collections$CheckedMap",
                    "java.util.Collections$SingletonMap",
                    "java.util.Collections$EmptyMap",
                ]
                .iter()
                .any(|name| stream.instance_of(h, name)))
            {
                metadata(stream, h);
                header = true;
                return Ok(false);
            }
            if !stream.legacy_world(h)
                && stream.class_name(h) != Some("org.pepsoft.worldpainter.World2")
            {
                let class = stream.class_name(h).unwrap_or_else(|| {
                    if stream.text(h).is_some() {
                        "java.lang.String"
                    } else {
                        "unknown"
                    }
                });
                return Err(format!("Object of unexpected type class {class} encountered").into());
            }
            complete = true;
            Ok(true)
        })?;
        if !complete {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        Self::decode(s, None)?.into_script_world()
    }
    fn into_script_world(mut self) -> Result<Self> {
        let world = &mut self;
        world.restore_script_palettes()?;
        let s = &mut world.stream;
        for p in world.dimensions.values() {
            s.set_field(
                p.source,
                "tiles",
                crate::object_stream::Field::Ref(Handle::default()),
            )?;
        }
        let mut roots = std::mem::take(&mut s.roots);
        let handles =
            roots
                .iter_mut()
                .chain(std::iter::once(&mut world.source))
                .chain(world.layers.values_mut().map(|(_, h)| h))
                .chain(world.dimensions.values_mut().flat_map(|p| {
                    std::iter::once(&mut p.source).chain(p.dimension.seed_handles())
                }));
        s.retain_part(1, handles);
        s.roots = roots;
        s.trim_arena();
        Ok(self)
    }
    pub fn import_tile_seeds(&mut self, source: &World2, tile: &mut Tile) -> Result<()> {
        if tile.seeds != Handle::default() {
            tile.seeds = self.stream.import_graph(&source.stream, tile.seeds)?;
        }
        Ok(())
    }
    pub fn load_file(mut input: impl Read + Seek) -> Result<Self> {
        let mut prefix = [0; 2];
        input.read_exact(&mut prefix)?;
        input.rewind()?;
        if &prefix == b"PK" {
            Self::load_zip(input)
        } else {
            Self::load(input)
        }
    }
    fn load_zip(input: impl Read + Seek) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(input)?;
        let mut stream = Stream::read(zip.by_name("world-data.bin")?)?;
        let mut parts = BTreeMap::new();
        let names: Vec<_> = zip
            .file_names()
            .map(|name| name.map(|s| s.into_owned()))
            .collect::<std::result::Result<_, _>>()?;
        for name in &names {
            if let Some(path) = name.strip_suffix("/dim-data.bin") {
                let roots = stream.read_part(zip.by_name(name)?)?;
                let [dim] = roots.as_slice() else {
                    return Err("invalid dimension stream".into());
                };
                if stream.class_name(*dim) != Some("org.pepsoft.worldpainter.Dimension") {
                    return Err("invalid dimension root".into());
                }
                parts.insert(path, (*dim, Vec::new()));
            }
        }
        for name in &names {
            let Some((path, filename)) = name.rsplit_once('/') else {
                continue;
            };
            let Some(region) = filename
                .strip_prefix("region-data-")
                .and_then(|v| v.strip_suffix(".bin"))
            else {
                continue;
            };
            let (rx, ry) = region.split_once(',').ok_or("invalid region name")?;
            let coords = (rx.parse::<i32>()?, ry.parse::<i32>()?);
            let (_, regions) = parts.get_mut(path).ok_or("region has no dimension")?;
            regions.push((coords, name));
        }
        let mut dimensions = BTreeMap::new();
        let mut layers = Layers::new();
        for (h, mut regions) in parts.into_values() {
            let (anchor, mut project) = read_dimension(&stream, h, &mut layers)?;
            let mut saved = HashMap::new();
            for key in stream.list(stream.reference(h, "customLayers"))? {
                // Dimension.readObject keeps the first layer of each ID.
                if let Ok(id) = stream.layer_id(key) {
                    saved.entry(id.to_owned()).or_insert(key);
                }
            }
            // Match Dimension.save's signed X then Y order, independent
            // of how the archive enumerates its file names.
            regions.sort_by_key(|&(coords, _)| coords);
            for (coords, name) in regions {
                let start = stream.checkpoint();
                let roots = stream.read_part(zip.by_name(name)?)?;
                let [list] = roots.as_slice() else {
                    return Err("invalid tile list stream".into());
                };
                if stream.class_name(*list) != Some("java.util.ArrayList") {
                    return Err("invalid region root".into());
                }
                let mut region_seeds = vec![];
                for tile in stream.list(*list)? {
                    let x = stream.int(tile, "x", 0);
                    let y = stream.int(tile, "y", 0);
                    if stream.class_name(tile) != Some("org.pepsoft.worldpainter.Tile")
                        || (x >> 2, y >> 2) != coords
                    {
                        return Err(format!("invalid tile in {name}").into());
                    }
                    if project.dimension.tile(x, y).is_some() {
                        return Err("duplicate region tile".into());
                    }
                    read_tile(
                        &stream,
                        tile,
                        h,
                        &mut project.dimension,
                        &mut layers,
                        Some(&saved),
                    )?;
                    let seeds = stream.reference(tile, "seeds");
                    if seeds != Handle::default() && stream.elements(seeds).next().is_some() {
                        region_seeds.push((x, y, seeds));
                    }
                }
                // Dimension.save writes a separate copy of each painted
                // layer (including object libraries) in every region.
                stream.retain_part(
                    start,
                    layers
                        .values_mut()
                        .map(|(_, handle)| handle)
                        .chain(region_seeds.iter_mut().map(|(_, _, h)| h)),
                );
                for (x, y, seeds) in region_seeds {
                    project.dimension.ensure_tile(x, y).seeds = seeds;
                }
            }
            if dimensions.insert(anchor, project).is_some() {
                return Err("duplicate dimension anchor".into());
            }
        }
        Self::decode(stream, Some((dimensions, layers)))
    }
    fn decode(
        s: Stream,
        parts: Option<(BTreeMap<Anchor, ProjectDimension>, Layers)>,
    ) -> Result<Self> {
        let source = s
            .roots
            .iter()
            .copied()
            .find(|&h| {
                s.class_name(h) == Some("org.pepsoft.worldpainter.World2") || s.legacy_world(h)
            })
            .ok_or("WorldPainter world root missing")?;
        let old_world = s.legacy_world(source);
        let name = s
            .string_field(source, "name")
            .unwrap_or("Generated World")
            .into();
        let pos = s.reference(source, "spawnPoint");
        let spawn = if old_world && pos == Handle::default() {
            [15, 0]
        } else {
            [s.int(pos, "x", 0), s.int(pos, "y", 0)]
        };
        let (mut dimensions, mut layers) = if let Some(parts) = parts {
            parts
        } else {
            let legacy_map = s.reference(source, "dimensions");
            let anchored_map = s.reference(source, "dimensionsByAnchor");
            let map = if anchored_map == Handle::default()
                || (s.int(source, "wpVersion", 0) < 10 && legacy_map != Handle::default())
            {
                legacy_map
            } else {
                anchored_map
            };
            let mut dimensions = BTreeMap::new();
            let mut layers = Layers::new();
            let parts = if old_world {
                vec![source]
            } else {
                s.entries(map)?.into_iter().map(|(_, h)| h).collect()
            };
            for h in parts {
                let (anchor, project) = read_dimension(&s, h, &mut layers)?;
                if dimensions.insert(anchor, project).is_some() {
                    return Err("duplicate dimension anchor".into());
                }
            }
            (dimensions, layers)
        };
        for project in dimensions.values_mut() {
            for (terrain, material) in s.custom_terrains(source) {
                project
                    .dimension
                    .set_terrain_biome(terrain, u8::try_from(s.int(material, "biome", -1)).ok());
            }
        }
        if dimensions.is_empty() {
            return Err("world has no dimensions".into());
        }
        // A World is migrated into a newly constructed World2, so it does
        // not pass through the old World2.readObject migrations.
        let version = if old_world {
            i32::MAX
        } else {
            s.int(source, "wpVersion", 0)
        };
        if version < 1 {
            let surface = Anchor {
                dim: 0,
                role: "DETAIL".into(),
                id: 0,
                invert: false,
            };
            if let Some(project) = dimensions.get_mut(&surface) {
                migrate_biomes(&s, source, &mut project.dimension)?;
            }
        }
        let mut repaired_terrains = Vec::new();
        if version < 8 {
            // The terrain registry is shared across dimensions. Only replace
            // missing slots actually painted in a saved tile.
            let mut needed = [false; 256];
            for project in dimensions.values() {
                for tile in project.dimension.tiles() {
                    for &ordinal in tile.terrain_ordinals() {
                        needed[ordinal as usize] = true;
                    }
                }
            }
            for (terrain, _) in s.custom_terrains(source) {
                needed[terrain.0 as usize] = false;
            }
            for slot in 1..=96 {
                let Some(terrain) = Terrain::from_enum_name(&format!("CUSTOM_{slot}")) else {
                    continue;
                };
                if needed[terrain.0 as usize] {
                    repaired_terrains.push((slot, terrain));
                    for project in dimensions.values_mut() {
                        project.dimension.set_terrain_biome(terrain, Some(1));
                    }
                }
            }
        }
        if version < 13 {
            migrate_floating_floors(&s, &mut dimensions, &layers)?;
        }
        crate::combined::register_children(&s, &mut layers)?;
        let mut world = Self {
            name,
            spawn,
            dimensions,
            layers,
            source,
            stream: s,
            repaired_terrains,
        };
        if old_world {
            world.migrate_original()?;
        } else if version < 3 {
            world.init_legacy_history(false)?;
        }
        Ok(world)
    }
}

// World2.readObject. In the old custom biome mode an absent tile buffer was
// zero-filled. Preserve it only when at least one tile had stored biome data.
fn migrate_biomes(s: &Stream, w: Handle, d: &mut Dimension) -> Result<()> {
    let algorithm = s.int(w, "biomeAlgorithm", 0);
    if algorithm == 7 || !d.has_layer(BIOME) {
        return Ok(());
    }
    let custom = (algorithm == 6 || s.int(w, "customBiomes", 0) != 0)
        && (algorithm == -1 || s.int(w, "allowMerging", 0) != 0);
    let coords = d.tiles().map(|t| (t.x, t.y)).collect::<Vec<_>>();
    for (x, y) in coords {
        let t = d.ensure_tile(x, y);
        if !custom {
            t.clear_layer(BIOME);
        } else if !t.layers().any(|l| l == BIOME) {
            t.load_layer(BIOME, vec![0; AREA])?;
        }
    }
    Ok(())
}

// Before World2 version 13 floating and cave floors shared the same role.
// The owning detail dimension's TunnelLayer disambiguates the floor id.
fn migrate_floating_floors(
    s: &Stream,
    dims: &mut BTreeMap<Anchor, ProjectDimension>,
    layers: &Layers,
) -> Result<()> {
    let mut moves = Vec::new();
    for anchor in dims.keys().filter(|a| a.role == "CAVE_FLOOR") {
        let parent = Anchor {
            role: "DETAIL".into(),
            id: 0,
            ..anchor.clone()
        };
        let Some(detail) = dims.get(&parent) else {
            continue;
        };
        // Dimension.readObject restores omitted custom layers from the
        // tile buffers and removes duplicates by ID, keeping the first.
        let saved = s.list(s.reference(detail.source, "customLayers"))?;
        let painted = layers.values().filter_map(|&(key, h)| {
            (s.class_name(h) == Some("org.pepsoft.worldpainter.layers.tunnel.TunnelLayer")
                && detail.dimension.has_layer(key))
            .then_some(h)
        });
        let mut seen = std::collections::HashSet::new();
        for l in saved.into_iter().chain(painted) {
            if seen.insert(s.layer_id(l)?)
                && s.class_name(l) == Some("org.pepsoft.worldpainter.layers.tunnel.TunnelLayer")
                && s.int(l, "wpVersion", 0) >= 4
                && s.string_field(l, "mode") == Some("FLOATING")
                && s.number(s.reference(l, "floorDimensionId"), "value") == Some(anchor.id as i64)
            {
                moves.push(anchor.clone());
                break;
            }
        }
    }
    for mut a in moves {
        let mut floor = dims.remove(&a).unwrap();
        floor.dimension.cave_floor = false;
        a.role = "FLOATING_FLOOR".into();
        if dims.insert(a, floor).is_some() {
            return Err("duplicate floating floor".into());
        }
    }
    Ok(())
}
