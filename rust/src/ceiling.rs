// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter.mergeCeilingChunk, InvertedChunk and InvertedWorld.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, Columns, MaterialId, TerrainPalette, WorldPainterChunkFactory},
    export::{Region, SecondPassLayerExporter},
    materials::NamedPalette,
};
use fastnbt::Value;

/// WPCore keeps the original build limits when lowering a ceiling.
/// Reflect in block coordinates, including the bottom block of each biome cell.
#[derive(Clone, Copy)]
pub struct Reflection {
    pub axis: i32,
    min: i32,
    max: i32,
}

impl Reflection {
    pub fn new(min: i32, max: i32, delta: i32) -> Self {
        let axis = max.wrapping_add(min).wrapping_sub(delta).wrapping_sub(1);
        Self { axis, min, max }
    }

    pub fn reflect(self, height: i32) -> i32 {
        self.axis.wrapping_sub(height)
    }

    pub fn biome(self, cell: i32, named: bool, write: bool) -> Option<i32> {
        let height = self.reflect(cell << 2);
        if height < self.min {
            // InvertedChunk.getNamedBiome uses zero here even below sea level.
            (!write).then_some(if named { 0 } else { self.min >> 2 })
        } else if height >= self.max {
            (!write).then_some((self.max - 1) >> 2)
        } else {
            Some(height >> 2)
        }
    }

    /// The world overload first asks the underlying world for its highest
    /// block. The chunk overload scans its whole range, including negative Y.
    pub fn highest<E>(
        self,
        world_top: Option<i32>,
        mut occupied: impl FnMut(i32) -> std::result::Result<bool, E>,
    ) -> std::result::Result<i32, E> {
        if world_top.is_some_and(|h| h < 0) {
            return Ok(i32::MIN);
        }
        for height in self.min..world_top.unwrap_or(self.max) {
            if occupied(height)? {
                return Ok(self.reflect(height));
            }
        }
        Ok(world_top.map_or(i32::MIN, |h| self.reflect(h)))
    }
}

#[derive(Clone)]
pub struct Ceiling<'a> {
    pub factory: WorldPainterChunkFactory<'a>,
    pub palette: NamedPalette,
    pub layers: Vec<Box<dyn SecondPassLayerExporter>>,
    pub height: i32,
    pub to_floor: Vec<MaterialId>,
    pub to_ceiling: Vec<MaterialId>,
}

/// Transient state while the merged chunk is in ceiling coordinates.
#[derive(Clone)]
pub(crate) struct View {
    pub reflection: Reflection,
    tail: Vec<MaterialId>,
    upper_non_air: [bool; 256],
    entity_counts: (usize, usize),
}

impl Chunk {
    /// InvertedWorld keeps the original build limits but ignores writes
    /// whose reflected position falls below the world's minimum height.
    pub(crate) fn write_limit(&self) -> i32 {
        self.nbt
            .ceiling
            .as_ref()
            .map_or(self.max, |v| v.reflection.reflect(self.min) + 1)
    }

    /// InvertedWorld.getHighestNonAirBlock first checks the unflipped
    /// world's highest block against zero, even for negative build heights.
    /// Its search then starts at the bottom and compares with Material.AIR.
    pub(crate) fn feature_top(&self, index: usize, p: &NamedPalette) -> Option<usize> {
        let col = &self.columns[index];
        let Some(view) = &self.nbt.ceiling else {
            return p.highest_non_air(col);
        };
        let span = (self.write_limit() - self.min) as usize;
        let col = &col[..span];
        if (self.min < 0 || p.numbered()) && !view.upper_non_air[index] {
            let nonnegative = (view.reflection.axis + 1).clamp(0, span as i32) as usize;
            p.highest_non_air(&col[..nonnegative])?;
        }
        let air = p.materials().air;
        col.iter().rposition(|&id| id != air)
    }
}

