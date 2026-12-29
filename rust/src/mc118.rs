// SPDX-License-Identifier: GPL-3.0-or-later
//! MC118AnvilChunk and BiomeUtils for the named block state platforms.
use crate::{
    anvil::{self, Result},
    chunk_factory::Chunk,
    export::Region,
    materials::NamedPalette,
};
use fastnbt::{nbt, ByteArray, IntArray, LongArray, Value};
use flate2::{write::ZlibEncoder, Compression};
use std::{collections::HashMap, io::Write, path::Path};

const DATA_VERSION: i32 = 2860;

// Minecraft1_21Biomes.MODERN_IDS, including legacy aliases.
pub(crate) fn modern_id(id: u8) -> Option<&'static str> {
    Some(match id {
        0 => "minecraft:ocean",
        1 => "minecraft:plains",
        2 | 17 | 130 => "minecraft:desert",
        3 | 20 => "minecraft:windswept_hills",
        4 | 18 => "minecraft:forest",
        5 | 19 | 133 => "minecraft:taiga",
        6 | 134 => "minecraft:swamp",
        7 => "minecraft:river",
        8 => "minecraft:nether_wastes",
        9 => "minecraft:the_end",
        10 => "minecraft:frozen_ocean",
        11 => "minecraft:frozen_river",
        12 | 13 => "minecraft:snowy_plains",
        14 | 15 => "minecraft:mushroom_fields",
        16 => "minecraft:beach",
        21 | 22 | 149 => "minecraft:jungle",
        23 | 151 => "minecraft:sparse_jungle",
        24 => "minecraft:deep_ocean",
        25 => "minecraft:stony_shore",
        26 => "minecraft:snowy_beach",
        27 | 28 => "minecraft:birch_forest",
        29 | 157 => "minecraft:dark_forest",
        30 | 31 | 158 => "minecraft:snowy_taiga",
        32 | 33 => "minecraft:old_growth_pine_taiga",
        34 => "minecraft:windswept_forest",
        35 => "minecraft:savanna",
        36 => "minecraft:savanna_plateau",
        37 | 39 | 167 => "minecraft:badlands",
        38 | 166 => "minecraft:wooded_badlands",
        40 => "minecraft:small_end_islands",
        41 => "minecraft:end_midlands",
        42 => "minecraft:end_highlands",
        43 => "minecraft:end_barrens",
        44 | 47 => "minecraft:warm_ocean",
        45 => "minecraft:lukewarm_ocean",
        46 => "minecraft:cold_ocean",
        48 => "minecraft:deep_lukewarm_ocean",
        49 => "minecraft:deep_cold_ocean",
        50 => "minecraft:deep_frozen_ocean",
        127 => "minecraft:the_void",
        129 => "minecraft:sunflower_plains",
        131 | 162 => "minecraft:windswept_gravelly_hills",
        132 => "minecraft:flower_forest",
        140 => "minecraft:ice_spikes",
        155 | 156 => "minecraft:old_growth_birch_forest",
        160 | 161 => "minecraft:old_growth_spruce_taiga",
        163 | 164 => "minecraft:windswept_savanna",
        165 => "minecraft:eroded_badlands",
        168 | 169 => "minecraft:bamboo_jungle",
        170 => "minecraft:soul_sand_valley",
        171 => "minecraft:crimson_forest",
        172 => "minecraft:warped_forest",
        173 => "minecraft:basalt_deltas",
        174 => "minecraft:dripstone_caves",
        175 => "minecraft:lush_caves",
        245 => "minecraft:pale_garden",
        246 => "minecraft:cherry_grove",
        247 => "minecraft:mangrove_swamp",
        248 => "minecraft:deep_dark",
        249 => "minecraft:frozen_peaks",
        250 => "minecraft:grove",
        251 => "minecraft:jagged_peaks",
        252 => "minecraft:meadow",
        253 => "minecraft:snowy_slopes",
        254 => "minecraft:stony_peaks",
        _ => return None,
    })
}

pub fn packed(
    ids: impl IntoIterator<Item = u16>,
    min: u32,
    lookup: impl Fn(u16) -> Result<Value>,
) -> Result<Value> {
    let mut palette = vec![];
    let mut indices = Vec::new();
    for id in ids {
        let idx = palette.iter().position(|&v| v == id).unwrap_or_else(|| {
            palette.push(id);
            palette.len() - 1
        });
        indices.push(idx)
    }
    if palette.is_empty() {
        return Err("empty palette".into());
    }
    let bits = min.max(usize::BITS - (palette.len() - 1).leading_zeros()) as usize;
    let values = palette
        .into_iter()
        .map(lookup)
        .collect::<Result<Vec<_>>>()?;
    let uniform = values.len() == 1;
    let mut tag = nbt!({"palette":values});
    if !uniform {
        let data = Value::LongArray(LongArray::new(
            indices
                .chunks(64 / bits)
                .map(|part| {
                    part.iter()
                        .enumerate()
                        .fold(0i64, |word, (i, &v)| word | ((v as i64) << (i * bits)))
                })
                .collect(),
        ));
        if let Value::Compound(fields) = &mut tag {
            fields.insert("data".into(), data);
        }
    }
    Ok(tag)
}

