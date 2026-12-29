// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use fastnbt::ByteArray;

type Sky = [u8; H];
pub(super) type LightColumn = Option<Box<Sky>>;

fn attenuation(name: &str) -> u8 {
    if plants::flower(name) {
        return 0;
    }
    match name {
        "minecraft:air"
        | "minecraft:grass"
        | "minecraft:fern"
        | "minecraft:tall_grass"
        | "minecraft:large_fern"
        | "minecraft:sugar_cane"
        | "minecraft:brown_mushroom"
        | "minecraft:vine" => 0,
        "minecraft:water" => 1,
        n if n.ends_with("_leaves") => 1,
        _ => 15,
    }
}

impl Map {
    pub fn block_light(&self) -> Vec<LightColumn> {
        let materials: Vec<_> = self
            .palette
            .iter()
            .map(|v| {
                let name = trees::name(v);
                let emission = match name {
                    "minecraft:lava" => 15,
                    "minecraft:brown_mushroom" => 1,
                    _ => 0,
                };
                (emission, attenuation(name).max(1))
            })
            .collect();
        let mut light: Vec<LightColumn> = vec![None; self.columns.len()];
        let mut queue = std::collections::VecDeque::new();
        for (i, col) in self.columns.iter().enumerate() {
            for (h, &id) in col.iter().enumerate() {
                let value = materials[id as usize].0;
                if value > 0 {
                    light[i].get_or_insert_with(|| Box::new([0; H]))[h] = value;
                    if value > 1 {
                        queue.push_back((i, h));
                    }
                }
            }
        }
        while let Some((i, h)) = queue.pop_front() {
            let value = light[i].as_ref().unwrap()[h];
            self.grid.neighbors(i, h, |p, y| {
                let new = value.saturating_sub(materials[self.columns[p][y] as usize].1);
                if new > 0 && light[p].as_ref().is_none_or(|col| col[y] < new) {
                    light[p].get_or_insert_with(|| Box::new([0; H]))[y] = new;
                    if new > 1 {
                        queue.push_back((p, y));
                    }
                }
            });
        }
        light
    }
    // WPObjectExporter expands the postprocessing box by one column on
    // each side. BlockPropertiesCalculator revisits entire touched chunks,
    // expanding vertically whenever a changed block reaches the limit.
    pub fn relight(&self, sky: &mut [Sky], [[x0, y0, z0], [x1, y1, z1]]: [[i32; 3]; 2]) {
        let grid = self.grid;
        let low = (y0 - 5).max(0) as usize;
        let high = (y1 + 1).clamp(0, H as i32 - 1) as usize;
        let mut columns = Vec::new();
        for x in ((x0 - 1) & !15).max(0)..((x1 | 15) + 1).min(grid.w as i32) {
            for z in ((z0 - 1) & !15).max(0)..((z1 | 15) + 1).min(grid.d as i32) {
                let i = z as usize * grid.w + x as usize;
                let col = &self.columns[i];
                columns.push(i);
                let mut beam = sky[i].get(high + 1).copied().unwrap_or(15);
                for h in (low..=high).rev() {
                    let loss = attenuation(trees::name(&self.palette[col[h] as usize]));
                    beam = beam.saturating_sub(if beam == 15 { loss } else { loss.max(1) });
                    sky[i][h] = beam;
                }
            }
        }
        let (mut bottom, mut top) = (low, high + 1);
        loop {
            let (mut next_low, mut next_high) = (H, 0);
            for &i in &columns {
                for h in (bottom..top).rev() {
                    let id = self.columns[i][h];
                    if sky[i][h] == 15 || attenuation(trees::name(&self.palette[id as usize])) == 15
                    {
                        continue;
                    }
                    let mut value = 0;
                    if id == WATER
                        && h + 1 < H
                        && self.columns[i][h + 1] == AIR
                        && sky[i][h + 1] == 15
                    {
                        value = 15
                    } else {
                        grid.neighbors(i, h, |p, y| value = value.max(sky[p][y].saturating_sub(1)));
                    }
                    if sky[i][h] != value {
                        sky[i][h] = value;
                        next_low = next_low.min(h.saturating_sub(1));
                        next_high = next_high.max((h + 2).min(H));
                    }
                }
            }
            if next_low >= next_high {
                break;
            }
            bottom = next_low;
            top = next_high;
        }
    }
    pub fn skylight(&self) -> Vec<Sky> {
        let opacity: Vec<_> = self
            .palette
            .iter()
            .map(|v| attenuation(trees::name(v)))
            .collect();
        let mut sky = vec![[0; H]; self.columns.len()];
        // Seed direct sky and put partially shaded cells in descending light buckets.
        // Full sunlight only needs to spread at the sides of shade or water.
        let mut buckets: [Vec<(usize, usize)>; 16] = std::array::from_fn(|_| vec![]);
        for (i, col) in self.columns.iter().enumerate() {
            let mut beam = 15u8;
            for y in (0..H).rev() {
                // WorldPainter gives a surface source under open sky full sunlight.
                if beam == 15 && col[y] == WATER && (y + 1 == H || col[y + 1] == AIR) {
                    sky[i][y] = 15;
                    continue;
                }
                let loss = opacity[col[y] as usize];
                beam = beam.saturating_sub(if beam == 15 { loss } else { loss.max(1) });
                if beam == 0 {
                    break;
                }
                sky[i][y] = beam;
            }
        }
        for (i, col) in self.columns.iter().enumerate() {
            for y in (self.heights[i].saturating_sub(64)..H).rev() {
                if sky[i][y] == 15 || opacity[col[y] as usize] == 15 {
                    continue;
                }
                self.grid.neighbors(i, y, |p, h| {
                    if sky[p][h] == 15 {
                        sky[i][y] = 14
                    }
                });
                let value = sky[i][y];
                if value > 1 {
                    buckets[value as usize].push((i, y))
                }
            }
        }
        for level in (2..15).rev() {
            for (i, y) in std::mem::take(&mut buckets[level]) {
                if sky[i][y] as usize != level {
                    continue;
                }
                self.grid.neighbors(i, y, |p, h| {
                    if sky[p][h] < level as u8 - 1 && opacity[self.columns[p][h] as usize] < 15 {
                        sky[p][h] = level as u8 - 1;
                        if level > 2 {
                            buckets[level - 1].push((p, h))
                        }
                    }
                });
            }
        }
        // Partial blocks that receive light take it from directly above.
        for (i, col) in self.columns.iter().enumerate() {
            let h = self.heights[i];
            if trees::name(&self.palette[col[h] as usize]) == "minecraft:dirt_path" {
                let above = sky[i][h + 1];
                sky[i][h] = if above == 15 {
                    15
                } else {
                    above.saturating_sub(1)
                };
            }
        }
        sky
    }
}

