// SPDX-License-Identifier: GPL-3.0-or-later
//! RiverExporter.addFeatures uses a new RiverSettings for every render.
use crate::{
    anvil::Result,
    chunk_factory::TerrainPalette,
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    geometry::filled_circle,
    materials::NamedPalette,
    mixed_material::MixedMaterial,
    perlin::PerlinNoise,
    surface_layers::columns,
    tile::{FLOOD_WITH_LAVA, RIVER},
};
const SHORE: i32 = 2;
const MAX_DEPTH: i32 = 7;
const MIN_DEPTH: i32 = 4;
const CONNECTION: i32 = 10;

#[derive(Clone)]
pub(crate) struct River {
    floor: PerlinNoise,
    bed: MixedMaterial,
}
impl River {
    pub fn load(d: &Dimension, p: &mut NamedPalette) -> Result<Option<Self>> {
        if !d.has_layer(RIVER) {
            return Ok(None);
        }
        Ok(Some(Self {
            floor: PerlinNoise::new(d.seed()),
            bed: MixedMaterial::riverbed(d.seed(), p)?,
        }))
    }
    fn dig(&mut self, d: &Dimension, r: &mut Region, p: &NamedPalette, x: i32, y: i32) {
        let Some(h) = d.int_height_at(x, y) else {
            return;
        };
        let level = d.water_at(x, y).unwrap();
        let wet = level > h && d.value(FLOOD_WITH_LAVA, x, y) == 0;
        let limit = MAX_DEPTH + SHORE;
        let variation = (self.floor.at_2d(x as f32 / 4.099, y as f32 / 4.099) + 0.5)
            * (MAX_DEPTH - MIN_DEPTH) as f32;
        let depth = (d.distance_to_edge(RIVER, x, y, limit as f32) as i32)
            .min(limit - crate::tile::round_height(variation));
        let ids = p.materials();
        for offset in 0..=depth + 1 {
            let z = if wet { level } else { h } - offset;
            if !wet && z <= 0 {
                break;
            }
            let Some(id) = r.block(x, y, z) else { continue };
            if offset >= depth {
                if (wet && z <= h) || (!wet && !p.properties(id).very_insubstantial) {
                    r.set_block(x, y, z, self.bed.sample(x, y, z as f32));
                }
            } else if !wet && offset < SHORE {
                if p.name(id) != "water" {
                    r.set_block(x, y, z, ids.air);
                }
            } else {
                r.set_block(x, y, z, ids.water);
            }
        }
    }
    fn connect(d: &Dimension, r: &mut Region, p: &NamedPalette, x: i32, y: i32) {
        let Some(level) = d.water_at(x, y) else {
            return;
        };
        if level <= d.int_height_at(x, y).unwrap() || d.flooded_count(x, y, 1, false) >= 9 {
            return;
        }
        let mut higher = false;
        filled_circle(CONNECTION, |a, b| {
            if !higher
                && d.value(RIVER, x + a, y + b) != 0
                && d.int_height_at(x + a, y + b)
                    .is_some_and(|h| h - SHORE > level)
            {
                higher = true;
            }
        });
        filled_circle(CONNECTION, |dx, dy| {
            let (a, b) = (x + dx, y + dy);
            if d.value(RIVER, a, b) == 0 || d.water_at(a, b).is_none_or(|v| v >= level) {
                return;
            }
            let top = if higher {
                level
            } else {
                level - ((dx * dx + dy * dy) as f32).sqrt() as i32
            };
            for z in (1..=top).rev() {
                let Some(id) = r.block(a, b, z) else { break };
                if matches!(p.name(id), "water" | "ice") || !p.properties(id).very_insubstantial {
                    break;
                }
                r.set_block(a, b, z, p.materials().water);
            }
        });
    }
    fn raise(d: &Dimension, r: &mut Region, p: &NamedPalette, x: i32, y: i32, to: i32) {
        if d.value(RIVER, x, y) == 0 {
            return;
        }
        let Some(h) = d.int_height_at(x, y) else {
            return;
        };
        for z in (d.build_limits().0 + 1..=h).rev() {
            let Some(id) = r.block(x, y, z) else { return };
            if p.properties(id).empty {
                continue;
            }
            if p.name(id) == "water" && z != -1 {
                for a in z..=to {
                    r.set_block(x, y, a, p.materials().water);
                }
            }
            return;
        }
    }
}
impl SecondPassLayerExporter for River {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(RIVER)
    }
    fn priority(&self) -> i32 {
        25
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let painted = columns(r)
            .filter(|&(x, y)| d.value(RIVER, x, y) != 0)
            .collect::<Vec<_>>();
        for &(x, y) in &painted {
            self.dig(d, r, p, x, y);
        }
        for &(x, y) in &painted {
            Self::connect(d, r, p, x, y);
        }
        for (x, y) in painted {
            let Some(h) = d.int_height_at(x, y) else {
                continue;
            };
            let water = |z| r.block(x, y, z).is_some_and(|i| p.name(i) == "water");
            if let Some(z) = (1..=h).rev().find(|&z| water(z) && !water(z - 1)) {
                for (a, b) in [(x + 1, y), (x, y + 1), (x - 1, y), (x, y - 1)] {
                    Self::raise(d, r, p, a, b, z - 1);
                }
            }
        }
        Ok(())
    }
}
