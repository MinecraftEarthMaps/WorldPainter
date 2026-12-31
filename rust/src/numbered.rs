// SPDX-License-Identifier: GPL-3.0-or-later
//! Material's legacy identities and MC12AnvilChunk.
use crate::{
    anvil::Result, chunk_factory::Chunk, export::Region, materials::NamedPalette,
    mc118::compressed_legacy,
};
use fastnbt::{nbt, ByteArray, IntArray, Value};
use std::{collections::HashMap, path::Path, sync::OnceLock};

struct Spec {
    combined: u16,
    required: Vec<String>,
    hash: u32,
}

#[derive(Default)]
struct LegacyTable {
    by_name: HashMap<String, Vec<Spec>>,
    by_number: HashMap<u16, String>,
    by_identity: HashMap<String, u16>,
}

// Jackson decodes each legacy spec as a Map containing two Integers,
// a String and optionally a Map<String,String>. Java Map.hashCode sums
// entry hashes (key XOR value), including the nested properties map.
fn spec_hash(row: &serde_json::Value) -> u32 {
    use crate::object_stream::string_hash;
    let mut hash = 0u32;
    for (key, value) in row.as_object().unwrap() {
        let value = match value {
            serde_json::Value::String(text) => string_hash(text),
            serde_json::Value::Number(n) => n.as_u64().unwrap() as u32,
            serde_json::Value::Object(properties) => properties.iter().fold(0u32, |sum, (k, v)| {
                sum.wrapping_add(string_hash(k) ^ string_hash(v.as_str().unwrap()))
            }),
            _ => unreachable!("unexpected legacy block spec field"),
        };
        hash = hash.wrapping_add(string_hash(key) ^ value);
    }
    hash ^ (hash >> 16)
}

fn legacy_table() -> &'static LegacyTable {
    const BLOCKS: &str = include_str!(
        "../../WorldPainter/WPCore/src/main/resources/org/pepsoft/minecraft/legacy-mc-blocks.json"
    );
    static TABLE: OnceLock<LegacyTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = LegacyTable::default();
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(BLOCKS).expect("WPCore legacy block table");
        for row in rows.into_iter().filter(|r| r.is_object()) {
            let name = row["name"].as_str().unwrap();
            let id = row["blockId"].as_u64().unwrap() as u16;
            let data = row["dataValue"].as_u64().unwrap() as u16;
            let combined = id * 16 + data;
            let required: Vec<_> = row["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| format!("{k}={}", v.as_str().unwrap()))
                .collect();
            let state = crate::materials::named_state(name, required.clone());
            table.by_number.insert(combined, state);
            table
                .by_name
                .entry(name.trim_start_matches("minecraft:").into())
                .or_default()
                .push(Spec {
                    combined,
                    required,
                    hash: spec_hash(&row),
                });
        }
        // Material initialises ALL_MATERIALS in ascending combined ID
        // order. Equal identities overwrite earlier entries.
        for n in 0..4096 {
            if let Some(state) = table.by_number.get(&n) {
                table
                    .by_identity
                    .insert(state.trim_start_matches("minecraft:").into(), n);
            }
        }
        table
    })
}

pub(crate) fn exact_identity(state: &str) -> Option<u16> {
    if state.starts_with("legacy:block_") {
        let n = numeric(state)?;
        return (state == crate::materials::legacy_state(i64::from(n >> 4), i64::from(n & 15)))
            .then_some(n);
    }
    legacy_table()
        .by_identity
        .get(state.strip_prefix("minecraft:").unwrap_or(state))
        .copied()
}

pub(crate) fn legacy_name(block: i64, data: i64) -> Option<&'static str> {
    if !(0..256).contains(&block) || !(0..16).contains(&data) {
        return None;
    }
    legacy_table()
        .by_number
        .get(&((block * 16 + data) as u16))
        .map(String::as_str)
}

// A transformed Material is looked up by identity first, then matched
// against the legacy specs in Java HashSet order. Aliases used
// when generating plants and ground cover do not participate in this check.
pub(crate) fn identity_number(state: &str) -> Option<u16> {
    let state = state.strip_prefix("minecraft:").unwrap_or(state);
    exact_identity(state).or_else(|| {
        let (name, fields) = state.split_once('[').unwrap_or((state, ""));
        if name.starts_with("legacy:block_") {
            numeric(state)
        } else {
            let specs = legacy_table().by_name.get(name)?;
            let mask = ((specs.len() * 4).div_ceil(3).max(16).next_power_of_two() - 1) as u32;
            // HashSet visits low buckets first, retaining insertion order
            // within each bucket. min_by_key retains the first equal item.
            specs
                .iter()
                .filter(|s| s.matches(fields.trim_end_matches(']')))
                .min_by_key(|s| s.hash & mask)
                .map(|s| s.combined)
        }
    })
}

