// SPDX-License-Identifier: GPL-3.0-or-later
//! Material's legacy identities and MC12AnvilChunk.
use crate::{
    anvil::Result, chunk_factory::Chunk, export::Region, materials::NamedPalette, mc118::compressed,
};
use fastnbt::{nbt, ByteArray, IntArray, Value};
use std::{collections::HashMap, path::Path, sync::OnceLock};

struct Spec {
    combined: u16,
    required: Vec<String>,
}

pub(crate) fn numeric(state: &str) -> Option<u16> {
    static TABLE: OnceLock<HashMap<String, Vec<Spec>>> = OnceLock::new();
    let table=TABLE.get_or_init(||{
        let mut table=HashMap::<String,Vec<Spec>>::new();
        let rows:Vec<serde_json::Value>=serde_json::from_str(include_str!("../../WorldPainter/WPCore/src/main/resources/org/pepsoft/minecraft/legacy-mc-blocks.json")).expect("WPCore legacy block table");
        for row in rows.into_iter().filter(|r|r.is_object()){
            let key=row["name"].as_str().unwrap();
            let id=row["blockId"].as_u64().unwrap() as u16;
            let data=row["dataValue"].as_u64().unwrap() as u16;
            let required=row["properties"].as_object().into_iter().flatten().map(|(k,v)|format!("{k}={}",v.as_str().unwrap())).collect();
            table.entry(key.trim_start_matches("minecraft:").into()).or_default().push(Spec{combined:id*16+data,required});
        }
        table
    });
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
    table
        .get(name)?
        .iter()
        .find(|spec| {
            spec.required
                .iter()
                .all(|pair| fields.split(',').any(|f| f == pair))
        })
        .map(|s| s.combined)
}
fn put(bytes: &mut [i8], i: usize, n: u16) {
    bytes[i / 2] |= ((n & 15) << ((i % 2) * 4)) as i8;
}
fn light(c: &Chunk, y: i32) -> (ByteArray, ByteArray) {
    let sky = c.nbt.sky_light.get(&y).cloned().unwrap_or_else(|| {
        let below = c.nbt.sky_light.keys().any(|&k| k > y);
        ByteArray::new(vec![if below { 0 } else { -1 }; 2048])
    });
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
    let (sky, block) = light(c, y);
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
        "HeightMap":heights,"Entities":(&extra.entities),"TileEntities":(&extra.block_entities),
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
                .map(|c| compressed(region_chunk(c, ids, p)?))
                .transpose()
        })
    } else {
        region.write(&terrain, seconds, |c| compressed(anvil_chunk(c, ids, p)?))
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
        let (sun, emission) = light(c, y);
        for (i, col) in c.columns.iter().enumerate() {
            let base = ((i % 16) * 16 + i / 16) * height + y as usize * 16;
            for j in 0..16 {
                let state = col[y as usize * 16 + j];
                let n = ids[state as usize]
                    .ok_or_else(|| format!("no numeric block ID for {}", p.state(state)))?;
                if n >> 4 > 255 {
                    return Err(format!("MCRegion block ID {} exceeds eight bits", n >> 4).into());
                }
                blocks[base + j] = (n >> 4) as i8;
                put(&mut data, base + j, n);
                let idx = j * 128 + i / 2;
                let shift = (i % 2) * 4;
                if c.nbt.light_on || !c.nbt.sky_light.is_empty() {
                    put(&mut sky, base + j, (sun[idx] as u8 >> shift) as u16);
                }
                put(&mut block, base + j, (emission[idx] as u8 >> shift) as u16);
            }
        }
    }
    let heights = ByteArray::new(c.heights.iter().map(|&h| h.clamp(0, 255) as i8).collect());
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64;
    Ok(
        nbt!({"Level":{"xPos":c.x,"zPos":c.z,"Blocks":ByteArray::new(blocks),"Data":ByteArray::new(data),
        "SkyLight":ByteArray::new(sky),"BlockLight":ByteArray::new(block),"HeightMap":heights,
        "Entities":(&c.nbt.entities),"TileEntities":(&c.nbt.block_entities),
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
    std::fs::write(
        path.join("maxheight.txt"),
        format!("#DynamicHeight Save Format 2\nheight={exp}\n"),
    )?;
    std::fs::write(path.join("Height.txt"),format!("#HeightMod 1.5\nheight={exp}\nversion=1\nmidheight={max}.0\nwaterlevel={}.0\ngenheight={max}.0\n",max/2-2))?;
    Ok(())
}
