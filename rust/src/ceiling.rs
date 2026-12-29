// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter.mergeCeilingChunk, InvertedChunk and InvertedWorld.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, MaterialId, TerrainPalette, WorldPainterChunkFactory},
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
};
use fastnbt::Value;

#[derive(Clone)]
pub struct Ceiling<'a> {
    pub factory: WorldPainterChunkFactory<'a>,
    pub palette: NamedPalette,
    pub layers: Vec<Box<dyn SecondPassLayerExporter>>,
    pub height: i32,
    pub to_floor: Vec<MaterialId>,
    pub to_ceiling: Vec<MaterialId>,
}

/// Material.determineVerticalOrientation selects the first matching scheme.
/// Material.invert only enables a legacy scheme when the opposite state
/// can be written by the target platform. Keep the original palette ID
/// for unchanged states, including distinct flowing and stationary fluids.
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
    (target != state && (!numbered || crate::numbered::numeric(&target).is_some()))
        .then_some(target)
}
fn translate(
    from: &NamedPalette,
    to: &mut NamedPalette,
    table: &mut Vec<MaterialId>,
) -> Result<()> {
    for i in table.len()..from.state_count() {
        let original = from.state(i as MaterialId);
        if let Some(target) = inversion(
            original,
            to.numbered(),
            from.properties(i as MaterialId).vertical,
        ) {
            table.push(to.intern(&target)?);
        } else if to.numbered() && from.numbered() && from.numbers()[i].is_some() {
            table.push(to.exact_number(from.numbers()[i].unwrap())?);
        } else {
            table.push(to.intern(original)?);
        }
    }
    Ok(())
}
pub(crate) fn flip_entities(chunk: &mut Chunk, axis: i32, counts: (usize, usize)) {
    for tag in &mut chunk.nbt.entities[counts.0..] {
        if let Value::Compound(fields) = tag {
            if let Some(Value::List(pos)) = fields.get("Pos") {
                if let [Value::Double(x), Value::Double(y), Value::Double(z)] = pos.as_slice() {
                    let flipped = [*x, axis as f64 - *y, *z];
                    crate::objects::transform::set_position(fields, flipped);
                }
            }
        }
    }
    for tag in &mut chunk.nbt.block_entities[counts.1..] {
        if let Value::Compound(fields) = tag {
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
                columns: vec![vec![p.materials().air; (source.max - min) as usize]; 256],
                biomes: vec![[0; 16]; source.biomes.len()],
                heights: [min; 256],
                // A ceiling merged into a hole starts with a fresh platform
                // chunk. Only the named-block constructors initialise it as full.
                terrain_populated: !p.numbered(),
                nbt: crate::mc118::ChunkData {
                    biome_sections: Some(vec![false; source.biomes.len().div_ceil(4)]),
                    named_biomes: self.factory.named_biomes,
                    ..self.factory.chunk_data()
                },
                land_area: 0,
                water_area: 0,
            });
        let track_entities =
            !source.nbt.block_entities.is_empty() || !dest.nbt.block_entities.is_empty();
        let mut moved = std::collections::BTreeSet::new();
        for (index, (column, ceiling)) in dest.columns.iter_mut().zip(&source.columns).enumerate() {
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
                    column[i] = id;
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
        flip_entities(&mut source, self.height + min - 1, (0, 0));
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
                .retain(|tag| !position(tag).is_some_and(|pos| moved.contains(&pos)));
            let mut incoming = std::collections::BTreeMap::new();
            for tag in source.nbt.block_entities {
                if let Some(pos) = position(&tag).filter(|pos| moved.contains(pos)) {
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
        let d = self.factory.dimension;
        let mut active = r.active_exporters(d, &mut self.layers);
        if active.is_empty() {
            return Ok(());
        }
        translate(p, &mut self.palette, &mut self.to_ceiling)?;
        let (min, max) = d.build_limits();
        let span = (self.height - min) as usize;
        let mut tail = Vec::new();
        let mut counts = Vec::new();
        for c in r.chunks.values_mut() {
            c.nbt.biome_axis = Some(self.height + min - 1);
            counts.push((c.nbt.entities.len(), c.nbt.block_entities.len()));
            for col in &mut c.columns {
                tail.extend_from_slice(&col[span..]);
                col[span..].fill(self.palette.materials().air);
                col[..span].reverse();
                for id in &mut col[..span] {
                    *id = self.to_ceiling[*id as usize];
                }
            }
        }
        for stage in [Stage::Carve, Stage::AddFeatures] {
            for layer in active.iter_mut().filter(|l| l.supports(stage)) {
                layer.render(stage, d, r, &mut self.palette)?;
            }
        }
        // AbstractWorldExporter ignores the fixups returned by the ceiling
        // second pass. Discard them before this exporter handles another region.
        for layer in active {
            layer.discard_fixups();
        }
        translate(&self.palette, p, &mut self.to_floor)?;
        let mut saved = tail.as_slice();
        for (c, initial) in r.chunks.values_mut().zip(counts) {
            for col in &mut c.columns {
                let (restore, rest) = saved.split_at((max - self.height) as usize);
                col[span..].copy_from_slice(restore);
                saved = rest;
                col[..span].reverse();
                for id in &mut col[..span] {
                    *id = self.to_floor[*id as usize];
                }
            }
            c.nbt.biome_axis = None;
            flip_entities(c, self.height + min - 1, initial);
        }
        Ok(())
    }
}
