// SPDX-License-Identifier: GPL-3.0-or-later
//! Intermediate chunks for WPObjectFixup. Only the owner writes
//! each chunk. Synthetic margin chunks never become part of the stored world.
use super::{Chunk, Coordinates, MaterialId, Region, Result};
use fastnbt::{ByteArray, IntArray, Value};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use rayon::prelude::*;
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
    height_maps: std::collections::HashMap<String, fastnbt::LongArray>,
    sky: Vec<LightSection>,
    light: Vec<LightSection>,
    light_on: i8,
    biomes: ByteArray,
    names: Vec<BiomeName>,
    surface_names: Vec<BiomeName>,
    expanded: IntArray,
    block_cubes: ByteArray,
    coverage: ByteArray,
    named: i8,
    columns: ByteArray,
    populated: i8,
    land: i32,
    water: i32,
    entities: Vec<crate::jnbt::TypedTag>,
    tiles: Vec<crate::jnbt::TypedTag>,
    ticks: Vec<Value>,
    updated: i64,
    inhabited: i64,
}

impl Record {
    fn pack(c: Chunk) -> Self {
        let blocks = c
            .columns
            .into_blocks()
            .into_iter()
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
            block_cubes: ByteArray::new(c.nbt.expanded_blocks.into_iter().map(i8::from).collect()),
            expanded: IntArray::new(
                c.nbt
                    .expanded_biomes
                    .into_iter()
                    .map(|v| v as i32)
                    .collect(),
            ),
            surface_names: c
                .nbt
                .surface_names
                .into_iter()
                .map(|(id, name)| BiomeName {
                    cell: id.into(),
                    name,
                })
                .collect(),
            heights: IntArray::new(c.heights.to_vec()),
            height_maps: c.nbt.height_maps,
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
        let columns = crate::chunk_factory::Columns::from_blocks(
            self.blocks
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0] as u8, b[1] as u8]))
                .collect(),
        );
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
                expanded_blocks: self.block_cubes.iter().map(|&v| v != 0).collect(),
                expanded_biomes: self.expanded.iter().map(|&v| v as usize).collect(),
                surface_names: self
                    .surface_names
                    .into_iter()
                    .map(|b| (b.cell as u8, b.name))
                    .collect(),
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
                height_maps: self.height_maps,
                last_update: self.updated,
                inhabited_time: self.inhabited,
                ..Default::default()
            },
        })
    }
}

pub(super) enum StagedRegion {
    Ready(Region),
    Compressed(Coordinates, Vec<(Coordinates, Vec<u8>)>),
}

fn decode_chunk(key: Coordinates, bytes: &[u8]) -> Result<Chunk> {
    let mut decoded = Vec::new();
    DeflateDecoder::new(bytes).read_to_end(&mut decoded)?;
    let record: Record = fastnbt::from_bytes(&decoded)?;
    record.unpack(key)
}

impl StagedRegion {
    pub fn decode(self) -> Result<Region> {
        let (coords, chunks) = match self {
            Self::Ready(region) => return Ok(region),
            Self::Compressed(coords, chunks) => (coords, chunks),
        };
        let mut region = Region::new(coords);
        // Called inside the export pool. Spare threads help the last owner.
        region.chunks = chunks
            .into_par_iter()
            .with_min_len(8)
            .map(|(key, bytes)| {
                decode_chunk(key, &bytes)
                    .map(|c| (key, c))
                    .map_err(|e| e.to_string())
            })
            .collect::<std::result::Result<_, String>>()?;
        Ok(region)
    }
}

pub(super) enum Store {
    Resident(BTreeMap<Coordinates, Region>),
    Disk {
        file: File,
        index: BTreeMap<Coordinates, (u64, u64)>,
    },
}

fn translate(c: &mut Chunk, ids: &[MaterialId]) {
    for id in c.columns.iter_mut().flatten() {
        *id = ids[*id as usize];
    }
}

impl Store {
    pub fn new(resident: bool) -> Result<Self> {
        if resident {
            return Ok(Self::Resident(BTreeMap::new()));
        }
        Ok(Self::Disk {
            file: tempfile::tempfile()?,
            index: BTreeMap::new(),
        })
    }
    pub fn put_region(
        &mut self,
        region: Region,
        pool: &rayon::ThreadPool,
        ids: Option<&[MaterialId]>,
    ) -> Result<()> {
        let resident = matches!(self, Self::Resident(_));
        let staged = pool.install(|| Self::prepare(region, ids, resident))?;
        self.commit(staged)
    }