pub(crate) fn numeric(state: &str) -> Option<u16> {
    let (name, fields) = state.split_once('[').unwrap_or((state, ""));
    let fields = fields.trim_end_matches(']');
    if let Some(block) = name.strip_prefix("legacy:block_") {
        let id = block.parse::<u16>().ok()?;
        let data = fields
            .split(',')
            .find_map(|p| p.strip_prefix("data_value="))?
            .parse::<u16>()
            .ok()?;
        return (id < 4096 && data < 16).then(|| id * 16 + data);
    }
    if name == "dead_bush" {
        return Some(32 << 4);
    }
    let name = match name {
        "short_grass" => "grass",
        "dirt_path" => "grass_path",
        other => other,
    };
    // DoubleHighPlant.getMaterial returns BLK_LARGE_FLOWERS with data 8
    // for every upper half on platforms without named blocks.
    if matches!(
        name,
        "sunflower" | "lilac" | "tall_grass" | "large_fern" | "rose_bush" | "peony"
    ) && fields.split(',').any(|f| f == "half=upper")
    {
        return Some((175 << 4) | 8);
    }
    // Snow coverage was implicit in pre-flattening grass and soil blocks.
    let fields = fields.replace("snowy=true", "snowy=false");
    if fields.split(',').any(|f| f == "level=0") {
        match name {
            "water" => return Some(9 << 4),
            "lava" => return Some(11 << 4),
            _ => (),
        }
    }
    legacy_table()
        .by_name
        .get(name)?
        .iter()
        .find(|s| s.matches(&fields))
        .map(|s| s.combined)
}

impl Spec {
    fn matches(&self, fields: &str) -> bool {
        self.required
            .iter()
            .all(|pair| fields.split(',').any(|f| f == pair))
    }
}

fn put(bytes: &mut [i8], i: usize, n: u16) {
    bytes[i / 2] |= ((n & 15) << ((i % 2) * 4)) as i8;
}
fn light(c: &Chunk, y: i32, default_sky: i8) -> (ByteArray, ByteArray) {
    let sky = c
        .nbt
        .sky_light
        .get(&y)
        .cloned()
        .unwrap_or_else(|| ByteArray::new(vec![default_sky; 2048]));
    let block = c
        .nbt
        .block_light
        .get(&y)
        .cloned()
        .unwrap_or_else(|| ByteArray::new(vec![0; 2048]));
    (sky, block)
}
fn section(c: &Chunk, y: i32, ids: &[Option<u16>], p: &NamedPalette) -> Result<Option<Value>> {
    let mut blocks = vec![0i8; 4096];
    let mut data = vec![0i8; 2048];
    let mut add = vec![0i8; 2048];
    for j in 0..16 {
        for (i, col) in c.columns.iter().enumerate() {
            let state = col[y as usize * 16 + j];
            let n = ids[state as usize]
                .ok_or_else(|| format!("no numeric block ID for {}", p.state(state)))?;
            let offset = j * 256 + i;
            blocks[offset] = (n >> 4) as i8;
            put(&mut data, offset, n);
            put(&mut add, offset, n >> 12);
        }
    }
    let (sky, block) = light(c, y, -1);
    let high = add.iter().any(|&v| v != 0);
    if !high
        && blocks
            .iter()
            .chain(&data)
            .chain(block.iter())
            .all(|&b| b == 0)
        && sky.iter().all(|&b| b == -1)
    {
        return Ok(None);
    }
    let mut fields = HashMap::from([
        ("Y".into(), Value::Byte(y as i8)),
        ("Blocks".into(), Value::ByteArray(ByteArray::new(blocks))),
        ("Data".into(), Value::ByteArray(ByteArray::new(data))),
        ("SkyLight".into(), Value::ByteArray(sky)),
        ("BlockLight".into(), Value::ByteArray(block)),
    ]);
    if high {
        fields.insert("Add".into(), Value::ByteArray(ByteArray::new(add)));
    }
    Ok(Some(Value::Compound(fields)))
}
fn anvil_chunk(c: &Chunk, ids: &[Option<u16>], p: &NamedPalette) -> Result<Value> {
    if c.min != 0 || c.max != 256 {
        return Err("1.2–1.12 Anvil requires build limits 0..256".into());
    }
    let mut sections = Vec::new();
    for y in 0..16 {
        if let Some(v) = section(c, y, ids, p)? {
            sections.push(v);
        }
    }
    let extra = &c.nbt;
    let biomes = ByteArray::new(
        (0..256)
            .map(|i| {
                extra
                    .column_ids
                    .as_ref()
                    .map_or_else(|| c.biomes[0][(i % 16) / 4 + (i / 64) * 4], |b| b[i])
                    as i8
            })
            .collect(),
    );
    let heights = IntArray::new(c.heights.to_vec());
    let mut tag = nbt!({"Level":{"xPos":c.x,"zPos":c.z,"Sections":sections,
        "HeightMap":heights,
        "LastUpdate":extra.last_update,"InhabitedTime":extra.inhabited_time,
        "LightPopulated":(extra.light_on as i8),"TerrainPopulated":(c.terrain_populated as i8)
    }});
    extra.write_legacy_biomes(&mut tag, Value::ByteArray(biomes))?;
    Ok(tag)
}
pub(crate) fn write_region(
    dir: &Path,
    region: &Region,
    p: &NamedPalette,
    seconds: u32,
    mcregion: bool,
) -> Result<()> {
    let terrain = dir.join("region");
    std::fs::create_dir_all(&terrain)?;
    let ids = p.numbers();
    if mcregion {
        let (x, z) = region.coords;
        crate::anvil::region_file(&terrain, [x, z], seconds, true, |x, z| {
            region
                .chunks
                .get(&(x, z))
                .map(|c| compressed_legacy(region_chunk(c, ids, p)?, &c.nbt))
                .transpose()
        })
    } else {
        region.write(&terrain, seconds, |c| {
            compressed_legacy(anvil_chunk(c, ids, p)?, &c.nbt)
        })
    }
}