#[derive(Default)]
pub struct ChunkData {
    // Ordinary chunks have full biome coverage. Ceiling-only chunks start
    // without a biome array and allocate it on the first feature write.
    pub(crate) biome_sections: Option<Vec<bool>>,
    pub(crate) named_biomes: bool,
    // MC118AnvilChunk never collapses a PackedArrayCube to singleBiome.
    pub(crate) expanded_biomes: Vec<usize>,
    pub(crate) surface_names: HashMap<u8, String>,
    // Source dimensions may assign different names to the same custom ID.
    // Keys are cell offsets from the chunk bottom, in Y/Z/X order.
    pub(crate) biome_names: HashMap<i32, String>,
    // Transient view used by InvertedChunk during ceiling feature passes.
    pub(crate) ceiling: Option<Box<crate::ceiling::View>>,
    pub(crate) column_ids: Option<Box<[u8; 256]>>,
    pub entities: Vec<crate::jnbt::TypedTag>,
    pub block_entities: Vec<crate::jnbt::TypedTag>,
    pub fluid_ticks: Vec<Value>,
    pub height_maps: HashMap<String, LongArray>,
    pub sky_light: HashMap<i32, ByteArray>,
    pub block_light: HashMap<i32, ByteArray>,
    pub light_on: bool,
    pub last_update: i64,
    pub inhabited_time: i64,
}

impl ChunkData {
    pub(crate) fn biome_name(&self, cell: i32, id: u8) -> Option<&str> {
        modern_id(id)
            .or_else(|| self.biome_names.get(&cell).map(String::as_str))
            .or_else(|| self.surface_names.get(&id).map(String::as_str))
    }

    pub(crate) fn write_legacy_biomes(&self, tag: &mut Value, biomes: Value) -> Result<()> {
        if self
            .biome_sections
            .as_ref()
            .is_some_and(|mask| !mask.iter().any(|&v| v))
        {
            return Ok(());
        }
        let Value::Compound(root) = tag else {
            return Err("invalid Anvil chunk".into());
        };
        let Some(Value::Compound(level)) = root.get_mut("Level") else {
            return Err("missing Anvil Level".into());
        };
        level.insert("Biomes".into(), biomes);
        Ok(())
    }
}

pub(crate) fn block_state(state: &str) -> Result<Value> {
    let (name, attrs) = state.split_once('[').unwrap_or((state, ""));
    let name = if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    };
    let mut fields = HashMap::from([("Name".into(), Value::String(name))]);
    if !attrs.is_empty() {
        let mut props = HashMap::new();
        for attr in attrs
            .strip_suffix(']')
            .ok_or("unterminated properties")?
            .split(',')
        {
            let (k, v) = attr.split_once('=').ok_or("invalid property")?;
            props.insert(k.into(), Value::String(v.into()));
        }
        fields.insert("Properties".into(), Value::Compound(props));
    }
    Ok(Value::Compound(fields))
}

pub(crate) fn compressed_legacy(tag: Value, data: &ChunkData) -> Result<Vec<u8>> {
    compressed(
        tag,
        &[
            ("Entities", &data.entities),
            ("TileEntities", &data.block_entities),
        ],
    )
}

fn compressed(tag: Value, entities: &[(&str, &[crate::jnbt::TypedTag])]) -> Result<Vec<u8>> {
    use fastnbt::{SerOpts, Tag};
    let Value::Compound(mut root) = tag else {
        return Err("expected chunk compound".into());
    };
    // Older chunks keep their payload inside Level. Write that compound
    // last so we can append the typed lists before its closing TAG_End.
    let mut bytes = Vec::new();
    let legacy = root.contains_key("Level");
    let mut fields = if legacy {
        let Some(Value::Compound(level)) = root.remove("Level") else {
            return Err("invalid chunk Level".into());
        };
        fastnbt::to_writer(&mut bytes, &root)?;
        bytes.pop();
        level
    } else {
        root
    };
    // JNBT retains CompoundTag.class even for empty lists.
    let mut lists = entities.to_vec();
    for name in ["sections", "fluid_ticks", "Sections", "LiquidTicks"] {
        if matches!(fields.get(name), Some(Value::List(v)) if v.is_empty()) {
            fields.remove(name);
            lists.push((name, &[]));
        }
    }
    let opts = SerOpts::new().root_name(if legacy { "Level" } else { "" });
    fastnbt::to_writer_with_opts(&mut bytes, &fields, opts)?;
    bytes.pop();
    for (name, records) in lists {
        bytes.push(Tag::List as u8);
        bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(Tag::Compound as u8);
        bytes.extend_from_slice(&i32::try_from(records.len())?.to_be_bytes());
        for tag in records {
            tag.write_payload(&mut bytes)?;
        }
    }
    bytes.push(Tag::End as u8);
    if legacy {
        bytes.push(Tag::End as u8);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&bytes)?;
    Ok(encoder.finish()?)
}

#[derive(Default)]
pub struct AnvilWriter {
    pub custom_biomes: HashMap<u8, String>,
}

