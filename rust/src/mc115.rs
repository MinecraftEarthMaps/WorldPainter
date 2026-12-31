// SPDX-License-Identifier: GPL-3.0-or-later
//! MC115AnvilChunk is also the chunk implementation for WorldPainter's 1.17 platform.
use crate::{
    anvil::Result,
    chunk_factory::Chunk,
    export::Region,
    materials::NamedPalette,
    mc118::{block_state, compressed_legacy},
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
        for col in c.columns.iter() {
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
    let mut tag = nbt!({"DataVersion":2230,"Level":{
        "xPos":c.x,"zPos":c.z,"Status":"full","Sections":sections,
        "LiquidTicks":(&extra.fluid_ticks),"LastUpdate":extra.last_update,
        "isLightOn":(extra.light_on as i8),"InhabitedTime":extra.inhabited_time
    }});
    extra.write_legacy_biomes(&mut tag, Value::IntArray(biomes))?;
    Ok(tag)
}
pub(crate) fn write_region(
    dir: &Path,
    region: &Region,
    p: &NamedPalette,
    seconds: u32,
) -> Result<()> {
    let terrain = dir.join("region");
    std::fs::create_dir_all(&terrain)?;
    region.write(&terrain, seconds, |c| {
        compressed_legacy(chunk(c, p)?, &c.nbt)
    })
}

// Java116Level uses the layered biome source in the overworld.
pub(crate) fn dimension(key: &str, settings: &str, seed: i64) -> Value {
    let source = match settings {
        "minecraft:end" => nbt!({"type":"minecraft:the_end","seed":seed}),
        "minecraft:nether" => {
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

// SuperflatPreset.toMinecraft1_15_2 uses Minecraft1_17Biomes.BIOME_NAMES,
// including names which were subsequently merged or renamed in 1.18.
pub(crate) fn biome_name(id: i32) -> &'static str {
    match id {
        0 => "minecraft:ocean",
        1 => "minecraft:plains",
        2 => "minecraft:desert",
        3 => "minecraft:mountains",
        4 => "minecraft:forest",
        5 => "minecraft:taiga",
        6 => "minecraft:swamp",
        7 => "minecraft:river",
        8 => "minecraft:nether_wastes",
        9 => "minecraft:the_end",
        10 => "minecraft:frozen_ocean",
        11 => "minecraft:frozen_river",
        12 => "minecraft:snowy_tundra",
        13 => "minecraft:snowy_mountains",
        14 => "minecraft:mushroom_fields",
        15 => "minecraft:mushroom_field_shore",
        16 => "minecraft:beach",
        17 => "minecraft:desert_hills",
        18 => "minecraft:wooded_hills",
        19 => "minecraft:taiga_hills",
        20 => "minecraft:mountain_edge",
        21 => "minecraft:jungle",
        22 => "minecraft:jungle_hills",
        23 => "minecraft:jungle_edge",
        24 => "minecraft:deep_ocean",
        25 => "minecraft:stone_shore",
        26 => "minecraft:snowy_beach",
        27 => "minecraft:birch_forest",
        28 => "minecraft:birch_forest_hills",
        29 => "minecraft:dark_forest",
        30 => "minecraft:snowy_taiga",
        31 => "minecraft:snowy_taiga_hills",
        32 => "minecraft:giant_tree_taiga",
        33 => "minecraft:giant_tree_taiga_hills",
        34 => "minecraft:wooded_mountains",
        35 => "minecraft:savanna",
        36 => "minecraft:savanna_plateau",
        37 => "minecraft:badlands",
        38 => "minecraft:wooded_badlands_plateau",
        39 => "minecraft:badlands_plateau",
        40 => "minecraft:small_end_islands",
        41 => "minecraft:end_midlands",
        42 => "minecraft:end_highlands",
        43 => "minecraft:end_barrens",
        44 => "minecraft:warm_ocean",
        45 => "minecraft:lukewarm_ocean",
        46 => "minecraft:cold_ocean",
        47 => "minecraft:deep_warm_ocean",
        48 => "minecraft:deep_lukewarm_ocean",
        49 => "minecraft:deep_cold_ocean",
        50 => "minecraft:deep_frozen_ocean",
        127 => "minecraft:the_void",
        129 => "minecraft:sunflower_plains",
        130 => "minecraft:desert_lakes",
        131 => "minecraft:gravelly_mountains",
        132 => "minecraft:flower_forest",
        133 => "minecraft:taiga_mountains",
        134 => "minecraft:swamp_hills",
        140 => "minecraft:ice_spikes",
        149 => "minecraft:modified_jungle",
        151 => "minecraft:modified_jungle_edge",
        155 => "minecraft:tall_birch_forest",
        156 => "minecraft:tall_birch_hills",
        157 => "minecraft:dark_forest_hills",
        158 => "minecraft:snowy_taiga_mountains",
        160 => "minecraft:giant_spruce_taiga",
        161 => "minecraft:giant_spruce_taiga_hills",
        162 => "minecraft:modified_gravelly_mountains",
        163 => "minecraft:shattered_savanna",
        164 => "minecraft:shattered_savanna_plateau",
        165 => "minecraft:eroded_badlands",
        166 => "minecraft:modified_wooded_badlands_plateau",
        167 => "minecraft:modified_badlands_plateau",
        168 => "minecraft:bamboo_jungle",
        169 => "minecraft:bamboo_jungle_hills",
        170 => "minecraft:soul_sand_valley",
        171 => "minecraft:crimson_forest",
        172 => "minecraft:warped_forest",
        173 => "minecraft:basalt_deltas",
        174 => "minecraft:dripstone_caves",
        175 => "minecraft:lush_caves",
        _ => "minecraft:plains",
    }
}

use crate::{
    object_stream::Handle,
    world_io::{ProjectDimension, World2},
};

// Java115Level stores one overworld generator in the root Data compound.
pub(crate) fn level_settings(
    data: &mut HashMap<String, Value>,
    w: &World2,
    surface: &ProjectDimension,
    platform_version: i32,
    empty_lists: &mut Vec<crate::jnbt::EmptyList>,
) -> Result<()> {
    let s = &w.stream;
    let border = surface
        .dimension
        .border
        .endless_preset(&surface.dimension, s.roof_type(surface.source));
    let (kind, seed, generator) = if border.is_some() {
        ("FLAT", surface.minecraft_seed, Handle::default())
    } else {
        w.generator_settings(0, surface)
    };
    let settings = s.reference(generator, "settings");
    data.remove("WorldGenSettings");
    data.insert("RandomSeed".into(), Value::Long(seed));
    data.insert("MapFeatures".into(), Value::Byte(w.map_features() as i8));
    let (name, version) = match kind {
        "DEFAULT" | "NETHER" | "END" if platform_version == 0 => ("DEFAULT", None),
        "LARGE_BIOMES" | "AMPLIFIED" if platform_version == 0 => {
            return Err("unsupported MCRegion generator".into())
        }
        "DEFAULT" | "NETHER" | "END" => ("default", Some(1)),
        "LARGE_BIOMES" => ("largeBiomes", Some(0)),
        "AMPLIFIED" => ("amplified", Some(0)),
        "FLAT" => {
            let border_is_void = border.as_ref().is_some_and(|p| p.biome == 127);
            let mut flat = match border {
                Some(value) => value,
                None => crate::superflat::Preset::load(w, generator, platform_version)?,
            };
            if platform_version == 0 && border_is_void {
                flat.biome = 1;
            }
            let options = if platform_version <= 1343 {
                Value::String(flat.legacy_string())
            } else {
                if flat.layers.is_empty() {
                    crate::jnbt::EmptyList::compounds(
                        empty_lists,
                        &["Data", "generatorOptions", "layers"],
                    );
                }
                flat.compound()
            };
            data.insert("generatorOptions".into(), options);
            (
                if platform_version == 0 {
                    "FLAT"
                } else {
                    "flat"
                },
                None,
            )
        }
        "CUSTOM" => {
            if settings != Handle::default() {
                data.insert(
                    "generatorOptions".into(),
                    s.nbt_at(settings, &["Data", "generatorOptions"], empty_lists)?,
                );
            }
            (
                s.string_field(generator, "name")
                    .or_else(|| s.string_field(w.source, "generatorName"))
                    .ok_or("missing custom generator name")?,
                None,
            )
        }
        "UNKNOWN" => return Ok(()),
        other => return Err(format!("unsupported generator {other} for Java 1.15").into()),
    };
    data.insert("generatorName".into(), Value::String(name.into()));
    if let Some(n) = version {
        data.insert("generatorVersion".into(), Value::Int(n));
    }
    Ok(())
}
