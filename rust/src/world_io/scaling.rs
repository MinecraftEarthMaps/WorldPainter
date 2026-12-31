// SPDX-License-Identifier: GPL-3.0-or-later
//! Dimension.transform and ScalingHelper use the factory for the backing
//! terrain and for interpolation taps beyond the original dimension.
use super::{import_theme::DimensionTheme, Anchor, World2};
use crate::{
    anvil::Result,
    master::heights::bicubic_grid,
    tile::{
        round_height, Layer, Tile, ANNOTATIONS, BIOME, FLOOD_WITH_LAVA, GARDEN_CATEGORY,
        NOT_PRESENT,
    },
    Heights,
};
use std::collections::BTreeSet;

pub struct Factory<'a> {
    pub min: i32,
    pub max: i32,
    pub water: i32,
    pub lava: bool,
    pub map: &'a Heights,
    pub theme: &'a DimensionTheme,
}
impl Factory<'_> {
    fn height(&self, x: i32, y: i32) -> f32 {
        (self.map.sample(x, y) as f32).clamp(self.min as f32, (self.max - 1) as f32)
    }
    pub fn fill(&self, t: &mut Tile) {
        for u in 0..128 {
            for v in 0..128 {
                let x = (t.x << 7) | u as i32;
                let y = (t.y << 7) | v as i32;
                t.set_height(u, v, self.height(x, y));
                t.set_water_level(u, v, self.water);
                if self.lava {
                    t.set_value(FLOOD_WITH_LAVA, u, v, 1);
                }
                self.theme.apply(t, u, v);
            }
        }
    }
}
impl World2 {
    pub fn scaled_tiles(
        &self,
        anchor: &Anchor,
        scale: f32,
        original: &Heights,
        factory: Factory<'_>,
    ) -> Result<Vec<Tile>> {
        if !(1..=65536).contains(&(i64::from(factory.max) - i64::from(factory.min))) {
            return Err("invalid tile height range".into());
        }
        if !scale.is_finite() || scale <= 0. {
            return Err("Expected positive scale".into());
        }
        let d = &self
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?
            .dimension;
        let mut coords = BTreeSet::new();
        let mut layers = BTreeSet::new();
        let bounds = |n: i32| {
            let start = n << 7;
            (round_height(start as f32 * scale) >> 7)
                ..=(round_height((start | 127) as f32 * scale) >> 7)
        };
        for t in d.tiles() {
            layers.extend(t.layers());
            for x in bounds(t.x) {
                for y in bounds(t.y) {
                    coords.insert((x, y));
                }
            }
        }
        let (discrete, smooth): (Vec<Layer>, Vec<Layer>) = layers.into_iter().partition(|&key| {
            matches!(key, BIOME | ANNOTATIONS | GARDEN_CATEGORY)
                || self
                    .stream
                    .number(self.script_layer_handle(key), "discrete")
                    .unwrap_or(0)
                    != 0
        });
        let sampler = ScalingHelper {
            source: d,
            scale,
            original,
            factory,
        };
        Ok(coords
            .into_iter()
            .filter_map(|(x, y)| {
                let (tile, present) = sampler.create(x, y, &discrete, &smooth);
                present.then_some(tile)
            })
            .collect())
    }
}

// ScalingHelper also accepts a loose tile collection and serves individual
// samples without creating a scaled dimension or dropping empty chunks.
pub struct ScalingHelper<'a> {
    pub source: &'a crate::dimension::Dimension,
    pub scale: f32,
    pub original: &'a Heights,
    pub factory: Factory<'a>,
}
impl ScalingHelper<'_> {
    fn tap(&self, x: f32, y: f32) -> (Option<(&Tile, usize, usize)>, f32) {
        let d = self.source;
        let factory = &self.factory;
        let fallback = Factory {
            map: self.original,
            ..*factory
        };
        let (x, y) = (round_height(x), round_height(y));
        let cell = d.at(x, y);
        let z = if let Some((t, u, v)) = cell {
            t.height(u, v)
        } else {
            // createTile quantises the additional height to 1/256 block.
            let raw = ((fallback.height(x, y) - factory.min as f32) * 256.) as i32;
            raw as f32 / 256. + factory.min as f32
        };
        (cell, z)
    }
    pub fn sample(&self, x: i32, y: i32, layer: Option<Layer>) -> f64 {
        let inv = 1.0f32 / self.scale;
        let (a, b) = (x as f32 * inv, y as f32 * inv);
        if let Some(l) = layer {
            return bicubic_grid(a, b, [0, 0], false, |u, v| {
                self.source.value(l, round_height(u), round_height(v))
            })
            .interpolate(|v| f64::from(*v));
        }
        let z = bicubic_grid(a, b, [0, 0], false, |u, v| self.tap(u, v))
            .interpolate(|(_, height)| f64::from(*height));
        f64::from(z.clamp(self.factory.min as f64, self.factory.max as f64) as f32)
    }
    pub fn create(&self, tx: i32, ty: i32, discrete: &[Layer], smooth: &[Layer]) -> (Tile, bool) {
        let d = self.source;
        let scale = self.scale;
        let factory = &self.factory;
        let reciprocal = 1.0f32 / scale;
        let mut tile = Tile::new(tx, ty, factory.min, factory.max);
        factory.fill(&mut tile);
        let mut missing = [0u16; 64];
        for u in 0..128 {
            for v in 0..128 {
                let x = ((tx << 7) | u as i32) as f32;
                let y = ((ty << 7) | v as i32) as f32;
                // ScalingHelper casts after division, while the affine
                // TransformingHeightMap multiplies by a float reciprocal.
                let Some((src, i, j)) = d.at((x / scale) as i32, (y / scale) as i32) else {
                    missing[(u >> 4) * 8 + (v >> 4)] += 1;
                    continue;
                };
                let (a, b) = (x * reciprocal, y * reciprocal);
                let grid = bicubic_grid(a, b, [0, 0], false, |u, v| self.tap(u, v));
                let z = grid.interpolate(|(_, height)| f64::from(*height));
                tile.set_height(u, v, z.clamp(factory.min as f64, factory.max as f64) as f32);
                tile.set_water_level(u, v, src.water_level(i, j));
                tile.set_terrain(u, v, src.terrain(i, j));
                for &l in smooth {
                    let value = grid.interpolate(|(cell, _)| {
                        f64::from(cell.map_or(l.default, |(t, i, j)| t.value(l, i, j)))
                    });
                    let value = (value + 0.5).floor() as u8;
                    if value != l.default {
                        tile.set_value(l, u, v, value);
                    }
                }
                for &l in discrete {
                    let value = src.value(l, i, j);
                    if value != l.default {
                        tile.set_value(l, u, v, value);
                    }
                }
            }
        }
        let mut present = false;
        for (i, count) in missing.into_iter().enumerate() {
            let (x, y) = ((i >> 3) << 4, (i & 7) << 4);
            if count == 256 {
                tile.set_value(NOT_PRESENT, x, y, 1);
            }
            present |= !tile.bit(NOT_PRESENT, x, y);
        }
        (tile, present)
    }
}