// MCRegionChunk stores y contiguous, followed by z and x. The light buffers
// in ChunkData use Anvil order, so transpose the nibbles with the blocks.
fn region_chunk(c: &Chunk, ids: &[Option<u16>], p: &NamedPalette) -> Result<Value> {
    if c.min != 0 || !(32..=2048).contains(&c.max) || !(c.max as u32).is_power_of_two() {
        return Err("invalid MCRegion build height".into());
    }
    let height = c.max as usize;
    let mut blocks = vec![0i8; 256 * height];
    let mut data = vec![0i8; 128 * height];
    let mut sky = vec![0i8; 128 * height];
    let mut block = vec![0i8; 128 * height];
    for y in 0..c.max / 16 {
        let (sun, emission) = light(c, y, 0);
        for (i, col) in c.columns.iter().enumerate() {
            let base = ((i % 16) * 16 + i / 16) * height + y as usize * 16;
            for j in 0..16 {
                let state = col[y as usize * 16 + j];
                let n = ids[state as usize]
                    .ok_or_else(|| format!("no numeric block ID for {}", p.state(state)))?;
                blocks[base + j] = (n >> 4) as i8;
                put(&mut data, base + j, n);
                let idx = j * 128 + i / 2;
                let shift = (i % 2) * 4;
                put(&mut sky, base + j, (sun[idx] as u8 >> shift) as u16);
                put(&mut block, base + j, (emission[idx] as u8 >> shift) as u16);
            }
        }
    }
    let heights = ByteArray::new(c.heights.iter().map(|&h| h.min(255) as i8).collect());
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64;
    Ok(
        nbt!({"Level":{"xPos":c.x,"zPos":c.z,"Blocks":ByteArray::new(blocks),"Data":ByteArray::new(data),
        "SkyLight":ByteArray::new(sky),"BlockLight":ByteArray::new(block),"HeightMap":heights,
        "LastUpdate":ms,"TerrainPopulated":(c.terrain_populated as i8)}}),
    )
}

pub(crate) fn height_files(path: &Path, max: i32) -> Result<()> {
    if max == 128 {
        return Ok(());
    }
    if !(32..=2048).contains(&max) || !(max as u32).is_power_of_two() {
        return Err("invalid MCRegion build height".into());
    }
    let exp = max.ilog2();
    let date = chrono::Utc::now().format("%a %b %d %T UTC %Y").to_string();
    std::fs::write(
        path.join("maxheight.txt"),
        format!("#DynamicHeight Save Format 2\n#{date}\nheight={exp}\n"),
    )?;
    std::fs::write(path.join("Height.txt"),format!("#HeightMod 1.5\n#{date}\nheight={exp}\nversion=1\nmidheight={max}.0\nwaterlevel={}.0\ngenheight={max}.0\n",max/2-2))?;
    Ok(())
}
