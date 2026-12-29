// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use fastnbt::ByteArray;

type Sky = [u8; H];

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
        palette: ["air", "bedrock", "dirt", "grass_block", "water"]
            .map(state)
            .to_vec(),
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
    assert_eq!(sky[16][110], 0);
    assert_eq!(sky[16][109], 14);
    assert_eq!(sky[15][101], 15);
    assert_eq!(sky[15][102], 15);
    assert_eq!(section(&sky, 0, 6, 32)[14 * 128 + 7] as u8, 255);
}
