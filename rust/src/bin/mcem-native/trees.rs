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
pub(super) fn name(v: &Value) -> &str {
    if let Value::Compound(m) = v {
        if let Some(Value::String(n)) = m.get("Name") {
            return n;
        }
    }
    ""
}
fn soft(v: &Value) -> bool {
    let n = name(v);
    n.ends_with("_leaves")
        || matches!(
            n,
            "minecraft:vine"
                | "minecraft:air"
                | "minecraft:grass"
                | "minecraft:fern"
                | "minecraft:tall_grass"
                | "minecraft:large_fern"
                | "minecraft:water"
        )
}
impl Map {
    pub(super) fn register(&mut self, v: Value) -> Result<u16> {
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
        // WPObject.guestimateOffset aligns the centre of the lowest occupied
        // slice to the placement point. Custom roots already supply an anchor.
        let [ax, ay, az] = if let Some(pos) = anchor {
            pos
        } else {
            let mut low = size[1];
            let (mut left, mut right, mut front, mut back) = (0, 0, 0, 0);
            for &([x, y, z], idx) in &blocks {
                let id = name(palette.get(&idx).ok_or("invalid palette")?);
                if matches!(id, "minecraft:air" | "minecraft:structure_void") {
                    continue;
                }
                if y < low {
                    low = y;
                    (left, right, front, back) = (x, x, z, z)
                } else if y == low {
                    left = left.min(x);
                    right = right.max(x);
                    front = front.min(z);
                    back = back.max(z)
                }
            }
            if low == size[1] {
                return Err("empty model".into());
            }
            [(left + right) / 2, low - 1, (front + back) / 2]
        };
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
        let grid = self.grid;
        for cx in 0..grid.w / 16 {
            for cz in 0..grid.d / 16 {
                let seed = noise::SEED
                    + (i64::from(grid.x / 16) + cx as i64) * 65537
                    + (i64::from(grid.z / 16) + cz as i64) * 4099;
                let (mut rng, mut provider) = (Random::new(seed), Random::new(seed));
                for i in 0..256 {
                    let (mut x, mut z) = (cx as i32 * 16 + i / 16, cz as i32 * 16 + i % 16);
                    let origin = z as usize * grid.w + x as usize;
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
                    let Some(idx) = grid.location(x, z) else {
                        continue;
                    };
                    if self.habitat[idx] != biome {
                        continue;
                    }
                    let tree = &models
                        [(provider.bounded(models.len() as i32 * 100) - 1).max(0) as usize / 100];
                    let y = self.heights[idx];
                    if matches!(self.columns[idx][y], AIR | WATER)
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
                        Some((grid.location(x + dx, z + dz)?, h as usize))
                    };
                    if tree.iter().any(|b| {
                        !b.soft
                            && transform(b).is_none_or(|(p, h)| {
                                h > self.heights[p]
                                    && !soft(&self.palette[self.columns[p][h] as usize])
                            })
                    }) {
                        continue;
                    }
                    for b in tree {
                        if let Some((p, h)) = transform(b) {
                            let old = self.columns[p][h];
                            if soft(&self.palette[old as usize])
                                || (h <= self.heights[p] && !b.soft)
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
            raster(self.grid, &slope)?
        } else {
            vec![1; self.grid.len()]
        };
        let cover = vec![8; self.grid.len()];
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
                    self.grid,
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
        self.leaf_distances()?;
        eprintln!("Placed {total} objects");
        Ok(())
    }
}
impl Map {
    // Propagate distance from the final trunks across model and chunk borders.
    fn leaf_distances(&mut self) -> Result<()> {
        let mut variants = HashMap::new();
        let mut trunks = vec![false; self.palette.len()];
        for (id, wood) in trunks.iter_mut().enumerate() {
            let source = &self.palette[id];
            let n = name(source);
            *wood = n.ends_with("_log") || n.ends_with("_wood");
            if !n.ends_with("_leaves") {
                continue;
            }
            let n = n.to_owned();
            let persistent = matches!(source,Value::Compound(m) if matches!(m.get("Properties"),Some(Value::Compound(p)) if p.get("persistent")==Some(&Value::String("true".into()))));
            let mut ids = [0; 7];
            for (i, v) in ids.iter_mut().enumerate() {
                *v = self.register(state(&format!(
                    "{n}[persistent={persistent},distance={},waterlogged=false]",
                    i + 1
                )))?;
            }
            variants.insert(id as u16, ids);
            variants.insert(ids[6], ids);
        }
        let mut front = vec![];
        for (i, col) in self.columns.iter_mut().enumerate() {
            for (h, id) in col
                .iter_mut()
                .enumerate()
                .skip(self.heights[i].saturating_sub(16))
            {
                if *id < 12 {
                    continue;
                }
                if trunks[*id as usize] {
                    front.push((i, h))
                } else if let Some(v) = variants.get(id) {
                    *id = v[6]
                }
            }
        }
        for distance in 0..6 {
            let mut next = vec![];
            for (i, h) in front {
                self.grid.neighbors(i, h, |p, y| {
                    let v = &mut self.columns[p][y];
                    if let Some(ids) = variants.get(v) {
                        if *v == ids[6] {
                            *v = ids[distance];
                            next.push((p, y))
                        }
                    }
                });
            }
            front = next;
        }
        Ok(())
    }
}