pub fn section(sky: &[Sky], start: usize, sy: usize, width: usize) -> ByteArray {
    let mut bytes = vec![0i8; 2048];
    for j in (0..256).step_by(2) {
        let p = start + j / 16 * width + j % 16;
        for y in 0..16 {
            let h = sy * 16 + y;
            bytes[y * 128 + j / 2] = (sky[p][h] | (sky[p + 1][h] << 4)) as i8;
        }
    }
    ByteArray::new(bytes)
}

#[test]
fn sky_and_lateral_spread() {
    let mut map = Map {
        deferred: Default::default(),
        grid: Grid::new((32, 32), 0, 0).unwrap(),
        columns: vec![[AIR; H]; 32 * 32],
        heights: vec![100; 32 * 32],
        palette: base_palette(),
        layered: vec![],
        habitat: vec![],
        biomes: vec![],
    };
    for col in &mut map.columns {
        col[..=100].fill(DIRT)
    }
    map.columns[16][110] = DIRT;
    map.columns[15][101] = WATER;
    map.columns[15][100] = WATER;
    assert!(!map.flows(15, 101));
    assert!(map.flows(15, 100));
    map.columns[15][100] = DIRT;
    map.columns[33][101] = WATER;
    assert!(map.flows(33, 101));
    for p in [1, 32, 34, 65] {
        map.columns[p][101] = DIRT;
    }
    assert!(!map.flows(33, 101));
    let sky = map.skylight();
    map.columns[15][50] = LAVA;
    map.columns[16][50] = WATER;
    map.columns[17][50] = AIR;
    let emitted = map.block_light();
    assert_eq!(emitted[15].as_ref().unwrap()[50], 15);
    assert_eq!(emitted[16].as_ref().unwrap()[50], 14);
    assert_eq!(emitted[17].as_ref().unwrap()[50], 13);
    assert!(emitted[18].is_none());
    assert_eq!(sky[16][110], 0);
    assert_eq!(sky[16][109], 14);
    assert_eq!(sky[15][101], 15);
    assert_eq!(sky[15][102], 15);
    assert_eq!(section(&sky, 0, 6, 32)[14 * 128 + 7] as u8, 255);
}
