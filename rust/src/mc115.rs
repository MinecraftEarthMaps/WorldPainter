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
    let mut tag = nbt!({"DataVersion":2230,"Level":{
        "xPos":c.x,"zPos":c.z,"Status":"full","Sections":sections,
        "Entities":(&extra.entities),"TileEntities":(&extra.block_entities),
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
    region.write(&terrain, seconds, |c| compressed(chunk(c, p)?))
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
fn biome_name(id: i32) -> &'static str {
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
    object_stream::{Handle, Stream},
    world_io::{ProjectDimension, World2},
};

fn flat_options(
    s: &Stream,
    preset: Handle,
    flat: Value,
    endless: bool,
    version: i32,
) -> Result<Value> {
    // Reuse the border layer calculation and the common Superflat default.
    let Value::Compound(mut dim) = flat else {
        return Err("invalid flat dimension".into());
    };
    let Some(Value::Compound(mut generator)) = dim.remove("generator") else {
        return Err("invalid flat generator".into());
    };
    let Some(Value::Compound(mut options)) = generator.remove("settings") else {
        return Err("missing flat settings".into());
    };
    let mut structures = HashMap::new();
    if endless {
        if version == 0
            && matches!(options.get("biome"),Some(Value::String(name)) if name=="minecraft:the_void")
        {
            options.insert("biome".into(), Value::String("minecraft:plains".into()));
        }
        if options.get("features") == Some(&Value::Byte(1)) {
            for name in [
                "mineshaft",
                "biome_1",
                "dungeon",
                "decoration",
                "oceanmonument",
            ] {
                structures.insert(name.to_owned(), Value::Compound(HashMap::new()));
            }
        }
    } else {
        let biome = s
            .string_field(preset, "biomeName")
            .unwrap_or_else(|| biome_name(s.int(preset, "biome", 1)));
        options.insert("biome".into(), Value::String(biome.to_owned()));
        // SuperflatPreset.readObject converts the old Set<Structure>
        // into a map with an empty parameter compound for every entry.
        let legacy = s.reference(preset, "structures");
        let entries = if legacy != Handle::default() {
            s.set_elements(legacy)?
                .into_iter()
                .map(|key| (key, Handle::default()))
                .collect()
        } else {
            s.entries(s.reference(preset, "structuresMap"))?
        };
        for (key, map) in entries {
            let name = s
                .text(key)
                .ok_or("invalid structure name")?
                .to_ascii_lowercase();
            let mut params = HashMap::new();
            for (k, v) in s.entries(map)? {
                params.insert(
                    s.text(k).ok_or("invalid structure key")?.to_owned(),
                    Value::String(s.text(v).ok_or("invalid structure value")?.to_owned()),
                );
            }
            structures.insert(name, Value::Compound(params));
        }
    }
    options.remove("features");
    options.remove("lakes");
    options.insert("structures".into(), Value::Compound(structures));
    // Only the 1.15 compound serializer narrows thickness to a short.
    if version <= 1343 {
        return Ok(Value::Compound(options));
    }
    if let Some(Value::List(layers)) = options.get_mut("layers") {
        for layer in layers {
            if let Value::Compound(fields) = layer {
                if let Some(Value::Int(n)) = fields.remove("height") {
                    fields.insert("height".into(), Value::Short(n as i16));
                }
            }
        }
    }
    Ok(Value::Compound(options))
}

// Java115Level stores one overworld generator in the root Data compound.
pub(crate) fn level_settings(
    data: &mut HashMap<String, Value>,
    w: &World2,
    surface: &ProjectDimension,
    platform_version: i32,
) -> Result<()> {
    let s = &w.stream;
    let generator = s.reference(surface.source, "generator");
    let settings = s.reference(generator, "settings");
    let key = "minecraft:overworld";
    let border = surface
        .dimension
        .border
        .endless_preset(&surface.dimension, s.roof_type(surface.source));
    let (kind, seed) = if border.is_some() {
        ("FLAT", surface.minecraft_seed)
    } else {
        w.generator_settings(0, surface)
    };
    data.remove("WorldGenSettings");
    data.insert("RandomSeed".into(), Value::Long(seed));
    data.insert(
        "MapFeatures".into(),
        Value::Byte(s.int(w.source, "mapFeatures", 1) as i8),
    );
    let (name, version) = match kind {
        "DEFAULT" | "NETHER" | "END" if platform_version == 0 => ("DEFAULT", None),
        "LARGE_BIOMES" | "AMPLIFIED" if platform_version == 0 => {
            return Err("unsupported MCRegion generator".into())
        }
        "DEFAULT" | "NETHER" | "END" => ("default", Some(1)),
        "LARGE_BIOMES" => ("largeBiomes", Some(0)),
        "AMPLIFIED" => ("amplified", Some(0)),
        "FLAT" => {
            let endless = border.is_some();
            let flat = match border {
                Some(value) => value,
                None => crate::superflat::Preset::load(s, generator, platform_version)?,
            };
            let options =
                flat_options(s, settings, flat.dimension(key), endless, platform_version)?;
            let options = if platform_version <= 1343 {
                let biome = if endless {
                    None
                } else {
                    Some(s.int(settings, "biome", 1))
                };
                flat_string(options, biome, settings == Handle::default() && !endless)?
            } else {
                options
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
                data.insert("generatorOptions".into(), s.nbt(settings)?);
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

// SuperflatPreset.toMinecraft1_12_2, version 3 generatorOptions string.
fn flat_string(options: Value, biome: Option<i32>, default_preset: bool) -> Result<Value> {
    let Value::Compound(opts) = options else {
        return Err("invalid flat preset".into());
    };
    let biome = biome.unwrap_or_else(|| match opts.get("biome") {
        Some(Value::String(name)) if name == "minecraft:the_void" => 127,
        Some(Value::String(name)) if name == "minecraft:ocean" => 0,
        _ => 1,
    });
    let mut layers = Vec::new();
    if let Some(Value::List(list)) = opts.get("layers") {
        for layer in list {
            let Value::Compound(fields) = layer else {
                return Err("invalid flat layer".into());
            };
            let (Some(Value::Int(n)), Some(Value::String(block))) =
                (fields.get("height"), fields.get("block"))
            else {
                return Err("missing flat layer data".into());
            };
            let name = if default_preset && block == "minecraft:grass_block" {
                "minecraft:grass"
            } else {
                block
            };
            layers.push(if *n == 1 {
                name.to_owned()
            } else {
                format!("{n}*{name}")
            });
        }
    }
    let mut structures = Vec::new();
    if let Some(Value::Compound(map)) = opts.get("structures") {
        for (key, params) in map {
            let Value::Compound(params) = params else {
                return Err("invalid structure parameters".into());
            };
            let mut values = Vec::new();
            for (k, v) in params {
                let Value::String(v) = v else {
                    return Err("invalid structure parameter".into());
                };
                values.push(format!("{k}={v}"));
            }
            values.sort();
            structures.push(if values.is_empty() {
                key.clone()
            } else {
                format!("{key}({})", values.join(" "))
            });
        }
    }
    structures.sort();
    Ok(Value::String(format!(
        "3;{};{biome};{}",
        layers.join(","),
        structures.join(",")
    )))
}
