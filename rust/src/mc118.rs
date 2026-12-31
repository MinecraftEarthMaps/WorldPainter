// SPDX-License-Identifier: GPL-3.0-or-later
//! MC118AnvilChunk and BiomeUtils for the named block state platforms.
mod compat;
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
pub fn modern_id(id: u8) -> Option<&'static str> {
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
    pack_cube(ids, min, false, lookup)
}

// MC118AnvilChunk preserves the data array once a section has expanded
// into a PackedArrayCube, even when every index is zero.
fn pack_cube(
    ids: impl IntoIterator<Item = u16>,
    min: u32,
    expanded: bool,
    lookup: impl Fn(u16) -> Result<Value>,
) -> Result<Value> {
    let mut palette = vec![];
    let ids = ids.into_iter();
    let mut indices = Vec::with_capacity(ids.size_hint().0);
    // Direct-mapped hints accelerate repeated runs without changing first-use
    // palette order or allocating a 65,536-entry lookup per section.
    let mut hints = [0u16; 128];
    for id in ids {
        let hint = &mut hints[id as usize & 127];
        if palette.get(*hint as usize) == Some(&id) {
            indices.push(*hint);
            continue;
        }
        let idx = palette.iter().position(|&v| v == id).unwrap_or_else(|| {
            palette.push(id);
            palette.len() - 1
        });
        // A u16 material ID allows at most 65,536 distinct entries.
        *hint = idx as u16;
        indices.push(*hint);
    }
    if palette.is_empty() {
        return Err("empty palette".into());
    }
    let values = palette.into_iter().map(lookup).collect::<Result<_>>()?;
    Ok(packed_indices(values, &indices, min, expanded))
}

// Both palettes are built in first-use order. Biome names have already
// been resolved and deduplicated, including aliases for the same biome.
fn packed_indices(values: Vec<Value>, indices: &[u16], min: u32, expanded: bool) -> Value {
    let bits = min.max(usize::BITS - (values.len() - 1).leading_zeros()) as usize;
    let mut fields = HashMap::with_capacity(2);
    if expanded || values.len() > 1 {
        let words = if values.len() == 1 {
            vec![0; indices.len().div_ceil(64 / bits)]
        } else {
            indices
                .chunks(64 / bits)
                .map(|part| {
                    part.iter()
                        .enumerate()
                        .fold(0i64, |word, (i, &v)| word | ((v as i64) << (i * bits)))
                })
                .collect()
        };
        fields.insert("data".into(), Value::LongArray(LongArray::new(words)));
    }
    fields.insert("palette".into(), Value::List(values));
    Value::Compound(fields)
}

#[derive(Clone, Default)]
pub struct ChunkData {
    // Ordinary chunks have full biome coverage. Ceiling-only chunks start
    // without a biome array and allocate it on the first feature write.
    pub(crate) biome_sections: Option<Vec<bool>>,
    pub(crate) named_biomes: bool,
    // MC118AnvilChunk never collapses a PackedArrayCube to singleBiome.
    pub(crate) expanded_biomes: Vec<usize>,
    pub(crate) expanded_blocks: Vec<bool>,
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

impl Chunk {
    fn occupied_section(&self, section: usize) -> bool {
        let base = section * 16;
        self.columns
            .iter()
            .any(|col| col[base..base + 16].iter().any(|&id| id != 0))
    }

