// SPDX-License-Identifier: GPL-3.0-or-later
//! MappingOp. The scripting host sends one mapping per go(), never a
//! cross-language call per block.
use super::bitmap::Bitmap;
use serde::Deserialize;
use std::collections::HashMap;
use wp_slope::{
    anvil::Result,
    script_filter::ScriptFilter,
    terrain::Terrain,
    tile::*,
    world_io::{Anchor, World2},
};

#[derive(Deserialize)]
pub struct Mapping {
    pub world: usize,
    pub mask: Option<(usize, i32, i32)>,
    pub image: Option<usize>,
    pub layer: Option<usize>,
    pub filter: Vec<(String, Option<i32>, Option<usize>)>,
    dimension: i32,
    mode: String,
    value: Option<i32>,
    ranges: Vec<[i32; 4]>,
    colours: Vec<(u32, i32)>,
    shift: [i32; 2],
    scale: i32,
}
pub fn builtin(name: &str) -> Option<Layer> {
    Some(match name {
        "Biomes" => BIOME,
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
        w: &mut World2,
        image: Option<&Bitmap>,
        mask: Option<&Bitmap>,
        layers: &HashMap<usize, Layer>,
    ) -> Result<()> {
        let terrain = self.mode == "terrain";
        let layer = if terrain {
            None
        } else {
            Some(layers[&self.layer.ok_or("layer not specified")?])
        };
        let mut filter = ScriptFilter::default();
        for (key, n, l) in &self.filter {
            filter.push(key, *n, l.map(|i| layers[&i]))?;
        }
        filter.bind_world(w);
        let d = &mut w
            .dimensions
            .get_mut(&anchor(self.dimension)?)
            .ok_or("Non existent dimension specified")?
            .dimension;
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
        let (default, limit) = match layer.map(|l| l.size) {
            Some(DataSize::Nibble) => (8, 15),
            Some(DataSize::Byte) => (128, 255),
            Some(_) => (1, 1),
            None => (0, 255),
        };
        let valid = |n| {
            if terrain {
                Terrain::from_script_index(n).is_some()
            } else {
                (0..=limit).contains(&n)
            }
        };
        let constant = self.value.unwrap_or(default);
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
        } else if terrain && grey {
            return Err("Mapping specified but no height map or layer specified".into());
        } else if !valid(constant) {
            return Err("invalid constant value".into());
        }
        if self.scale <= 0 {
            return Err("invalid scale".into());
        }
        let inverse = f64::from(1f32 / (self.scale as f32 / 100.));
        let [ox, oy] = self.shift;
        let bounds = image.map(|b| {
            [
                ox as i64,
                oy as i64,
                ox as i64 + (b.width as f64 / inverse).ceil() as i64,
                oy as i64 + (b.height as f64 / inverse).ceil() as i64,
            ]
        });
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
                        if let (Some(mask), Some((_, sx, sy))) = (mask, self.mask) {
                            let (mx, my) = (x.wrapping_sub(sx), y.wrapping_sub(sy));
                            if mx as usize >= mask.width
                                || my as usize >= mask.height
                                || mask.sample(mx, my) as i32 == 0
                            {
                                continue;
                            }
                        }
                        let v = if let Some(image) = image {
                            let pos = |n: i32, o: i32| {
                                if self.scale == 100 {
                                    (n - o) as f64
                                } else {
                                    (n as f32 as f64 * inverse - o as f64 * inverse) as f32 as f64
                                }
                            };
                            let (a, b) = (pos(x, ox), pos(y, oy));
                            if grey {
                                let n = (image.sample(a as i32, b as i32) + 0.5).floor() as i64;
                                if !(0..=65535).contains(&n) || table[n as usize] == -1 {
                                    continue;
                                }
                                table[n as usize]
                            } else {
                                let rgb = image
                                    .colour((a + 0.5).floor() as i32, (b + 0.5).floor() as i32)?;
                                let Some(&value) = colours.get(&rgb) else {
                                    continue;
                                };
                                value
                            }
                        } else {
                            constant
                        };
                        let Some(out) = filter.mapped_value(d, x, y, v, grey, layer) else {
                            continue;
                        };
                        if let Some(l) = layer {
                            let old = i32::from(d.value(l, x, y));
                            if (self.mode == "higher" && old >= out)
                                || (self.mode == "lower" && old <= out)
                            {
                                continue;
                            }
                            d.set_value(l, x, y, out as u8);
                        } else {
                            let (tile, u, v) = d.at_mut(x, y).unwrap();
                            tile.set_terrain(
                                u,
                                v,
                                Terrain::from_script_index(out).ok_or("invalid terrain")?.0,
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
