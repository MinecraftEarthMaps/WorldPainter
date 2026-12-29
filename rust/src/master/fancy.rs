// SPDX-License-Identifier: GPL-3.0-or-later
//! themes.impl.fancy.FancyTheme and FancyPostGenerationTheme.
use super::*;
use crate::{
    terrain::Terrain,
    tile::{DECIDUOUS, FROST, JUNGLE, PINE, SWAMP},
};

enum Elevation {
    Map(Heights),
    Saved(Box<Dimension>),
}

pub(crate) struct Fancy {
    elevation: Elevation,
    humidity: Heights,
    temperature: Heights,
    forest: Heights,
    noise: Heights,
    water: i32,
    desert_max: f32,
    base: Terrain,
    dirt: Terrain,
    stone: Terrain,
    snow: Option<Layer>,
}

impl Fancy {
    pub fn load(w: &World2, h: Handle, factory: Handle, reseed: Option<i64>) -> Result<Self> {
        let s = &w.stream;
        // Java shares child maps by reference. ScalingHelper reseeds the
        // factory height map and FancyTheme.setSeed reseeds the climate
        // maps. A shared child sees the change through every reference.
        let mut seeded = std::collections::HashSet::new();
        if reseed.is_some() {
            let mut stack = vec![
                s.reference(factory, "heightMap"),
                s.reference(h, "humidityMap"),
                s.reference(h, "temperatureMap"),
            ];
            while let Some(node) = stack.pop() {
                if node == Handle::default() || !seeded.insert(node) {
                    continue;
                }
                stack.extend(s.elements(s.reference(node, "children")));
                stack.extend(["heightMap1", "heightMap2"].map(|key| s.reference(node, key)));
            }
        }
        let map = |field: &str| {
            Heights::load(s, s.reference(h, field), |node| {
                reseed.filter(|_| seeded.contains(&node))
            })
            .ok_or_else(|| format!("unsupported FancyTheme {field}"))
        };
        let terrain = |field, default| {
            s.string_field(h, field)
                .and_then(Terrain::from_enum_name)
                .unwrap_or(default)
        };
        let elevation = if s
            .class_name(h)
            .is_some_and(|name| name.ends_with(".FancyPostGenerationTheme"))
        {
            let source = s.reference(h, "dimension");
            let saved = w
                .dimensions
                .values()
                .find(|d| d.source == source)
                .ok_or("missing FancyPostGenerationTheme dimension")?;
            Elevation::Saved(Box::new(saved.dimension.clone()))
        } else {
            Elevation::Map(map("heightMap")?)
        };
        let snow = s.reference(h, "snowLayer");
        let snow = if snow == Handle::default() {
            None
        } else {
            Some(
                w.layers
                    .get(s.layer_id(snow)?)
                    .ok_or("missing mountain snow layer")?
                    .0,
            )
        };
        Ok(Self {
            elevation,
            humidity: map("humidityMap")?,
            temperature: map("temperatureMap")?,
            forest: map("forestMap")?,
            noise: map("randomNoiseMap")?,
            water: s.int(h, "waterHeight", 62),
            desert_max: s.int(h, "desertMaxHeight", 82) as f32,
            base: terrain("baseTerrain", Terrain::GRASS),
            dirt: terrain("terrainDirtAndGravel", Terrain::CUSTOM_1),
            stone: terrain("terrainStoneAndGravel", Terrain::CUSTOM_2),
            snow,
        })
    }

    pub fn contains(&self, l: Layer) -> bool {
        matches!(l, FROST | JUNGLE | PINE | DECIDUOUS | SWAMP) || self.snow == Some(l)
    }

    pub fn apply(&self, t: &mut Tile, u: usize, v: usize) {
        let (x, y) = (t.x * 128 + u as i32, t.y * 128 + v as i32);
        let h = t.height(u, v);
        let water = self.water as f32;
        t.set_water_level(u, v, self.water);
        let noise = self.noise.sample(x, y);
        let temp = self.temperature.sample(x, y) - f64::from((h - water).max(0.) / 2.) + noise;
        let humidity = self.humidity.sample(x, y) + noise;
        let height = |dx, dy| {
            let (a, b) = (x.wrapping_add(dx), y.wrapping_add(dy));
            match &self.elevation {
                Elevation::Map(m) => m.sample(a, b) as f32,
                Elevation::Saved(d) => d.height_at(a, b),
            }
        };
        let slope = [(0, 1), (1, -1), (1, 0), (1, 1)]
            .into_iter()
            .map(|(a, b)| (height(a, b) - height(-a, -b)).abs())
            .fold(0f32, f32::max);
        let near_water =
            || height(0, 0) < water || (-5..=5).any(|a| (-5..=5).any(|b| height(a, b) < water));
        let low = slope < 0.75 && h < self.desert_max;
        let forest = slope <= 2. && h > water - 4. && self.forest.sample(x, y) > f64::from(0.35f32);
        let terrain = if slope > 2. {
            self.stone
        } else if slope > 1.5 {
            self.dirt
        } else if h < water - 4. {
            Terrain::BEACHES
        } else if h < water + 2. && near_water() {
            // A warm shore may carry both Jungle and SwampLand.
            if temp > 20. && humidity > 55. && low && self.forest.sample(x, y) > f64::from(0.35f32)
            {
                t.set_value(JUNGLE, u, v, 8);
            }
            Terrain::BEACHES
        } else if temp < -5. {
            Terrain::BARE_GRASS
        } else if humidity < 40. {
            if low {
                Terrain::DESERT
            } else {
                Terrain::SANDSTONE
            }
        } else {
            self.base
        };
        t.set_terrain(u, v, terrain.0);
        if forest {
            let trees = if temp > 20. && humidity > 55. {
                Some(if h < water + 2. { SWAMP } else { JUNGLE })
            } else if (temp > 20. && humidity > 40.) || (temp > 10. && humidity > 50.) {
                Some(DECIDUOUS)
            } else if temp > -20. && humidity > 50. {
                Some(PINE)
            } else {
                None
            };
            if let Some(l) = trees {
                t.set_value(l, u, v, 8);
            }
        }
        if temp < 0. {
            t.set_value(FROST, u, v, 1);
            if temp < -10. && humidity > 50. && h > water && slope < 1.5 {
                if let Some(l) = self.snow {
                    t.set_value(l, u, v, 1);
                }
            }
        }
    }
}