    // Java saves the region before WPObjectFixup opens it. An omitted
    // section has neither explicit light nor a default plains biome when
    // an overhanging object subsequently creates blocks at this height.
    pub(crate) fn reload_sections(&mut self) {
        let named = self.nbt.named_biomes;
        let count = ((self.max - self.min) / 16) as usize;
        for section in 0..count {
            let y = (self.min >> 4) + section as i32;
            let lit = [&self.nbt.sky_light, &self.nbt.block_light]
                .into_iter()
                .any(|m| m.get(&y).is_some_and(|a| a.iter().any(|&v| v != 0)));
            if lit || self.occupied_section(section) {
                continue;
            }
            if named {
                let has_cells = self.nbt.biome_sections.as_ref().is_none_or(|v| v[section]);
                if has_cells {
                    let start = section * 4;
                    if self.nbt.expanded_biomes.contains(&section)
                        || self.biomes[start..start + 4]
                            .iter()
                            .flatten()
                            .enumerate()
                            .any(|(i, &id)| {
                                self.nbt.biome_name((section * 64 + i) as i32, id)
                                    != Some("minecraft:plains")
                            })
                    {
                        continue;
                    }
                    self.nbt
                        .biome_sections
                        .get_or_insert_with(|| vec![true; count])[section] = false;
                }
                if let Some(v) = self.nbt.expanded_blocks.get_mut(section) {
                    *v = false;
                }
            }
            self.nbt.sky_light.remove(&y);
            self.nbt.block_light.remove(&y);
        }
    }
}

impl ChunkData {
    // Every generated section starts as singleMaterial=AIR. Non-air
    // sections are visibly expanded at write time. Only a transition back
    // to AIR needs to remember that the section once held other blocks.
    #[inline]
    pub(crate) fn replace_block(&mut self, min: i32, height: i32, old: &mut u16, new: u16) {
        if new == 0 && *old != 0 {
            self.mark_removed_block(min, height);
        }
        *old = new;
    }

