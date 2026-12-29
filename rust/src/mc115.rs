// SPDX-License-Identifier: GPL-3.0-or-later
//! MC115AnvilChunk is also the chunk implementation for WorldPainter's 1.17 platform.
use crate::{
    anvil::Result,
    chunk_factory::Chunk,
    export::Region,
    materials::NamedPalette,
    mc118::{block_state, compressed},
};
use fastnbt::{nbt, IntArray, LongArray, Value};
use std::{collections::HashMap, path::Path};

// PackedArrayCube(16, 4, true): indices span adjacent longs and a
// single-material section still has a full four-bit BlockStates array.
fn section(c: &Chunk, p: &NamedPalette, y: i32) -> Result<Option<Value>> {
    let mut palette = Vec::new();
    let mut reverse = HashMap::new();
    let mut indices = Vec::with_capacity(4096);
    let start = (16 * y) as usize;
    for h in start..start + 16 {
        for col in &c.columns {
            let id = col[h];
            let index = *reverse.entry(id).or_insert_with(|| {
                palette.push(id);
                palette.len() - 1
            });
            indices.push(index);
        }
    }
    let sky = c.nbt.sky_light.get(&y);
    let block = c.nbt.block_light.get(&y);
    if palette == [0]
        && [sky, block]
            .into_iter()
            .flatten()
            .all(|a| a.iter().all(|&b| b == 0))
    {
        return Ok(None);
    }
    let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(4) as usize;
    let mut words = vec![0i64; 64 * bits];
    for (i, index) in indices.into_iter().enumerate() {
        let bit = i * bits;
        let shift = bit % 64;
        words[bit / 64] |= (index as i64) << shift;
        if shift + bits > 64 {
            words[bit / 64 + 1] |= (index as i64) >> (64 - shift);
        }
    }
    let palette = palette
        .into_iter()
        .map(|id| block_state(p.state(id)))
        .collect::<Result<Vec<_>>>()?;
    let mut fields = HashMap::from([
        ("Y".into(), Value::Byte(y.try_into()?)),
        ("Palette".into(), Value::List(palette)),
        (
            "BlockStates".into(),
            Value::LongArray(LongArray::new(words)),
        ),
    ]);
    for (key, light) in [("SkyLight", sky), ("BlockLight", block)] {
        if let Some(bytes) = light {
            if bytes.len() != 2048 {
                return Err("invalid light section size".into());
            }
            fields.insert(key.into(), Value::ByteArray(bytes.clone()));
        }
    }
    Ok(Some(Value::Compound(fields)))
}
fn chunk(c: &Chunk, p: &NamedPalette) -> Result<Value> {
    if c.min != 0 || c.max % 16 != 0 || !(16..=2048).contains(&c.max) {
        return Err("invalid 1.15-1.17 chunk build limits".into());
    }
    let mut sections = Vec::new();
    for y in 0..c.max / 16 {
        if let Some(section) = section(c, p, y)? {
            sections.push(section);
        }
    }
    let biomes = IntArray::new(c.biomes.iter().flatten().map(|&id| i32::from(id)).collect());
    let extra = &c.nbt;
    Ok(nbt!({"DataVersion":2230,"Level":{
        "xPos":c.x,"zPos":c.z,"Status":"full","Sections":sections,"Biomes":biomes,
        "Entities":(&extra.entities),"TileEntities":(&extra.block_entities),
        "LiquidTicks":(&extra.fluid_ticks),"LastUpdate":extra.last_update,
        "isLightOn":(extra.light_on as i8),"InhabitedTime":extra.inhabited_time
    }}))
}
pub(crate) fn write_region(
    dir: &Path,
    region: &Region,
    p: &NamedPalette,
    seconds: u32,
) -> Result<()> {
    let terrain = dir.join("region");
    std::fs::create_dir_all(&terrain)?;
    region.write(&terrain, seconds, |c| compressed(chunk(c, p)?))
}

// Java116Level uses the layered biome source in the overworld.
pub(crate) fn dimension(key: &str, settings: &str, seed: i64) -> Value {
    let source = match key {
        "minecraft:the_end" => nbt!({"type":key,"seed":seed}),
        "minecraft:the_nether" => {
            nbt!({"type":"minecraft:multi_noise","preset":"minecraft:nether","seed":seed})
        }
        _ => {
            nbt!({"type":"minecraft:vanilla_layered","large_biomes":((settings=="minecraft:large_biomes") as i8),"seed":seed})
        }
    };
    let settings = if settings == "minecraft:large_biomes" {
        "minecraft:overworld"
    } else {
        settings
    };
    nbt!({"type":key,"generator":{"type":"minecraft:noise","settings":settings,"seed":seed,"biome_source":source}})
}
