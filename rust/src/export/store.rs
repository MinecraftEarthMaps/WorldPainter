// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk-backed intermediate chunks for WPObjectFixup. Only the owner writes
//! each chunk. Synthetic margin chunks never become part of the stored world.
use super::{Chunk, Coordinates, Region, Result};
use fastnbt::{ByteArray, IntArray, Value};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

// NBT compounds require string keys. Store signed section numbers explicitly.
#[derive(Serialize, Deserialize)]
struct LightSection {
    level: i32,
    values: ByteArray,
}

fn sections(map: std::collections::HashMap<i32, ByteArray>) -> Vec<LightSection> {
    map.into_iter()
        .map(|(level, values)| LightSection { level, values })
        .collect()
}

#[derive(Serialize, Deserialize)]
struct BiomeName {
    cell: i32,
    name: String,
}

// Palette indices are local to the active dimension.
#[derive(Serialize, Deserialize)]
struct Record {
    min: i32,
    max: i32,
    blocks: ByteArray,
    heights: IntArray,
    sky: Vec<LightSection>,
    light: Vec<LightSection>,
    light_on: i8,
    biomes: ByteArray,
    names: Vec<BiomeName>,
    coverage: ByteArray,
    named: i8,
    columns: ByteArray,
    populated: i8,
    land: i32,
    water: i32,
    entities: Vec<Value>,
    tiles: Vec<Value>,
    ticks: Vec<Value>,
    updated: i64,
    inhabited: i64,
}

impl Record {
    fn pack(c: Chunk) -> Self {
        let blocks = c
            .columns
            .into_iter()
            .flatten()
            .flat_map(u16::to_le_bytes)
            .map(|v| v as i8)
            .collect();
        let columns = c
            .nbt
            .column_ids
            .map(|v| v.into_iter().map(|b| b as i8).collect())
            .unwrap_or_default();
        Self {
            min: c.min,
            max: c.max,
            blocks: ByteArray::new(blocks),
            sky: sections(c.nbt.sky_light),
            light: sections(c.nbt.block_light),
            light_on: c.nbt.light_on as i8,
            coverage: ByteArray::new(
                c.nbt
                    .biome_sections
                    .unwrap_or_default()
                    .into_iter()
                    .map(i8::from)
                    .collect(),
            ),
            named: c.nbt.named_biomes as i8,
            heights: IntArray::new(c.heights.to_vec()),
            names: c
                .nbt
                .biome_names
                .into_iter()
                .map(|(cell, name)| BiomeName { cell, name })
                .collect(),
            biomes: ByteArray::new(c.biomes.into_iter().flatten().map(|b| b as i8).collect()),
            columns: ByteArray::new(columns),
            populated: c.terrain_populated as i8,
            land: c.land_area.into(),
            water: c.water_area.into(),
            entities: c.nbt.entities,
            tiles: c.nbt.block_entities,
            ticks: c.nbt.fluid_ticks,
            updated: c.nbt.last_update,
            inhabited: c.nbt.inhabited_time,
        }
    }
    fn unpack(self, (x, z): Coordinates) -> Result<Chunk> {
        let span = usize::try_from(self.max - self.min)?;
        if span == 0 || self.blocks.len() != span * 512 || self.biomes.len() % 16 != 0 {
            return Err("invalid staged chunk".into());
        }
        let columns = self
            .blocks
            .chunks_exact(span * 2)
            .map(|col| {
                col.chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0] as u8, b[1] as u8]))
                    .collect()
            })
            .collect();
        let biomes = self
            .biomes
            .chunks_exact(16)
            .map(|b| std::array::from_fn(|i| b[i] as u8))
            .collect();
        let column_ids = if self.columns.len() == 256 {
            Some(Box::new(std::array::from_fn(|i| self.columns[i] as u8)))
        } else {
            None
        };
        Ok(Chunk {
            x,
            z,
            min: self.min,
            max: self.max,
            columns,
            heights: self.heights[..].try_into()?,
            biomes,
            terrain_populated: self.populated != 0,
            land_area: self.land.try_into()?,
            water_area: self.water.try_into()?,
            nbt: crate::mc118::ChunkData {
                column_ids,
                biome_sections: (!self.coverage.is_empty())
                    .then(|| self.coverage.iter().map(|&v| v != 0).collect()),
                named_biomes: self.named != 0,
                biome_names: self.names.into_iter().map(|b| (b.cell, b.name)).collect(),
                sky_light: self.sky.into_iter().map(|s| (s.level, s.values)).collect(),
                block_light: self
                    .light
                    .into_iter()
                    .map(|s| (s.level, s.values))
                    .collect(),
                light_on: self.light_on != 0,
                entities: self.entities,
                block_entities: self.tiles,
                fluid_ticks: self.ticks,
                last_update: self.updated,
                inhabited_time: self.inhabited,
                ..Default::default()
            },
        })
    }
}
pub(super) struct Store {
    file: File,
    index: BTreeMap<Coordinates, (u64, u64)>,
}
impl Store {
    pub fn new() -> Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
            index: BTreeMap::new(),
        })
    }
    pub fn put(&mut self, c: Chunk) -> Result<()> {
        let key = (c.x, c.z);
        let mut out = DeflateEncoder::new(Vec::new(), Compression::fast());
        fastnbt::to_writer(&mut out, &Record::pack(c))?;
        let bytes = out.finish()?;
        let offset = self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&bytes)?;
        self.index.insert(key, (offset, bytes.len() as u64));
        Ok(())
    }
    pub fn load(&mut self, r: &mut Region, [x0, z0, x1, z1]: [i32; 4]) -> Result<()> {
        for (&key, &(offset, len)) in self.index.range((x0, i32::MIN)..=(x1, i32::MAX)) {
            if key.1 < z0 || key.1 > z1 || r.chunks.contains_key(&key) {
                continue;
            }
            self.file.seek(SeekFrom::Start(offset))?;
            let input = DeflateDecoder::new((&mut self.file).take(len));
            let record: Record = fastnbt::from_reader(input)?;
            r.chunks.insert(key, record.unpack(key)?);
        }
        Ok(())
    }
}