    // No shared file cursor or palette lock during owner translation and
    // compression. Nested parallel work uses the existing region pool.
    pub fn prepare(
        mut region: Region,
        ids: Option<&[MaterialId]>,
        resident: bool,
    ) -> std::result::Result<StagedRegion, String> {
        let coords = region.coords;
        region
            .chunks
            .retain(|&(x, z), _| (x >> 5, z >> 5) == coords);
        if resident {
            if let Some(ids) = ids {
                region
                    .chunks
                    .par_iter_mut()
                    .for_each(|(_, c)| translate(c, ids));
            }
            return Ok(StagedRegion::Ready(region));
        }
        let chunks = region.chunks.into_values().collect::<Vec<_>>();
        let encoded = chunks
            .into_par_iter()
            .map(|mut c| {
                if let Some(ids) = ids {
                    translate(&mut c, ids);
                }
                let key = (c.x, c.z);
                Self::encode(c)
                    .map(|bytes| (key, bytes))
                    .map_err(|e| format!("staging chunk {key:?}: {e}"))
            })
            .collect::<std::result::Result<Vec<_>, String>>()?;
        Ok(StagedRegion::Compressed(coords, encoded))
    }

    pub fn commit(&mut self, staged: StagedRegion) -> Result<()> {
        match staged {
            StagedRegion::Ready(region) => {
                let Self::Resident(owners) = self else {
                    unreachable!()
                };
                owners.insert(region.coords, region);
            }
            StagedRegion::Compressed(_, encoded) => self.append_many(encoded)?,
        }
        Ok(())
    }

