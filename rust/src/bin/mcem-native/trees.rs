// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use flate2::read::GzDecoder;
use std::collections::HashMap;
use wp_slope::random::Random;

type Tag = HashMap<String, Value>;
struct Block {
    pos: [i32; 3],
    ids: [u16; 8],
}
struct Tree {
    vertical: [i32; 2],
    blocks: Vec<Block>,
    bounds: [[i32; 2]; 2],
    bundled: bool,
}
pub(super) struct Stamp {
    bounds: [[i32; 3]; 2],
    cells: Vec<(usize, usize, u16)>,
    bundled: bool,
}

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
pub(super) fn soft(v: &Value) -> bool {
    let n = name(v);
    plants::flower(n)
        || n == "minecraft:sugar_cane"
        || n.ends_with("_leaves")
        || matches!(
            n,
            "minecraft:vine"
                | "minecraft:brown_mushroom"
                | "minecraft:air"
                | "minecraft:grass"
                | "minecraft:short_grass"
                | "minecraft:dead_bush"
                | "minecraft:kelp"
                | "minecraft:kelp_plant"
                | "minecraft:seagrass"
                | "minecraft:tall_seagrass"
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
        for (n, v) in palette {
            let mut ids = [0; 8];
            for (orientation, id) in ids.iter_mut().enumerate() {
                *id = self.register(oriented(v.clone(), orientation))?;
            }
            index.insert(n, ids);
        }

        let mut tree = vec![];
        for ([x, y, z], n) in blocks {
            let ids = *index.get(&n).ok_or("bad palette index")?;
            let v = &self.palette[ids[0] as usize];
            if name(v) != "minecraft:air" && name(v) != "minecraft:structure_void" {
                tree.push(Block {
                    pos: [x - ax, y - ay, z - az],
                    ids,
                })
            }
        }
        Ok(Tree {
            vertical: [-ay, size[1] - ay],
            blocks: tree,
            bounds: [[-ax, -az], [size[0] - 1 - ax, size[2] - 1 - az]],
            bundled: anchor.is_none(),
        })
    }
    // WP post-processes before the region fixups, then again inside each changed box.
    fn clean_ground(&mut self, [[x0, y0, z0], [x1, y1, z1]]: [[i32; 3]; 2]) {
        let props = self.properties();
        let covers_soil: Vec<_> = self
            .palette
            .iter()
            .zip(&props)
            .map(|(v, p)| p.contains_water || p.opacity == 15 || name(v) == "minecraft:ice")
            .collect();
        let mushroom = self
            .palette
            .iter()
            .position(|v| name(v) == "minecraft:brown_mushroom")
            .map(|i| i as u16);
        // Compute support and paired-half requirements once per palette entry.
        let rules: Vec<_> = self
            .palette
            .iter()
            .map(|v| {
                let n = name(v);
                let plant = matches!(
                    n,
                    "minecraft:grass"
                        | "minecraft:short_grass"
                        | "minecraft:fern"
                        | "minecraft:tall_grass"
                        | "minecraft:large_fern"
                ) || plants::flower(n);
                let half = if let Value::Compound(m) = v {
                    if let Some(Value::Compound(props)) = m.get("Properties") {
                        match props.get("half") {
                            Some(Value::String(s)) if s == "lower" => 1,
                            Some(Value::String(s)) if s == "upper" => -1,
                            _ => 0,
                        }
                    } else {
                        0
                    }
                } else {
                    0
                };
                (plant, half, n)
            })
            .collect();
        for z in z0.max(0)..z1.min(self.grid.d as i32) {
            for x in x0.max(0)..x1.min(self.grid.w as i32) {
                let col = &mut self.columns[z as usize * self.grid.w + x as usize];
                for h in (y0 - 1).max(1) as usize..(y1 + 1).clamp(0, H as i32) as usize {
                    if matches!(col[h - 1], GRASS | DIRT_PATH) && covers_soil[col[h] as usize] {
                        col[h - 1] = DIRT
                    }
                    if Some(col[h]) == mushroom && !matches!(col[h - 1], GRASS | DIRT | STONE | 13)
                    {
                        col[h] = AIR;
                    }
                    let (plant, half, n) = rules[col[h] as usize];
                    if plant {
                        let has_soil = matches!(col[h - 1], GRASS | DIRT | 13);
                        if (half >= 0 && !has_soil)
                            || (half == 1
                                && (h + 1 == H || rules[col[h + 1] as usize] != (true, -1, n)))
                            || (half == -1 && rules[col[h - 1] as usize] != (true, 1, n))
                        {
                            col[h] = AIR;
                        }
                    }
                }
            }
        }
    }
    fn fixup(&mut self, sky: &mut [[u8; H]], stamp: &Stamp) -> Result<()> {
        self.place(stamp)?;
        // Unsupported plants can obscure water until the object is postprocessed.
        self.clean_ground(stamp.bounds);
        self.relight(sky, stamp.bounds);
        Ok(())
    }
    fn fits(&self, stamp: &Stamp) -> bool {
        stamp.cells.iter().all(|&(p, h, id)| {
            h <= self.heights[p]
                || soft(&self.palette[id as usize])
                || soft(&self.palette[self.columns[p][h] as usize])
        })
    }
    fn place(&mut self, stamp: &Stamp) -> Result<()> {
        for &(p, h, id) in &stamp.cells {
            let old = self.columns[p][h];
            let buried = h <= self.heights[p];
            let overwrite = if buried {
                stamp.bundled || !soft(&self.palette[id as usize])
            } else {
                soft(&self.palette[old as usize])
            };
            if overwrite {
                let src = &self.palette[id as usize];
                self.columns[p][h] = if buried
                    && soft(&self.palette[old as usize])
                    && name(src).ends_with("_leaves")
                {
                    let mut leaf = src.clone();
                    if let Value::Compound(ref mut m) = leaf {
                        if let Some(Value::Compound(props)) = m.get_mut("Properties") {
                            props.insert("waterlogged".into(), Value::String("false".into()));
                        }
                    }
                    self.register(leaf)?
                } else {
                    id
                };
            }
        }
        Ok(())
    }
    fn scatter(
        &mut self,
        models: &[Tree],
        biomes: &[u16],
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
        // Each region runs the object pass on one extra chunk per side.
        // In the halo it sees the terrain before the adjoining region's trees.
        let (x0, z0) = (grid.x / 16, grid.z / 16);
        let (x1, z1) = (x0 + (grid.w / 16) as i32, z0 + (grid.d / 16) as i32);
        for rx in x0.div_euclid(32)..=(x1 - 1).div_euclid(32) {
            for rz in z0.div_euclid(32)..=(z1 - 1).div_euclid(32) {
                let owns = |x: i32, z: i32| {
                    (grid.x + x).div_euclid(512) == rx && (grid.z + z).div_euclid(512) == rz
                };
                for cx in (rx * 32 - 1).max(x0)..(rx * 32 + 33).min(x1) {
                    for cz in (rz * 32 - 1).max(z0)..(rz * 32 + 33).min(z1) {
                        let seed = noise::SEED + i64::from(cx) * 65537 + i64::from(cz) * 4099;
                        let (mut rng, mut provider) = (Random::new(seed), Random::new(seed));
                        for i in 0..256 {
                            let (mut x, mut z) = ((cx - x0) * 16 + i / 16, (cz - z0) * 16 + i % 16);
                            let origin = z as usize * grid.w + x as usize;
                            let strength = i32::from(cover[origin]);
                            if !biomes.contains(&self.habitat[origin])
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
                            if !biomes.contains(&self.habitat[idx]) {
                                continue;
                            }
                            let pick = (provider.bounded(models.len() as i32 * 100) - 1).max(0)
                                as usize
                                / 100;
                            let tree = &models[pick];

                            let y = self.heights[idx];
                            // Displacement beyond the one-chunk halo finds no foundation.
                            if !(-16..528).contains(&(grid.x + x - 512 * rx))
                                || !(-16..528).contains(&(grid.z + z - 512 * rz))
                            {
                                continue;
                            }
                            if y + 1 >= H
                                || (owns(x, z)
                                    && soft(&self.palette[self.columns[idx][y] as usize]))
                                || self.columns[idx][y] == WATER
                                || self.columns[idx][y + 1] == WATER
                            {
                                continue;
                            }
                            let mirror = rng.next(1) != 0;
                            let rotation = rng.bounded(4);
                            let rotate = |[mut dx, mut dz]: [i32; 2]| {
                                if mirror {
                                    dx = -dx
                                }
                                for _ in 0..rotation {
                                    (dx, dz) = (-dz, dx)
                                }
                                (x + dx, z + dz)
                            };
                            let transform = |b: &Block| {
                                let [dx, dy, dz] = b.pos;
                                let (px, pz) = rotate([dx, dz]);
                                let h = y as i32 + dy;
                                if !(1..H as i32).contains(&h) {
                                    return None;
                                }
                                Some((grid.location(px, pz)?, h as usize))
                            };
                            let [(x1, z1), (x2, z2)] = tree.bounds.map(rotate);
                            // The upper bound is exclusive. Only occupied,
                            // substantial blocks participate in the floor check.
                            let top = y as i64 + i64::from(tree.vertical[1]);
                            if !(1..=H as i64).contains(&top)
                                || (y as i64 + i64::from(tree.vertical[0]) < 1
                                    && tree.blocks.iter().any(|b| {
                                        y as i64 + i64::from(b.pos[1]) < 1
                                            && !soft(&self.palette[b.ids[0] as usize])
                                    }))
                            {
                                continue;
                            }
                            let stamp = Stamp {
                                bounds: [
                                    [x1.min(x2), y as i32 + tree.vertical[0], z1.min(z2)],
                                    [x1.max(x2) + 1, y as i32 + tree.vertical[1], z1.max(z2) + 1],
                                ],
                                bundled: tree.bundled,
                                cells: tree
                                    .blocks
                                    .iter()
                                    .filter_map(|b| {
                                        let (p, h) = transform(b)?;
                                        Some((
                                            p,
                                            h,
                                            b.ids[rotation as usize + 4 * usize::from(mirror)],
                                        ))
                                    })
                                    .collect(),
                            };
                            if !self.fits(&stamp) {
                                continue;
                            }
                            let crosses = tree.bounds.iter().any(|&corner| {
                                let (a, b) = rotate(corner);
                                !owns(a, b)
                            });
                            if crosses {
                                self.deferred.entry((rx, rz)).or_default().push(stamp)
                            } else {
                                self.place(&stamp)?
                            }
                            count += 1;
                        }
                    }
                }
            }
        }
        Ok(count)
    }
    pub fn trees(&mut self, dir: &Path, root: &Path, specs: &str) -> Result<Vec<[u8; H]>> {
        let slope = dir.join("tree_slope_allowed.tif");
        let allowed = if slope.exists() {
            raster(self.grid, &slope)?
        } else {
            vec![1; self.grid.len()]
        };
        let cover = vec![8; self.grid.len()];
        let mut total = 0;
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
                    &[serde_json::from_value(spec["biome"].clone())?],
                    4 * grid * grid,
                    false,
                    &coverage,
                    &allowed,
                )?;
            }
        }
        let mut groups = std::collections::BTreeMap::new();
        for spec in specs.split(';').filter(|s| !s.is_empty()) {
            let parts: Vec<_> = spec.split('|').collect();
            let [b, folder, density] = parts.as_slice() else {
                return Err("bad tree spec".into());
            };
            groups
                .entry((*folder, density.parse::<i32>()?))
                .or_insert_with(Vec::new)
                .push(b.parse::<u16>()?);
        }
        for ((folder, density), biomes) in groups {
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
            total += self.scatter(&models, &biomes, density, !slope.exists(), &cover, &allowed)?;
        }
        self.clean_ground([[0; 3], [self.grid.w as i32, H as i32, self.grid.d as i32]]);
        let mut sky = self.skylight();
        for stamp in std::mem::take(&mut self.deferred).into_values().flatten() {
            if self.fits(&stamp) {
                self.fixup(&mut sky, &stamp)?;
            }
        }
        self.leaf_distances()?;
        eprintln!("Placed {total} objects");
        Ok(sky)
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
            let mut buried = ids;
            for (i, v) in buried.iter_mut().enumerate() {
                *v = self.register(state(&format!(
                    "{n}[persistent={persistent},distance={}]",
                    i + 1
                )))?;
            }
            variants.insert(id as u16, (ids, buried));
            variants.insert(ids[6], (ids, buried));
            variants.insert(buried[6], (ids, buried));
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
                    let tagged = matches!(&self.palette[*id as usize],Value::Compound(m) if matches!(m.get("Properties"),Some(Value::Compound(p)) if p.contains_key("waterlogged")));
                    *id = if h <= self.heights[i] && !tagged {
                        v.1[6]
                    } else {
                        v.0[6]
                    }
                }
            }
        }
        for distance in 0..6 {
            let mut next = vec![];
            for (i, h) in front {
                self.grid.neighbors(i, h, |p, y| {
                    let v = &mut self.columns[p][y];
                    if let Some((normal, buried)) = variants.get(v) {
                        let ids = if *v == buried[6] { buried } else { normal };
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

fn oriented(mut v: Value, orientation: usize) -> Value {
    if let Value::Compound(ref mut m) = v {
        if let Some(Value::Compound(p)) = m.get_mut("Properties") {
            if orientation % 2 == 1 {
                if let Some(Value::String(axis)) = p.get_mut("axis") {
                    match axis.as_str() {
                        "x" => *axis = "z".into(),
                        "z" => *axis = "x".into(),
                        _ => {}
                    }
                }
            }
            let sides = ["north", "east", "south", "west"];
            if sides.iter().any(|s| p.contains_key(*s)) {
                let values = sides.map(|s| p.remove(s));
                for (i, val) in values.into_iter().enumerate() {
                    let j = if orientation >= 4 { 4 - i } else { i };
                    if let Some(val) = val {
                        p.insert(sides[(j + orientation) % 4].into(), val);
                    }
                }
            }
        }
    }
    v
}

#[test]
fn directional_states_follow_mirror_then_rotation() {
    let vine = state("vine[east=true,north=false,south=false,west=false,up=false]");
    let north = state("vine[east=false,north=true,south=false,west=false,up=false]");
    assert_eq!(oriented(vine, 5), north);
    assert_eq!(
        oriented(state("oak_log[axis=x]"), 3),
        state("oak_log[axis=z]")
    );
}

#[test]
fn canopy_crosses_signed_region_boundary() {
    let grid = Grid::new((32, 16), -16, 0).unwrap();
    let center = grid.location(15, 8).unwrap();
    let mut col = [AIR; H];
    col[100] = GRASS;
    let mut map = Map {
        grid,
        columns: vec![col; grid.len()],
        layered: vec![],
        habitat: vec![5; grid.len()],
        heights: vec![100; grid.len()],
        biomes: vec![30; grid.len()],
        palette: [
            "air",
            "bedrock",
            "dirt",
            "grass_block",
            "water",
            "oak_leaves",
            "oak_log",
            "grass",
        ]
        .map(state)
        .to_vec(),
        deferred: Default::default(),
    };
    let mut blocks = vec![Block {
        pos: [0, 1, 0],
        ids: [6; 8],
    }];
    for i in -1..=1 {
        blocks.push(Block {
            pos: [i, 2, 0],
            ids: [5; 8],
        });
        blocks.push(Block {
            pos: [0, 2, i],
            ids: [5; 8],
        });
    }
    let tree = Tree {
        vertical: [0, 3],
        blocks,
        bounds: [[-1, -1], [1, 1]],
        bundled: true,
    };
    let mut cover = vec![0; grid.len()];
    cover[center] = 15;
    map.scatter(&[tree], &[5], 1, false, &cover, &vec![1; grid.len()])
        .unwrap();
    assert_eq!(map.deferred.len(), 2);
    let mut sky = map.skylight();
    let mut placed = 0;
    for stamp in std::mem::take(&mut map.deferred).into_values().flatten() {
        if map.fits(&stamp) {
            map.fixup(&mut sky, &stamp).unwrap();
            placed += 1;
        }
    }
    assert_eq!(placed, 1);
    assert_eq!(map.columns[center][101], 6);
    assert_eq!(map.columns[center + 1][102], 5);
    assert_eq!(sky[center + 1][102], 14);
    let shore = center + 4;
    map.columns[shore][101] = WATER;
    let plant = Stamp {
        cells: vec![(shore, 102, 7)],
        bundled: true,
        bounds: [[19, 102, 8], [20, 103, 9]],
    };
    map.fixup(&mut sky, &plant).unwrap();
    assert_eq!(map.columns[shore][102], AIR);
    assert_eq!(sky[shore][101], 15);
}
