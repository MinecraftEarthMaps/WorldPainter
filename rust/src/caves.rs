// SPDX-License-Identifier: GPL-3.0-or-later
//! CavernsExporter and ChasmsExporter share the AbstractCavesExporter column pass.
mod decoration;
mod tunnels;
use crate::{
    anvil::Result,
    chunk_factory::TerrainPalette,
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    perlin::PerlinNoise,
    tile::{Layer, CAVERNS, CHASMS, VOID},
};

#[derive(Clone)]
pub struct Carver {
    layer: Layer,
    minimum: i32,
    maximum: i32,
    everywhere: u8,
    water: i32,
    lava: bool,
    glass: bool,
    breaking: bool,
    leave_water: bool,
    decorations: decoration::Decorations,
    noise: Vec<PerlinNoise>,
}
impl Carver {
    pub(crate) fn load_for_version(
        s: &Stream,
        h: Handle,
        d: &Dimension,
        version: i32,
        scope: crate::world_export::LayerScope,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        let modern = version >= 2724;
        let settings = s.entries(s.reference(h, "layerSettings"))?;
        let mut out: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
        if let Some(tunnels) = tunnels::Tunnels::load(s, &settings, d, modern, scope)? {
            if scope.feature_count(d, crate::tile::CAVES, tunnels.required_layer().is_none()) == 2 {
                // Each exporter maintains its own set of excavated blocks.
                if let Some(other) = tunnels::Tunnels::load(s, &settings, d, modern, scope)? {
                    out.push(Box::new(other));
                }
            }
            out.push(Box::new(tunnels));
        }
        for (layer, name, field) in [
            (CAVERNS, "Caverns", "cavernsEverywhereLevel"),
            (CHASMS, "Chasms", "chasmsEverywhereLevel"),
        ] {
            let setting = settings
                .iter()
                .find(|(k, _)| s.class_name(*k).and_then(|c| c.rsplit('.').next()) == Some(name))
                .map(|&(_, v)| v)
                .unwrap_or_default();
            let everywhere = s.int(setting, field, 0).clamp(0, 15) as u8;
            if everywhere == 0 && !d.has_layer(layer) {
                continue;
            }
            let (min, max) = d.build_limits();
            let maximum = match s.int(setting, "maximumLevel", 0) {
                0 => max - 1,
                n => n.min(max - 1),
            };
            for _ in 0..scope.feature_count(d, layer, everywhere > 0) {
                out.push(Box::new(Self {
                    layer,
                    minimum: s.int(setting, "minimumLevel", i32::MIN),
                    maximum,
                    everywhere,
                    water: s.int(setting, "waterLevel", i32::MIN).max(min - 1),
                    lava: s.int(setting, "floodWithLava", 0) != 0,
                    glass: s.int(setting, "glassCeiling", 0) != 0,
                    breaking: s.int(setting, "surfaceBreaking", 0) != 0,
                    leave_water: s.int(setting, "leaveWater", 1) != 0,
                    decorations: decoration::Decorations::load(s, setting, d.seed(), modern)?,
                    noise: [37, 41, 43, 47, 49, 51]
                        .into_iter()
                        .take(if layer == CAVERNS { 1 } else { 6 })
                        .map(|offset| PerlinNoise::new(d.seed().wrapping_add(offset)))
                        .collect(),
                }));
            }
        }
        Ok(out)
    }
    fn excavates(&self, x: i32, y: i32, z: i32, bias: f32) -> bool {
        let (px, py) = (x as f32 / 32.771, y as f32 / 32.771);
        if self.layer == CAVERNS {
            return self.noise[0].at(px, py, z as f32 / 16.411) + 0.5 - bias > 0.5;
        }
        let pz = (z + 15) as f32 / 32.771;
        let sample = |n: &PerlinNoise| n.at(px, py, pz);
        self.noise.chunks_exact(3).any(|n| {
            sample(&n[2]) - bias + 0.5 > 0.5
                && ((sample(&n[0]) * 25.) as f64).sin() + 0.5 > 0.5
                && ((sample(&n[1]) * 25.) as f64).cos() / 2. + 0.5 > 0.5
        })
    }
}
impl SecondPassLayerExporter for Carver {
    fn timing_layer(&self) -> Option<crate::tile::Layer> {
        Some(self.layer)
    }
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        (self.everywhere == 0).then_some(self.layer)
    }
    fn priority(&self) -> i32 {
        if self.layer == CAVERNS {
            20
        } else {
            21
        }
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::Carve || self.decorations.active()
    }
    fn render(
        &mut self,
        stage: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let (min, max) = d.build_limits();
        let mut rng = crate::random::Random::new(d.seed().wrapping_add(38));
        let fall = self.minimum == min && d.bottomless;
        let bottom = if fall { min } else { self.minimum.max(min + 1) };
        let ids = p.materials();
        let fluid = if self.lava { ids.lava } else { ids.water };
        let glass = p.intern("glass")?;
        let mut chunks: Vec<_> = r.chunks.keys().copied().collect();
        chunks.sort_unstable_by_key(|&(x, y)| (x >> 3, y >> 3, x, y));
        for (cx, cy) in chunks {
            let Some(t) = d.tile(cx >> 3, cy >> 3) else {
                continue;
            };
            if self.everywhere == 0 && !t.layers().any(|l| l == self.layer) {
                continue;
            }
            for dx in 0..16 {
                for dy in 0..16 {
                    let (x, y) = (cx * 16 + dx, cy * 16 + dy);
                    let (u, v) = ((x & 127) as usize, (y & 127) as usize);
                    if t.bit(VOID, u, v) {
                        continue;
                    }
                    let value = t.value(self.layer, u, v).max(self.everywhere);
                    let idx = (dx + dy * 16) as usize;
                    if stage == Stage::Carve && self.glass {
                        r.chunks.get_mut(&(cx, cy)).unwrap().heights[idx] = 1;
                    }
                    if value == 0 {
                        continue;
                    }
                    let top = t.int_height(u, v).min(self.maximum);
                    let cover = top - d.top_layer.depth(x, y, top).max(3);
                    let mut breached = false;
                    for z in (bottom..=top).rev() {
                        if stage == Stage::Carve
                            && r.block(x, y, z).is_none_or(|id| p.properties(id).empty)
                        {
                            breached = true;
                            continue;
                        }
                        let upper = if self.breaking { i32::MAX } else { cover - z };
                        let lower = if fall {
                            i32::MAX
                        } else {
                            (z - 1).wrapping_sub(self.minimum)
                        };
                        let mut bias = 0.5
                            * (0.1 * (10i32.wrapping_sub(upper.min(lower).min(10))) as f32)
                                .max(1. - value as f32 / 15.);
                        if fall && z < min + 5 {
                            bias -= (min + 5 - z) as f32 * 0.05;
                        }
                        if !self.excavates(x, y, z, bias) {
                            continue;
                        }
                        if stage == Stage::AddFeatures {
                            self.decorations.decorate(d, r, p, &mut rng, [x, y, z])?;
                            continue;
                        }
                        if !breached && z < self.maximum {
                            // AbstractCavesExporter.processBlock uses chunk-local indices on the tile here.
                            let ceiling = t.int_height(dx as usize, dy as usize).min(max - 1);
                            if self.glass {
                                for a in z + 1..=ceiling {
                                    r.set_block(x, y, a, glass);
                                }
                            }
                            if self.breaking && !self.leave_water {
                                let above = r.block(x, y, z + 1).unwrap_or(ids.air);
                                if matches!(p.name(above), "water" | "lava") {
                                    for a in z + 1..=ceiling {
                                        if r.block(x, y, a)
                                            .is_none_or(|id| p.name(id) != p.name(above))
                                        {
                                            break;
                                        }
                                        r.set_block(x, y, a, ids.air);
                                    }
                                }
                            }
                        }
                        breached = true;
                        r.set_block(x, y, z, if z > self.water { ids.air } else { fluid });
                    }
                }
            }
        }
        Ok(())
    }
}
