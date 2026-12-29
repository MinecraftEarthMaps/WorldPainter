// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use flate2::read::GzDecoder;
use std::collections::HashMap;
use wp_slope::random::Random;

type Tag = HashMap<String, Value>;
struct Block {
    pos: [i32; 3],
    ids: [u16; 2],
    soft: bool,
}
type Tree = Vec<Block>;
fn number(v: &Value) -> Result<i32> {
    match v {
        Value::Short(n) => Ok(*n as i32),
        Value::Int(n) => Ok(*n),
        _ => Err("expected integer".into()),
    }
}
fn list(v: &Value) -> Result<&[Value]> {
    if let Value::List(v) = v {
        Ok(v)
    } else {
        Err("expected list".into())
    }
}
fn xyz(v: &Value) -> Result<[i32; 3]> {
    let [x, y, z] = list(v)? else {
        return Err("expected three coordinates".into());
    };
    Ok([number(x)?, number(y)?, number(z)?])
}
fn name(v: &Value) -> &str {
    if let Value::Compound(m) = v {
        if let Some(Value::String(n)) = m.get("Name") {
            return n;
        }
    }
    ""
}
fn soft(v: &Value) -> bool {
    let n = name(v);
    n.ends_with("_leaves") || n.ends_with(":vine") || n.ends_with(":air")
}
impl Map {
    fn register(&mut self, v: Value) -> Result<u16> {
        if let Some(i) = self.palette.iter().position(|s| s == &v) {
            return Ok(i.try_into()?);
        }
        let id = self.palette.len().try_into()?;
        self.palette.push(v);
        Ok(id)
    }
    fn model(&mut self, path: &Path, anchor: Option<[i32; 3]>) -> Result<Tree> {
        let tag: Tag = fastnbt::from_reader(GzDecoder::new(File::open(path)?))?;
        let mut blocks = vec![];
        let mut palette = HashMap::new();
        let size = if let Some(size) = tag.get("size") {
            for (i, v) in list(&tag["palette"])?.iter().enumerate() {
                palette.insert(i as i32, v.clone());
            }
            for b in list(&tag["blocks"])? {
                let Value::Compound(b) = b else {
                    return Err("bad structure".into());
                };
                blocks.push((xyz(&b["pos"])?, number(&b["state"])?))
            }
            xyz(size)?
        } else {
            let [w, h, d] = [
                number(&tag["Width"])?,
                number(&tag["Height"])?,
                number(&tag["Length"])?,
            ];
            if w <= 0 || h <= 0 || d <= 0 {
                return Err("bad schematic size".into());
            }
            let (Value::Compound(p), Value::ByteArray(data)) = (&tag["Palette"], &tag["BlockData"])
            else {
                return Err("expected Sponge v2".into());
            };
            for (s, v) in p {
                palette.insert(number(v)?, state(s));
            }
            let mut iter = data.iter();
            for y in 0..h {
                for z in 0..d {
                    for x in 0..w {
                        let mut n = 0;
                        let mut shift = 0;
                        loop {
                            let byte = *iter.next().ok_or("short schematic")? as u8;
                            n |= ((byte & 127) as i32) << shift;
                            if byte < 128 {
                                break;
                            }
                            shift += 7;
                            if shift > 28 {
                                return Err("bad varint".into());
                            }
                        }
                        blocks.push(([x, y, z], n));
                    }
                }
            }
            if iter.next().is_some() {
                return Err("excess schematic data".into());
            }
            [w, h, d]
        };
        let [ax, ay, az] = anchor.unwrap_or([size[0] / 2, -1, size[2] / 2]);
        let mut index = HashMap::new();
        for (n, mut v) in palette {
            let original = self.register(v.clone())?;
            if let Value::Compound(m) = &mut v {
                if let Some(Value::Compound(p)) = m.get_mut("Properties") {
                    if let Some(Value::String(axis)) = p.get_mut("axis") {
                        match axis.as_str() {
                            "x" => *axis = "z".into(),
                            "z" => *axis = "x".into(),
                            _ => {}
                        }
                    }
                }
            }
            index.insert(n, [original, self.register(v)?]);
        }
        let mut tree = vec![];
        for ([x, y, z], n) in blocks {
            let ids = *index.get(&n).ok_or("bad palette index")?;
            let v = &self.palette[ids[0] as usize];
            if name(v) != "minecraft:air" && name(v) != "minecraft:structure_void" {
                tree.push(Block {
                    pos: [x - ax, y - ay, z - az],
                    ids,
                    soft: soft(v),
                })
            }
        }
        Ok(tree)
    }
    fn scatter(
        &mut self,
        models: &[Tree],
        biome: u16,
        density: i32,
        jitter: bool,
        cover: &[u16],
        allowed: &[u16],
    ) -> Result<usize> {
        if models.is_empty() || !(1..=i32::MAX / 64).contains(&density) {
            return Err("bad object layer".into());
        }
        let mut count = 0;
        for cx in 0..32 {
            for cz in 0..32 {
                let seed = 326 + cx * 65537 + cz * 4099;
                let (mut rng, mut provider) = (Random::new(seed), Random::new(seed));
                for i in 0..256 {
                    let (mut x, mut z) = (cx as i32 * 16 + i / 16, cz as i32 * 16 + i % 16);
                    let origin = z as usize * N + x as usize;
                    let strength = i32::from(cover[origin]);
                    if self.habitat[origin] != biome
                        || allowed[origin] == 0
                        || strength == 0
                        || rng.bounded(density * 64) > strength * strength
                    {
                        continue;
                    }
                    if jitter {
                        let theta = rng.fraction() * std::f64::consts::TAU;
                        let distance = rng.fraction() * 2.;
                        x += (theta.sin() * distance).round() as i32;
                        z += (theta.cos() * distance).round() as i32;
                    }
                    let Some(idx) = location(x, z) else { continue };
                    let tree = &models
                        [(provider.bounded(models.len() as i32 * 100) - 1).max(0) as usize / 100];
                    let y = self.heights[idx];
                    if !matches!(self.columns[idx][y], GRASS | DIRT | STONE | GRAVEL | SAND)
                        || self.columns[idx][y + 1] == WATER
                    {
                        continue;
                    }
                    let mirror = rng.next(1) != 0;
                    let rotation = rng.bounded(4);
                    let transform = |b: &Block| {
                        let [mut dx, dy, mut dz] = b.pos;
                        if mirror {
                            dx = -dx
                        }
                        for _ in 0..rotation {
                            (dx, dz) = (-dz, dx)
                        }
                        let h = y as i32 + dy;
                        if !(1..H as i32).contains(&h) {
                            return None;
                        }
                        Some((location(x + dx, z + dz)?, h as usize))
                    };
                    if tree.iter().any(|b| {
                        !b.soft
                            && transform(b).is_none_or(|(p, h)| {
                                h > y && !soft(&self.palette[self.columns[p][h] as usize])
                            })
                    }) {
                        continue;
                    }
                    for b in tree {
                        if let Some((p, h)) = transform(b) {
                            let old = self.columns[p][h];
                            if old == AIR
                                || (!b.soft && (soft(&self.palette[old as usize]) || h <= y))
                            {
                                self.columns[p][h] = b.ids[rotation as usize % 2];
                                if self.columns[p][h - 1] == GRASS && !b.soft {
                                    self.columns[p][h - 1] = DIRT
                                }
                            }
                        }
                    }
                    count += 1;
                }
            }
        }
        Ok(count)
    }
    pub fn trees(&mut self, dir: &Path, root: &Path, specs: &str) -> Result<()> {
        let slope = dir.join("tree_slope_allowed.tif");
        let allowed = if slope.exists() {
            raster(&slope)?
        } else {
            vec![1; N * N]
        };
        let cover = vec![8; N * N];
        let mut total = 0;
        for spec in specs.split(';').filter(|s| !s.is_empty()) {
            let parts: Vec<_> = spec.split('|').collect();
            let [b, folder, density] = parts.as_slice() else {
                return Err("bad tree spec".into());
            };
            let mut models = vec![];
            for entry in fs::read_dir(root.join(folder))? {
                let path = entry?.path();
                if matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("nbt" | "schem")
                ) {
                    models.push(self.model(&path, None)?)
                }
            }
            total += self.scatter(
                &models,
                b.parse()?,
                density.parse()?,
                !slope.exists(),
                &cover,
                &allowed,
            )?;
        }
        let custom = dir.join("custom_trees.json");
        if custom.exists() {
            let specs: Vec<serde_json::Value> = serde_json::from_reader(File::open(custom)?)?;
            for spec in specs {
                let folder = Path::new(spec["directory"].as_str().ok_or("missing folder")?);
                let mut models = vec![];
                for obj in spec["objects"].as_array().ok_or("missing objects")? {
                    models.push(self.model(
                        &folder.join(obj["file"].as_str().ok_or("missing file")?),
                        Some(serde_json::from_value(obj["anchor"].clone())?),
                    )?);
                }
                let grid: i32 = serde_json::from_value(spec["grid"].clone())?;
                if !(1..=1024).contains(&grid) {
                    return Err("bad grid".into());
                }
                let coverage = raster(
                    &dir.join(
                        spec["cover_file"]
                            .as_str()
                            .unwrap_or("custom_tree_cover.tif"),
                    ),
                )?;
                total += self.scatter(
                    &models,
                    serde_json::from_value(spec["biome"].clone())?,
                    4 * grid * grid,
                    false,
                    &coverage,
                    &allowed,
                )?;
            }
        }
        eprintln!("Placed {total} objects");
        Ok(())
    }
}
fn location(x: i32, z: i32) -> Option<usize> {
    if (0..N as i32).contains(&x) && (0..N as i32).contains(&z) {
        Some(z as usize * N + x as usize)
    } else {
        None
    }
}