    fn append_many(&mut self, encoded: Vec<(Coordinates, Vec<u8>)>) -> Result<()> {
        let Self::Disk { file, index } = self else {
            unreachable!()
        };
        let mut offset = file.seek(SeekFrom::End(0))?;
        let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);
        for (key, bytes) in encoded {
            writer.write_all(&bytes)?;
            index.insert(key, (offset, bytes.len() as u64));
            offset += bytes.len() as u64;
        }
        writer.flush()?;
        Ok(())
    }

    fn encode(c: Chunk) -> Result<Vec<u8>> {
        let mut out = DeflateEncoder::new(Vec::new(), Compression::fast());
        fastnbt::to_writer(&mut out, &Record::pack(c))?;
        Ok(out.finish()?)
    }
    pub fn put_dirty(
        &mut self,
        chunks: Vec<Chunk>,
        pool: Option<&rayon::ThreadPool>,
    ) -> Result<()> {
        if let Some(pool) = pool.filter(|_| chunks.len() > 1 && matches!(self, Self::Disk { .. })) {
            let encoded = pool.install(|| {
                chunks
                    .into_par_iter()
                    .map(|chunk| {
                        let key = (chunk.x, chunk.z);
                        Self::encode(chunk)
                            .map(|bytes| (key, bytes))
                            .map_err(|e| e.to_string())
                    })
                    .collect::<std::result::Result<Vec<_>, String>>()
            })?;
            self.append_many(encoded)?;
        } else {
            for chunk in chunks {
                self.put(chunk)?;
            }
        }
        Ok(())
    }

    pub fn put(&mut self, c: Chunk) -> Result<()> {
        if let Self::Resident(owners) = self {
            let region = owners
                .get_mut(&(c.x >> 5, c.z >> 5))
                .ok_or("missing staged region")?;
            region.chunks.insert((c.x, c.z), c);
            return Ok(());
        }
        self.append((c.x, c.z), &Self::encode(c)?)
    }
    fn append(&mut self, key: Coordinates, bytes: &[u8]) -> Result<()> {
        let Self::Disk { file, index } = self else {
            unreachable!()
        };
        let offset = file.seek(SeekFrom::End(0))?;
        file.write_all(bytes)?;
        index.insert(key, (offset, bytes.len() as u64));
        Ok(())
    }
    pub fn read_owner(&mut self, coords: Coordinates) -> Result<StagedRegion> {
        let (file, index) = match self {
            Self::Resident(owners) => {
                return Ok(StagedRegion::Ready(
                    owners.remove(&coords).ok_or("missing staged region")?,
                ))
            }
            Self::Disk { file, index } => (file, index),
        };
        let mut chunks = Vec::new();
        let x = coords.0 * 32;
        for (&key, &(offset, len)) in index.range((x, i32::MIN)..=(x + 31, i32::MAX)) {
            if key.1 >> 5 != coords.1 {
                continue;
            }
            let mut bytes = vec![0; len.try_into()?];
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut bytes)?;
            chunks.push((key, bytes));
        }
        Ok(StagedRegion::Compressed(coords, chunks))
    }
    pub fn contains(&self, key: Coordinates) -> bool {
        match self {
            Self::Resident(owners) => owners
                .get(&(key.0 >> 5, key.1 >> 5))
                .is_some_and(|r| r.chunks.contains_key(&key)),
            Self::Disk { index, .. } => index.contains_key(&key),
        }
    }

    pub fn load_many(
        &mut self,
        target: &mut Region,
        keys: Vec<Coordinates>,
        palette: &crate::materials::NamedPalette,
        pool: &rayon::ThreadPool,
    ) -> Result<()> {
        let prepare = |key, mut chunk: Chunk| {
            crate::block_entities::normalise(&mut chunk, palette);
            chunk.reload_sections();
            (key, chunk)
        };
        match self {
            Self::Resident(owners) => {
                let owners = &*owners;
                let decoded = pool.install(|| {
                    keys.into_par_iter()
                        .map(|key| {
                            let source = &owners[&(key.0 >> 5, key.1 >> 5)].chunks[&key];
                            prepare(key, source.clone())
                        })
                        .collect::<Vec<_>>()
                });
                target.chunks.extend(decoded);
            }
            Self::Disk { file, index } => {
                let mut records = Vec::with_capacity(keys.len());
                for key in keys {
                    let (offset, len) = index[&key];
                    let mut bytes = vec![0; len.try_into()?];
                    file.seek(SeekFrom::Start(offset))?;
                    file.read_exact(&mut bytes)?;
                    records.push((key, bytes));
                }
                let decoded = pool.install(|| {
                    records
                        .into_par_iter()
                        .map(|(key, bytes)| {
                            decode_chunk(key, &bytes)
                                .map(|chunk| prepare(key, chunk))
                                .map_err(|e| e.to_string())
                        })
                        .collect::<std::result::Result<Vec<_>, String>>()
                })?;
                target.chunks.extend(decoded);
            }
        }
        Ok(())
    }

    pub fn load(
        &mut self,
        r: &mut Region,
        [x0, z0, x1, z1]: [i32; 4],
        fixup_palette: Option<&crate::materials::NamedPalette>,
    ) -> Result<()> {
        let insert = |r: &mut Region, key, mut chunk: Chunk| {
            if let Some(p) = fixup_palette {
                crate::block_entities::normalise(&mut chunk, p);
                if !p.numbered() {
                    chunk.reload_sections();
                }
            }
            r.chunks.insert(key, chunk);
        };
        match self {
            Self::Resident(owners) => {
                // Keep the same copy-on-load behaviour as the file store.
                // A clean eviction must discard temporary normalisation and
                // changes to margin chunks. Only dirty chunks are put back.
                for (&(_, rz), region) in owners.range((x0 >> 5, i32::MIN)..=(x1 >> 5, i32::MAX)) {
                    if !((z0 >> 5)..=(z1 >> 5)).contains(&rz) {
                        continue;
                    }
                    for (&key, chunk) in region.chunks.range((x0, i32::MIN)..=(x1, i32::MAX)) {
                        if (z0..=z1).contains(&key.1) && !r.chunks.contains_key(&key) {
                            insert(r, key, chunk.clone());
                        }
                    }
                }
            }
            Self::Disk { file, index } => {
                for (&key, &(offset, len)) in index.range((x0, i32::MIN)..=(x1, i32::MAX)) {
                    if key.1 < z0 || key.1 > z1 || r.chunks.contains_key(&key) {
                        continue;
                    }
                    file.seek(SeekFrom::Start(offset))?;
                    let input = DeflateDecoder::new((&mut *file).take(len));
                    let record: Record = fastnbt::from_reader(input)?;
                    insert(r, key, record.unpack(key)?);
                }
            }
        }
        Ok(())
    }
}
