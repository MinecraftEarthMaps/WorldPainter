// SPDX-License-Identifier: GPL-3.0-or-later
//! themes.impl.fancy.FancyTheme and FancyPostGenerationTheme.
use super::*;
use crate::{
    terrain::Terrain,
    tile::{DECIDUOUS, FROST, JUNGLE, PINE, SWAMP},
};

enum Elevation {
    Map(Heights),
    Saved(crate::world_io::Anchor, Box<Dimension>),
}

pub(crate) struct Paint {
    pub(crate) terrain: Terrain,
    shore_jungle: bool,
    trees: Option<Layer>,
    frost: bool,
    snow: Option<Layer>,
}
impl Paint {
    pub(crate) fn apply(self, t: &mut Tile, u: usize, v: usize) {
        t.set_terrain(u, v, self.terrain.0);
        self.visit_layers(|l, value| t.set_value(l, u, v, value));
    }

    pub(crate) fn visit_layers(self, mut write: impl FnMut(Layer, u8)) {
        if self.shore_jungle {
            write(JUNGLE, 8);
        }
        if let Some(layer) = self.trees {
            write(layer, 8);
        }
        if self.frost {
            write(FROST, 1);
        }
        if let Some(layer) = self.snow {
            write(layer, 1);
        }
    }
}

pub(crate) struct Fancy {
    elevation: Elevation,
    humidity: Heights,
    temperature: Heights,
    forest: Heights,
    noise: Heights,
    pub(super) water: i32,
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
            let (anchor, saved) = w
                .dimensions
                .iter()
                .find(|(_, d)| d.source == source)
                .ok_or("missing FancyPostGenerationTheme dimension")?;
            Elevation::Saved(anchor.clone(), Box::new(saved.dimension.clone()))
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
        let (x, y) = ((t.x << 7) | u as i32, (t.y << 7) | v as i32);
        self.paint(None, x, y, t.height(u, v)).apply(t, u, v);
    }
    // A script can alter neighbouring heights between successive apply calls.
    // Read them before taking the mutable borrow of the destination tile.
    pub(crate) fn paint(&self, world: Option<&World2>, x: i32, y: i32, h: f32) -> Paint {
        let source = match &self.elevation {
            Elevation::Saved(anchor, saved) => Some(
                world
                    .and_then(|w| w.dimensions.get(anchor))
                    .map_or(&**saved, |p| &p.dimension),
            ),
            _ => None,
        };
        let water = self.water as f32;
        let noise = self.noise.sample(x, y);
        let temp = self.temperature.sample(x, y) - f64::from((h - water).max(0.) / 2.) + noise;
        let humidity = self.humidity.sample(x, y) + noise;
        let height = |dx, dy| {
            let (a, b) = (x.wrapping_add(dx), y.wrapping_add(dy));
            match &self.elevation {
                Elevation::Map(m) => m.sample(a, b) as f32,
                Elevation::Saved(..) => source.unwrap().height_at(a, b),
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
        let mut shore_jungle = false;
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
                shore_jungle = true;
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
        let trees = if !forest {
            None
        } else if temp > 20. && humidity > 55. {
            Some(if h < water + 2. { SWAMP } else { JUNGLE })
        } else if (temp > 20. && humidity > 40.) || (temp > 10. && humidity > 50.) {
            Some(DECIDUOUS)
        } else if temp > -20. && humidity > 50. {
            Some(PINE)
        } else {
            None
        };
        let snow = self
            .snow
            .filter(|_| temp < -10. && humidity > 50. && h > water && slope < 1.5);
        Paint {
            terrain,
            shore_jungle,
            trees,
            frost: temp < 0.,
            snow,
        }
    }
}

impl Fancy {
    pub(crate) fn script(
        world: &World2,
        settings: &crate::world_io::script_theme::FancySettings,
        snow: Layer,
        maps: [Option<Heights>; 5],
    ) -> Result<Self> {
        let [height, humidity, temperature, forest, noise] = maps;
        let elevation = if let Some(anchor) = &settings.dimension {
            let d = world
                .dimensions
                .get(anchor)
                .ok_or("unknown post-generation dimension")?;
            Elevation::Saved(anchor.clone(), Box::new(d.dimension.clone()))
        } else {
            Elevation::Map(height.ok_or("missing fancy elevation map")?)
        };
        let [base, dirt, stone] = settings.terrains()?;
        Ok(Self {
            elevation,
            humidity: humidity.ok_or("missing humidity map")?,
            temperature: temperature.ok_or("missing temperature map")?,
            forest: forest.ok_or("missing forest map")?,
            noise: noise.ok_or("missing noise map")?,
            water: settings.water,
            desert_max: settings.desert as f32,
            base,
            dirt,
            stone,
            snow: Some(snow),
        })
    }
}