impl AnvilWriter {
    pub fn chunk_tag(&self, c: &Chunk, palette: &NamedPalette) -> Result<Value> {
        let mut tag = self.chunk_fields(c, palette)?;
        if let Value::Compound(fields) = &mut tag {
            fields.insert(
                "block_entities".into(),
                Value::List(
                    c.nbt
                        .block_entities
                        .iter()
                        .map(|t| t.value.clone())
                        .collect(),
                ),
            );
        }
        Ok(tag)
    }

    fn chunk_fields(&self, c: &Chunk, palette: &NamedPalette) -> Result<Value> {
        if c.min % 16 != 0 || c.max % 16 != 0 {
            return Err("Anvil build limits must align to sections".into());
        }
        let mut sections = Vec::new();
        let extra = &c.nbt;
        for y in c.min / 16..c.max / 16 {
            let base = (16 * y - c.min) as usize;
            let mut fields = HashMap::from([("Y".into(), Value::Byte(y.try_into()?))]);
            let mut has_biomes = false;
            if extra
                .biome_sections
                .as_ref()
                .is_none_or(|sections| sections[base / 16])
            {
                let mut names = Vec::new();
                let mut ids = Vec::with_capacity(64);
                for (i, &id) in c.biomes[base / 4..base / 4 + 4]
                    .iter()
                    .flatten()
                    .enumerate()
                {
                    let cell = (base * 4 + i) as i32;
                    let name = extra
                        .biome_name(cell, id)
                        .or_else(|| self.custom_biomes.get(&id).map(String::as_str))
                        .ok_or_else(|| format!("unregistered biome {id}"))?;
                    let i = names.iter().position(|&n| n == name).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    ids.push(i as u16);
                }
                let expanded = extra.expanded_biomes.contains(&(base / 16));
                let mut biomes = packed(ids, 1, |i| Ok(Value::String(names[i as usize].into())))?;
                if expanded && names.len() == 1 {
                    // PackedArrayCube packs 64 zero indices at one bit each.
                    if let Value::Compound(tags) = &mut biomes {
                        tags.insert("data".into(), Value::LongArray(LongArray::new(vec![0])));
                    }
                }
                has_biomes = expanded || names.as_slice() != ["minecraft:plains"];
                fields.insert("biomes".into(), biomes);
            }
            let mut lit = false;
            for (key, light) in [
                ("SkyLight", &extra.sky_light),
                ("BlockLight", &extra.block_light),
            ] {
                if let Some(bytes) = light.get(&y) {
                    if bytes.len() != 2048 {
                        return Err("invalid light section size".into());
                    }
                    lit |= bytes.iter().any(|&b| b != 0);
                    fields.insert(key.into(), Value::ByteArray(bytes.clone()));
                }
            }
            // MC118AnvilChunk.toMultipleNBT drops empty sections whose
            // singleBiome is plains, but keeps all expanded biome cubes.
            if has_biomes
                || lit
                || c.columns
                    .iter()
                    .any(|col| col[base..base + 16].iter().any(|&id| id != 0))
            {
                let blocks = packed(
                    (base..base + 16).flat_map(|h| c.columns.iter().map(move |col| col[h])),
                    4,
                    |id| block_state(palette.state(id)),
                )?;
                fields.insert("block_states".into(), blocks);
                sections.push(Value::Compound(fields));
            }
        }
        let status = if c.terrain_populated {
            "full"
        } else {
            "liquid_carvers"
        };
        Ok(
            nbt!({"DataVersion":DATA_VERSION,"xPos":c.x,"zPos":c.z,"yPos":(c.min/16),
            "Status":status,"sections":sections,"Heightmaps":(&extra.height_maps),
            "isLightOn":(extra.light_on as i8),"LastUpdate":extra.last_update,"InhabitedTime":extra.inhabited_time,
            "fluid_ticks":(&extra.fluid_ticks)}),
        )
    }
    pub fn write_region(
        &self,
        dimension_dir: &Path,
        region: &Region,
        palette: &NamedPalette,
        seconds: u32,
    ) -> Result<()> {
        let terrain = dimension_dir.join("region");
        std::fs::create_dir_all(&terrain)?;
        region.write(&terrain, seconds, |chunk| {
            compressed(
                self.chunk_fields(chunk, palette)?,
                &[("block_entities", &chunk.nbt.block_entities)],
            )
        })?;
        let (rx, rz) = region.coords;
        if region
            .chunks
            .values()
            .any(|c| region.owns(c.x, c.z) && !c.nbt.entities.is_empty())
        {
            let entities = dimension_dir.join("entities");
            std::fs::create_dir_all(&entities)?;
            anvil::sparse_region(&entities, [rx, rz], seconds, |x, z| {
                let Some(c) = region
                    .chunks
                    .get(&(x, z))
                    .filter(|c| !c.nbt.entities.is_empty())
                else {
                    return Ok(None);
                };
                let position = IntArray::new(vec![x, z]);
                compressed(
                    nbt!({"DataVersion":DATA_VERSION,"Position":position}),
                    &[("Entities", &c.nbt.entities)],
                )
                .map(Some)
            })?;
        }
        Ok(())
    }
}
