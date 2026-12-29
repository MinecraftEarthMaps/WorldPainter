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

fn numeric(state: &str) -> Option<u16> {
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
    let name = match name {
        "short_grass" => "grass",
        "dirt_path" => "grass_path",
        other => other,
    };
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
    Ok(
        nbt!({"Level":{"xPos":c.x,"zPos":c.z,"Sections":sections,"Biomes":biomes,
            "HeightMap":heights,"Entities":(&extra.entities),"TileEntities":(&extra.block_entities),
            "LastUpdate":extra.last_update,"InhabitedTime":extra.inhabited_time,
            "LightPopulated":(extra.light_on as i8),"TerrainPopulated":(c.terrain_populated as i8)
        }}),
    )
}
pub(crate) fn write_region(
    dir: &Path,
    region: &Region,
    p: &NamedPalette,
    seconds: u32,
) -> Result<()> {
    let terrain = dir.join("region");
    std::fs::create_dir_all(&terrain)?;
    let ids = (0..p.state_count())
        .map(|id| numeric(p.state(id as u16)))
        .collect::<Vec<_>>();
    region.write(&terrain, seconds, |c| compressed(anvil_chunk(c, &ids, p)?))
}