    pub(crate) fn mark_removed_block(&mut self, min: i32, height: i32) {
        if self.named_biomes {
            let physical = self
                .ceiling
                .as_ref()
                .map_or(height, |view| view.reflection.reflect(height));
            let section = ((physical - min) / 16) as usize;
            if section >= self.expanded_blocks.len() {
                self.expanded_blocks.resize(section + 1, false);
            }
            self.expanded_blocks[section] = true;
        }
    }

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
    // MC Earth Maps shares a platform ID across game versions. Resolve the
    // plant name only at serialization, after placement and lighting.
    static SHORT_GRASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let name = if matches!(name, "grass" | "minecraft:grass")
        && *SHORT_GRASS.get_or_init(|| {
            crate::world_io::platform::mcem()
                && std::env::var("MCEM_SHORT_GRASS").as_deref() == Ok("1")
        }) {
        "minecraft:short_grass"
    } else {
        name
    };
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
    thread_local! {
        static SCRATCH: std::cell::RefCell<(Vec<u8>, ZlibEncoder<Vec<u8>>)> =
            std::cell::RefCell::new((Vec::new(), ZlibEncoder::new(Vec::new(), Compression::default())));
    }
    SCRATCH.with(|storage| {
        let mut storage = storage.borrow_mut();
        let (bytes, encoder) = &mut *storage;
        bytes.clear();
        let legacy = root.contains_key("Level");
        let mut fields = if legacy {
            let Some(Value::Compound(level)) = root.remove("Level") else {
                return Err("invalid chunk Level".into());
            };
            fastnbt::to_writer(&mut *bytes, &root)?;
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
        fastnbt::to_writer_with_opts(&mut *bytes, &fields, opts)?;
        bytes.pop();
        for (name, records) in lists {
            bytes.push(Tag::List as u8);
            bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
            bytes.extend_from_slice(name.as_bytes());
            bytes.push(Tag::Compound as u8);
            bytes.extend_from_slice(&i32::try_from(records.len())?.to_be_bytes());
            for tag in records {
                tag.write_payload(bytes)?;
            }
        }
        bytes.push(Tag::End as u8);
        if legacy {
            bytes.push(Tag::End as u8);
        }
        encoder.write_all(bytes)?;
        let payload = encoder.reset(Vec::new())?;
        if bytes.capacity() > 1024 * 1024 {
            *bytes = Vec::new();
        }
        Ok(payload)
    })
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
                let mut ids = [0u16; 64];
                let cells = &c.biomes[base / 4..base / 4 + 4];
                // Surface biome columns repeat vertically. Underground edits
                // and per-cell overrides still use the full ordered scan.
                let repeated =
                    extra.biome_names.is_empty() && cells[1..].iter().all(|row| row == &cells[0]);
                let rows = if repeated { &cells[..1] } else { cells };
                for (i, &id) in rows.iter().flatten().enumerate() {
                    let cell = (base * 4 + i) as i32;
                    let name = extra
                        .biome_name(cell, id)
                        .or_else(|| self.custom_biomes.get(&id).map(String::as_str))
                        .ok_or_else(|| format!("unregistered biome {id}"))?;
                    let index = names.iter().position(|&n| n == name).unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    ids[i] = index as u16;
                }
                if repeated {
                    ids.copy_within(0..16, 16);
                    ids.copy_within(0..32, 32);
                }
                let expanded = extra.expanded_biomes.contains(&(base / 16));
                has_biomes = expanded || names.as_slice() != ["minecraft:plains"];
                let values = names.into_iter().map(|s| Value::String(s.into())).collect();
                let biomes = packed_indices(values, &ids, 1, expanded);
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
            // Check whole vertical runs in storage order before traversing
            // a mixed section in the required Y/Z/X palette order.
            let first = c.columns[0][base];
            let uniform = c
                .columns
                .iter()
                .all(|col| col[base..base + 16] == [first; 16]);
            let occupied = !uniform || first != 0;
            if has_biomes || lit || occupied {
                let expanded = occupied
                    || extra
                        .expanded_blocks
                        .get(base / 16)
                        .copied()
                        .unwrap_or(false);
                let blocks = if uniform {
                    // Even a uniform section keeps its data array after
                    // expansion. A pristine all-air section omits it.
                    packed_indices(
                        vec![block_state(palette.state(first))?],
                        &[0; 4096],
                        4,
                        expanded,
                    )
                } else {
                    pack_cube(
                        (base..base + 16).flat_map(|h| c.columns.iter().map(move |col| col[h])),
                        4,
                        expanded,
                        |id| block_state(palette.state(id)),
                    )?
                };
                fields.insert("block_states".into(), blocks);
                sections.push(Value::Compound(fields));
            }
        }
        let status = if c.terrain_populated {
            "full"
        } else {
            "liquid_carvers"
        };
        // Move the completed sections into the root. Passing Value trees
        // through nbt! would serialize and allocate every nested tag again.
        Ok(Value::Compound(HashMap::from([
            ("DataVersion".into(), Value::Int(DATA_VERSION)),
            ("xPos".into(), Value::Int(c.x)),
            ("zPos".into(), Value::Int(c.z)),
            ("yPos".into(), Value::Int(c.min / 16)),
            ("Status".into(), Value::String(status.into())),
            ("sections".into(), Value::List(sections)),
            ("Heightmaps".into(), fastnbt::to_value(&extra.height_maps)?),
            ("isLightOn".into(), Value::Byte(extra.light_on as i8)),
            ("LastUpdate".into(), Value::Long(extra.last_update)),
            ("InhabitedTime".into(), Value::Long(extra.inhabited_time)),
            ("fluid_ticks".into(), Value::List(extra.fluid_ticks.clone())),
        ])))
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
        let receipt = compat::Receipt::new(region.coords);
        region.write_parallel(&terrain, seconds, |chunk| {
            let fields = self.chunk_fields(chunk, palette)?;
            let valid = receipt.as_ref().is_some_and(|r| r.accepts(&fields, chunk));
            let bytes = compressed(fields, &[("block_entities", &chunk.nbt.block_entities)])?;
            if let Some(r) = &receipt {
                r.record(chunk, &bytes, valid);
            }
            Ok(bytes)
        })?;
        if let Some(r) = receipt {
            r.finish();
        }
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
