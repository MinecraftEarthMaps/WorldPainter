// SPDX-License-Identifier: GPL-3.0-or-later
//! MappingOp. The scripting host sends one mapping per go(), never a
//! cross-language call per block.
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use wp_slope::Heights;
use wp_slope::{
    anvil::Result, dimension::Dimension, script_filter::ScriptFilter, terrain::Terrain, tile::*,
    world_io::Anchor,
};

#[derive(Deserialize)]
pub struct Mapping {
    pub world: usize,
    pub image: Option<usize>,
    pub layer: Option<usize>,
    pub filters: Vec<super::filters::Spec>,
    pub dimension: i32,
    mode: String,
    value: Option<i32>,
    terrain: Option<i32>,
    ranges: Vec<[i32; 4]>,
    colours: Vec<(u32, i32)>,
    shift: [i32; 2],
    scale: i32,
}
pub fn builtin(name: &str) -> Option<Layer> {
    Some(match name {
        "Biomes" | "Biome" => BIOME,
        "Read Only" => READ_ONLY,
        "SelectionBlock" => SELECTION_BLOCK,
        "SelectionChunk" => SELECTION_CHUNK,
        "Not Present" => NOT_PRESENT,
        "NotPresentBlock" => NOT_PRESENT_BLOCK,
        "River" => RIVER,
        "Lava" => FLOOD_WITH_LAVA,
        "Category" => GARDEN_CATEGORY,
        "Annotations" => ANNOTATIONS,
        "Populate" => POPULATE,
        "Frost" => FROST,
        "Caves" => CAVES,
        "Caverns" => CAVERNS,
        "Chasms" => CHASMS,
        "Deciduous" => DECIDUOUS,
        "Pine" => PINE,
        "Swamp" => SWAMP,
        "Jungle" => JUNGLE,
        "Void" => VOID,
        "Resources" => RESOURCES,
        _ => return None,
    })
}
pub fn size(l: Layer) -> &'static str {
    match l.size {
        DataSize::Bit => "BIT",
        DataSize::BitPerChunk => "BIT_PER_CHUNK",
        DataSize::Nibble => "NIBBLE",
        DataSize::Byte => "BYTE",
    }
}
pub fn anchor(id: i32) -> Result<Anchor> {
    if !(-3..=2).contains(&id) {
        return Err("invalid dimension".into());
    }
    Ok(Anchor {
        dim: if id < 0 { !id } else { id },
        role: "DETAIL".into(),
        invert: id < 0,
        id: 0,
    })
}
impl Mapping {
    pub fn apply(
        &self,
        d: &mut Dimension,
        image: Option<Arc<Heights>>,
        filter: &super::filters::Chain,
        layer: Option<Layer>,
    ) -> Result<()> {
        let terrain = self.mode == "terrain";
        if !terrain && layer.is_none() {
            return Err("layer not specified".into());
        }
        let mut table = vec![-1; 65536];
        for &[lo, hi, start, end] in &self.ranges {
            if !(0..=65535).contains(&lo) || !(0..=65535).contains(&hi) {
                return Err("invalid input range".into());
            }
            if lo == hi && start != end {
                return Err("Cannot map a single value to a range".into());
            }
            let factor = end.wrapping_sub(start) as f32 / (hi - lo) as f32;
            for n in lo..=hi {
                table[n as usize] =
                    start.wrapping_add((f64::from((n - lo) as f32 * factor) + 0.5).floor() as i32);
            }
        }
        let colours: HashMap<_, _> = self.colours.iter().copied().collect();
        let grey = table.iter().any(|&v| v != -1);
        let limit = match layer.map(|l| l.size) {
            Some(DataSize::Nibble) => 15,
            Some(DataSize::Bit | DataSize::BitPerChunk) => 1,
            _ => 255,
        };
        let valid = |n| {
            if terrain {
                Terrain::from_script_index(n).is_some()
            } else {
                (0..=limit).contains(&n)
            }
        };
        let constant = if terrain { self.terrain } else { self.value }.unwrap_or(0);
        if image.is_some() {
            if grey && !colours.is_empty() {
                return Err("Cannot mix grey scale and colour mapping".into());
            }
            if !grey && colours.is_empty() {
                return Err("mapping not specified".into());
            }
            for &v in table.iter().filter(|&&v| v != -1).chain(colours.values()) {
                if !valid(v) {
                    return Err(format!("invalid destination value {v}").into());
                }
            }
        } else if terrain && (grey || !colours.is_empty()) {
            return Err("Mapping specified but no height map or layer specified".into());
        } else if terrain && !valid(constant) {
            return Err("invalid constant value".into());
        }
        if self.scale <= 0 {
            return Err("invalid scale".into());
        }
        let image = image.map(|base| {
            if self.scale == 100 && self.shift == [0; 2] {
                base
            } else {
                Arc::new(Heights::transformed(
                    base,
                    [self.scale as f32 / 100.; 2],
                    self.shift,
                    0.,
                ))
            }
        });
        let bounds = image.as_ref().and_then(|m| m.extent()).map(|r| {
            let [x, y, w, h] = r.map(i64::from);
            [x, y, x.wrapping_add(w), y.wrapping_add(h)]
        });
        // Math.round(double) rounds ties towards positive infinity. Adding
        // 0.5 first can round the double immediately below 0.5 up to 1.
        let sample = |x, y| {
            let Some(image) = &image else {
                return Some(constant);
            };
            let h = image.sample(x, y);
            let floor = h.floor();
            let n = floor as i64 + i64::from(h - floor >= 0.5);
            table.get(n as usize).copied().filter(|&v| v != -1)
        };
        let write = |tile: &mut Tile, u, v, out| {
            if let Some(l) = layer {
                // Constants become booleans after feathering. Only image
                // values are limited to 0/1 before applying the filter.
                let out = if limit == 1 { i32::from(out != 0) } else { out };
                if (self.mode == "higher" && i32::from(tile.value(l, u, v)) >= out)
                    || (self.mode == "lower" && i32::from(tile.value(l, u, v)) <= out)
                {
                    return true;
                }
                if !(0..=limit).contains(&out) {
                    return false;
                }
                tile.set_value(l, u, v, out as u8);
            } else {
                let Some(t) = Terrain::from_script_index(out) else {
                    return false;
                };
                tile.set_terrain(u, v, t.0);
            }
            true
        };
        // Keep fallible colour reads and invalid constants on the ordered
        // path so a failure leaves the same partial edits as MappingOp.go().
        if !filter.reads_target()
            && (image.is_none() || grey)
            && (image.is_some() || valid(constant) || limit == 1)
        {
            d.edit_tiles_in_parallel(bounds, |tile| {
                let left = i64::from(tile.x) * 128;
                let top = i64::from(tile.y) * 128;
                let [x1, y1, x2, y2] = bounds.unwrap_or([left, top, left + 128, top + 128]);
                // Preserve x-major order for BIT_PER_CHUNK, whose cells alias.
                for x in left.max(x1)..(left + 128).min(x2) {
                    for y in top.max(y1)..(top + 128).min(y2) {
                        let (x, y) = (x as i32, y as i32);
                        let Some(value) = sample(x, y) else {
                            continue;
                        };
                        let Some(out) = ScriptFilter::scale_value(
                            filter.strength(None, x, y, 1.0),
                            value,
                            grey,
                            layer,
                        ) else {
                            continue;
                        };
                        if !write(tile, (x & 127) as usize, (y & 127) as usize, out) {
                            return Err(format!("invalid destination value {out}"));
                        }
                    }
                }
                Ok(())
            })?;
            return Ok(());
        }
        // Dimension setters ignore absent tiles. Iterate existing tiles in
        // vertical strips to preserve the original x-major scan even across seams.
        let mut tiles = d.tiles().map(|t| (t.x, t.y)).collect::<Vec<_>>();
        tiles.sort_unstable();
        for strip in tiles.chunk_by(|a, b| a.0 == b.0) {
            for u in 0..128 {
                let x = strip[0].0 * 128 + u;
                if bounds.is_some_and(|b| i64::from(x) < b[0] || i64::from(x) >= b[2]) {
                    continue;
                }
                for &(_, ty) in strip {
                    let start = i64::from(ty) * 128;
                    let (lo, hi) = bounds.map_or((start, start + 128), |b| {
                        (start.max(b[1]), (start + 128).min(b[3]))
                    });
                    for y in lo..hi {
                        let y = y as i32;
                        let v = if let Some(image) = image.as_ref().filter(|_| !grey) {
                            let Some(&value) = colours.get(&image.colour(x, y)?) else {
                                continue;
                            };
                            value
                        } else {
                            let Some(value) = sample(x, y) else {
                                continue;
                            };
                            value
                        };
                        let Some(out) = ScriptFilter::scale_value(
                            filter.strength(Some(d), x, y, 1.0),
                            v,
                            grey,
                            layer,
                        ) else {
                            continue;
                        };
                        let (tile, u, v) = d.at_mut(x, y).unwrap();
                        if !write(tile, u, v, out) {
                            return Err(format!("invalid destination value {out}").into());
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