/// Material.determineVerticalOrientation selects the first matching scheme.
/// Material.invert only enables a legacy scheme when the opposite state
/// can be written by the target platform. UP_DOWN resolves a new identity
/// even when both values agree. Unoriented materials retain their exact ID.
pub(crate) fn inversion(state: &str, numbered: bool, scheme: Option<&str>) -> Option<String> {
    let Some((name, fields)) = state.split_once('[') else {
        return None;
    };
    let mut fields: Vec<_> = fields.trim_end_matches(']').split(',').collect();
    let find = |key: &str, values: &[&str]| {
        if scheme.is_some_and(|s| s != key && !(s == "up_down" && matches!(key, "up" | "down"))) {
            return None;
        }
        fields.iter().position(|field| {
            field
                .split_once('=')
                .is_some_and(|(k, v)| k == key && values.contains(&v))
        })
    };
    if let Some(i) = find("half", &["top", "bottom"]) {
        fields[i] = if fields[i] == "half=top" {
            "half=bottom"
        } else {
            "half=top"
        };
    } else if let Some(i) = find("up", &["true", "false"]) {
        if let Some(j) = find("down", &["true", "false"]) {
            let up = fields[i] == "up=true";
            fields[i] = if fields[j] == "down=true" {
                "up=true"
            } else {
                "up=false"
            };
            fields[j] = if up { "down=true" } else { "down=false" };
        } else {
            fields[i] = if fields[i] == "up=true" {
                "up=false"
            } else {
                "up=true"
            };
        }
    } else if let Some(i) = find("type", &["top", "bottom"]) {
        fields[i] = if fields[i] == "type=top" {
            "type=bottom"
        } else {
            "type=top"
        };
    } else if let Some(i) = find("vertical_direction", &["up", "down"]) {
        fields[i] = if fields[i] == "vertical_direction=up" {
            "vertical_direction=down"
        } else {
            "vertical_direction=up"
        };
    } else {
        return None;
    }
    let target = format!("{name}[{}]", fields.join(","));
    (!numbered || crate::numbered::identity_number(&target).is_some()).then_some(target)
}
fn translate(
    from: &NamedPalette,
    to: &mut NamedPalette,
    table: &mut Vec<MaterialId>,
) -> Result<()> {
    for i in table.len()..from.state_count() {
        let original = from.state(i as MaterialId);
        let mapped = if let Some(target) = inversion(
            original,
            to.numbered(),
            from.properties(i as MaterialId).vertical,
        ) {
            to.by_identity(&target)?
        } else {
            to.translate_from(from, i as MaterialId)?
        };
        table.push(to.stored(mapped));
    }
    Ok(())
}
pub(crate) fn flip_entities(chunk: &mut Chunk, axis: i32, counts: (usize, usize)) {
    for tag in &mut chunk.nbt.entities[counts.0..] {
        if let Value::Compound(fields) = &mut tag.value {
            if let Some(Value::List(pos)) = fields.get("Pos") {
                if let [Value::Double(x), Value::Double(y), Value::Double(z)] = pos.as_slice() {
                    let flipped = [*x, axis as f64 - *y, *z];
                    crate::objects::transform::set_position(fields, flipped);
                }
            }
        }
    }
    for tag in &mut chunk.nbt.block_entities[counts.1..] {
        if let Value::Compound(fields) = &mut tag.value {
            if let Some(Value::Int(y)) = fields.get_mut("y") {
                *y = axis - *y;
            }
        }
    }
}
impl Ceiling<'_> {
    pub fn merge(
        &mut self,
        r: &mut Region,
        p: &mut NamedPalette,
        mut source: Chunk,
        bottomless: bool,
    ) -> Result<()> {
        translate(&self.palette, p, &mut self.to_floor)?;
        let min = source.min;
        let span = (self.height - min) as usize;
        let overwrite_top = !self.factory.dimension.bottomless;
        let dest = r
            .chunks
            .entry((source.x, source.z))
            .or_insert_with(|| Chunk {
                x: source.x,
                z: source.z,
                min,
                max: source.max,
                columns: Columns::filled((source.max - min) as usize, p.materials().air),
                biomes: vec![[0; 16]; source.biomes.len()],
                heights: [min; 256],
                // A ceiling merged into a hole starts with a fresh platform
                // chunk. Only the named-block constructors initialise it as full.
                terrain_populated: !p.numbered(),
                nbt: crate::mc118::ChunkData {
                    biome_sections: Some(vec![false; source.biomes.len().div_ceil(4)]),
                    ..self.factory.chunk_data()
                },
                land_area: 0,
                water_area: 0,
            });
        let track_entities =
            !source.nbt.block_entities.is_empty() || !dest.nbt.block_entities.is_empty();
        let mut moved = std::collections::BTreeSet::new();
        for (index, (column, ceiling)) in dest
            .columns
            .iter_mut()
            .zip(source.columns.iter())
            .enumerate()
        {
            for i in usize::from(!bottomless && !(span == 1 && overwrite_top))..span {
                let old = p.properties(column[i]);
                let top = overwrite_top && i == span - 1;
                if !top && !old.very_insubstantial {
                    continue;
                }
                let id = self.to_floor[ceiling[span - 1 - i] as usize];
                let new = p.properties(id);
                if top
                    || if old.air {
                        !new.air
                    } else {
                        !new.very_insubstantial
                    }
                {
                    dest.nbt
                        .replace_block(min, min + i as i32, &mut column[i], id);
                    if track_entities && new.tile_entity {
                        // mergeCeilingChunk visits Y, X, Z in that order.
                        moved.insert((
                            min + i as i32,
                            source.x * 16 + (index as i32 & 15),
                            source.z * 16 + (index as i32 >> 4),
                        ));
                    }
                }
            }
        }
        let reflection = Reflection::new(min, source.max, source.max - self.height);
        flip_entities(&mut source, reflection.axis, (0, 0));
        dest.nbt.entities.append(&mut source.nbt.entities);
        if !moved.is_empty() {
            // moveEntityTileData replaces the destination tag only where
            // the incoming block won the collision, even if its NBT is absent.
            let position = |tag: &Value| {
                let Value::Compound(fields) = tag else {
                    return None;
                };
                let [Some(Value::Int(y)), Some(Value::Int(x)), Some(Value::Int(z))] =
                    ["y", "x", "z"].map(|k| fields.get(k))
                else {
                    return None;
                };
                Some((*y, *x, *z))
            };
            dest.nbt
                .block_entities
                .retain(|tag| !position(&tag.value).is_some_and(|pos| moved.contains(&pos)));
            let mut incoming = std::collections::BTreeMap::new();
            for tag in source.nbt.block_entities {
                if let Some(pos) = position(&tag.value).filter(|pos| moved.contains(pos)) {
                    incoming.entry(pos).or_insert(tag);
                }
            }
            dest.nbt.block_entities.extend(incoming.into_values());
        }
        Ok(())
    }
    /// Flip the merged columns in place, preserving the space above a lowered
    /// ceiling. The floor and ceiling own separate seeded material palettes.
    pub fn features(&mut self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        self.features_with_stats(
            r,
            p,
            &mut crate::export::ExportStats::default(),
            Default::default(),
        )
    }
    pub(crate) fn features_with_stats(
        &mut self,
        r: &mut Region,
        p: &mut NamedPalette,
        stats: &mut crate::export::ExportStats,
        report: crate::export::progress::Reporter<'_>,
    ) -> Result<()> {
        let d = self.factory.dimension;
        let mut active = r.active_exporters(d, &self.factory, &mut self.layers);
        if active.is_empty() {
            return Ok(());
        }
        translate(p, &mut self.palette, &mut self.to_ceiling)?;
        let (min, max) = d.build_limits();
        let span = (self.height - min) as usize;
        let upper_start = (self.height.max(0).min(max) - min) as usize;
        for c in r.chunks.values_mut() {
            let mut view = Box::new(View {
                reflection: Reflection::new(min, max, max - self.height),
                tail: Vec::with_capacity(256 * (max - self.height) as usize),
                upper_non_air: [false; 256],
                entity_counts: (c.nbt.entities.len(), c.nbt.block_entities.len()),
            });
            for (index, col) in c.columns.iter_mut().enumerate() {
                if (min < 0 || p.numbered()) && upper_start < col.len() {
                    view.upper_non_air[index] = p.highest_non_air(&col[upper_start..]).is_some();
                }
                view.tail.extend_from_slice(&col[span..]);
                col[span..].fill(self.palette.materials().air);
                col[..span].reverse();
                for id in &mut col[..span] {
                    *id = self.to_ceiling[*id as usize];
                }
            }
            c.nbt.ceiling = Some(view);
        }
        report.layers(true, &mut active, |layer, stage| {
            stats.render_layer(layer, stage, d, r, &mut self.palette)
        })?;
        // AbstractWorldExporter ignores the fixups returned by the ceiling
        // second pass. Discard them before this exporter handles another region.
        for layer in active {
            layer.discard_fixups();
        }
        translate(&self.palette, p, &mut self.to_floor)?;
        for c in r.chunks.values_mut() {
            let view = c.nbt.ceiling.take().expect("ceiling pass chunk");
            let mut saved = view.tail.as_slice();
            for col in c.columns.iter_mut() {
                let (restore, rest) = saved.split_at((max - self.height) as usize);
                col[span..].copy_from_slice(restore);
                saved = rest;
                col[..span].reverse();
                for id in &mut col[..span] {
                    *id = self.to_floor[*id as usize];
                }
            }
            flip_entities(c, view.reflection.axis, view.entity_counts);
        }
        Ok(())
    }
}
