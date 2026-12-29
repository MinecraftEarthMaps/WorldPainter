// SPDX-License-Identifier: GPL-3.0-or-later
//! Terrain.GRASS decoration in world coordinates.
use super::{
    noise::{Noise, SEED},
    *,
};
use wp_slope::random::Random;

const FLOWERS: [&str; 14] = [
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
];
pub fn flower(n: &str) -> bool {
    FLOWERS.contains(&n.trim_start_matches("minecraft:"))
}
impl Map {
    pub fn decorate(&mut self, dir: &Path, sea: usize) -> Result<()> {
        self.cane(sea)?;
        let scrub = raster(self.grid, &dir.join("scrub_plants.tif"))?;
        let grass = Noise::new(169191195);
        let tall = Noise::new(31695680);
        let dandelion = Noise::new(145351781);
        let rose = Noise::new(28286488);
        let flower_field: [Noise; 4] = std::array::from_fn(|i| Noise::new(65226710 + i as i64));
        let mut plants = vec![];
        for (i, name) in FLOWERS
            .into_iter()
            .chain(["grass", "fern", "tall_grass", "large_fern"])
            .enumerate()
        {
            let pair = if (10..14).contains(&i) || i >= 16 {
                [
                    self.register(state(&format!("{name}[half=lower]")))?,
                    self.register(state(&format!("{name}[half=upper]")))?,
                ]
            } else {
                [self.register(state(name))?, AIR]
            };
            plants.push(pair);
        }
        for (i, col) in self.columns.iter_mut().enumerate() {
            let h = self.heights[i];
            if self.layered[i] || col[h] != GRASS || col[h + 1] != AIR {
                continue;
            }
            let x = self.grid.x + (i % self.grid.w) as i32;
            let z = self.grid.z + (i / self.grid.w) as i32;
            if scrub[i] == 1 {
                col[h + 1] = plants[14][0];
                continue;
            }
            let mut rng = Random::new(SEED + i64::from(x) * 65537 + i64::from(z) * 4099);
            let kind = if rng.bounded(10) == 0 {
                if dandelion.sample(x, z, 1) <= 0.2927792 && rose.sample(x, z, 1) <= 0.2927792 {
                    continue;
                }
                flower_field
                    .iter()
                    .fold(0, |acc, n| 2 * acc + usize::from(n.sample(x, z, 0) > 0.))
                    % 14
            } else {
                let v = grass.sample(x, z, 1) + (rng.next(24) as f32 / 16777216. * 0.3 - 0.15);
                if v <= 0.17834687 {
                    continue;
                }
                if tall.sample(x, z, 1) > 0. {
                    14 + 2 * usize::from(v > 0.22391343) + usize::from(rng.bounded(4) == 0)
                } else {
                    14 + usize::from(v > 0.2927792)
                }
            };
            let [base, upper] = plants[kind];
            if upper != AIR {
                if col[h + 2] != AIR {
                    continue;
                }
                col[h + 2] = upper;
            }
            col[h + 1] = base;
        }
        Ok(())
    }
}

impl Map {
    fn cane(&mut self, sea: usize) -> Result<()> {
        let noise = Noise::new(127411424);
        let cane = self.register(state("sugar_cane[age=0]"))?;
        let grid = self.grid;
        for cx in (0..grid.w).step_by(16) {
            for cz in (0..grid.d).step_by(16) {
                let wx = grid.x + cx as i32;
                let wz = grid.z + cz as i32;
                let mut rng = Random::new(SEED + i64::from((wx & 127) * 3 + (wz & 127) * 5));
                for dx in 0..16 {
                    for dz in 0..16 {
                        let i = (cz + dz) * grid.w + cx + dx;
                        let x = wx + dx as i32;
                        let z = wz + dz as i32;
                        if self.layered[i]
                            || self.heights[i] != sea
                            || self.columns[i][sea] != GRASS
                            || !noise.cane(x, z)
                        {
                            continue;
                        }
                        let mut wet = false;
                        grid.neighbors(i, sea, |p, _| {
                            let px = grid.x + (p % grid.w) as i32;
                            let pz = grid.z + (p / grid.w) as i32;
                            wet |= px >> 7 == x >> 7
                                && pz >> 7 == z >> 7
                                && self.columns[p][sea] == WATER
                                && self.heights[p] < sea;
                        });
                        if wet && rng.bounded(5) > 0 {
                            for block in &mut self.columns[i]
                                [sea + 1..(sea + 2 + rng.bounded(3) as usize).min(H)]
                            {
                                if *block != AIR {
                                    break;
                                }
                                *block = cane;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
