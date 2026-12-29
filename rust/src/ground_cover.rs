// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore GroundCoverLayerExporter and GroundCoverLayer.readObject defaults.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, FirstPassLayerExporter, MaterialId, TerrainPalette},
    dimension::Dimension,
    materials::NamedPalette,
    mixed_material::{MixedMaterial, NoiseHeightMap},
    object_stream::Handle,
    tile::{Layer, Tile},
    world_io::World2,
};
use std::f64::consts::PI;

#[derive(Clone, PartialEq)]
enum Edge {
    Sheer,
    Linear,
    Smooth,
    Rounded,
}
#[derive(Clone)]
enum Anchor {
    Bedrock,
    Terrain,
    Top,
}
#[derive(Clone)]
pub struct GroundCover {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
    thickness: i32,
    width: i32,
    edge: Edge,
    anchor: Anchor,
    noise: Option<NoiseHeightMap>,
    material: MixedMaterial,
    smooth: bool,
    full_snow: MaterialId,
    snow_block: MaterialId,
}
impl GroundCover {
    pub fn load(w: &World2, d: &Dimension, p: &mut NamedPalette) -> Result<Vec<Self>> {
        Self::load_in(w, d, p, crate::world_export::LayerScope::Main)
    }
    pub(crate) fn load_in(
        w: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
        scope: crate::world_export::LayerScope,
    ) -> Result<Vec<Self>> {
        let s = &w.stream;
        let mut layers: Vec<_> = w
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h)
                    == Some("org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer")
                    && scope.includes_custom(s, h)
                    && d.has_layer(l)
            })
            .collect();

        layers.sort_by_key(|&(layer, _)| layer);
        let mut out = Vec::new();
        for (layer, h) in layers {
            out.push(Self::read(w, d, p, layer, h)?);
        }
        Ok(out)
    }
    pub(crate) fn read(
        w: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
        layer: Layer,
        h: Handle,
    ) -> Result<Self> {
        let s = &w.stream;
        let thickness = match s.int(h, "thickness", 1) {
            0 => 1,
            i32::MIN => return Err("invalid cover thickness".into()),
            v => v,
        };
        let mixed = s.reference(h, "mixedMaterial");
        let material = if mixed == Handle::default() {
            MixedMaterial::simple(p.project_material(s, s.reference(h, "material"))?)
        } else {
            MixedMaterial::load(s, mixed, d.seed(), p)?
        };
        let shape = s.string_field(h, "edgeShape");
        let width = if shape.is_none() {
            1
        } else {
            s.int(h, "edgeWidth", 1)
        };
        let edge = match shape {
            Some("LINEAR") => Edge::Linear,
            Some("SMOOTH") => Edge::Smooth,
            Some("ROUNDED") => Edge::Rounded,
            None if thickness != 1 => Edge::Rounded,
            _ => Edge::Sheer,
        };
        let anchor = match s.string_field(h, "layerAnchor") {
            Some("TERRAIN") => Anchor::Terrain,
            Some("TOP_OF_LAYER") => Anchor::Top,
            _ => Anchor::Bedrock,
        };
        let n = s.reference(h, "noiseSettings");
        let noise = if n == Handle::default() {
            None
        } else {
            Some(NoiseHeightMap::load(
                s,
                n,
                d.seed().wrapping_add(135101785),
            )?)
        };
        let full_snow = p.intern("snow[layers=8]")?;
        Ok(Self {
            layer,
            order: crate::layer_order::LayerOrder::load(s, h, 30),

            thickness,
            width,
            edge,
            anchor,
            noise,
            smooth: s.int(h, "smooth", 0) != 0 || material.single() == Some(full_snow),
            material,
            full_snow,
            snow_block: p.intern("snow_block")?,
        })
    }
    pub(crate) fn incidental(
        &mut self,
        d: &Dimension,
        r: &mut crate::export::Region,
        p: &NamedPalette,
        [x, y, z]: [i32; 3],
    ) {
        let Some(id) = r.block(x, y, z - 1) else {
            return;
        };
        let base = p.properties(id);
        if base.empty || base.insubstantial {
            return;
        }
        let count = (self.thickness.abs() as f64
            + self.noise.as_ref().map_or(0., |n| n.variation_2d(x, y))) as i32;
        let (min, max) = d.build_limits();
        for i in 0..count {
            let a = if self.thickness > 0 { z + i } else { z - 1 - i };
            if a < min + i32::from(!d.bottomless) || a >= max {
                break;
            }
            let Some(old) = r.block(x, y, a) else { break };
            let props = p.properties(old);
            if self.thickness < 0 && props.empty {
                continue;
            }
            let mat = self.material.sample(x, y, a as f32);
            let m = p.properties(mat);
            if self.thickness < 0
                || !m.empty && (!m.very_insubstantial || props.empty || props.insubstantial)
            {
                r.set_block(x, y, a, p.stored(mat));
            }
        }
    }
    fn thickness_at(
        &self,
        d: &Dimension,
        tile: &Tile,
        [x, y]: [i32; 2],
        [west, east, north, south]: [bool; 4],
    ) -> (i32, f32) {
        let mut dist = f32::INFINITY;
        if self.thickness.abs() > 1 && self.edge != Edge::Sheer && self.width > 0 {
            let limit = self.width as f32 + 1.;
            dist = d.distance_to_edge(self.layer, x, y, limit);
            // Bundled GroundCoverLayerExporter ignores a distance caused
            // by missing terrain if the paint reaches that side of the tile.
            // Both the integral and smooth calculations use this guard.
            let (u, v) = ((x & 127) as usize, (y & 127) as usize);
            if dist < limit
                && ((west && (u as f32) < dist && tile.bit(self.layer, 0, v))
                    || (east && ((127 - u) as f32) < dist && tile.bit(self.layer, 127, v))
                    || (north && (v as f32) < dist && tile.bit(self.layer, u, 0))
                    || (south && ((127 - v) as f32) < dist && tile.bit(self.layer, u, 127)))
            {
                dist = f32::INFINITY;
            }
        }
        let delta = self.noise.as_ref().map_or(0., |n| n.variation_2d(x, y));
        self.edge
            .thickness(self.thickness, self.width, self.smooth, dist, delta)
    }
}
impl Edge {
    fn thickness(
        &self,
        thickness: i32,
        width: i32,
        smoothing: bool,
        dist: f32,
        delta: f64,
    ) -> (i32, f32) {
        let n = thickness.wrapping_abs();
        let mut whole = n;
        let mut smooth = n as f32;
        if n > 1 && *self != Edge::Sheer && width > 0 {
            let width = width as f32;
            let rounded = || (1. - (1. - (dist as f64 - 0.5) / width as f64).powi(2)).sqrt();
            if dist < width + 1. {
                let f = ((dist - 1.) / (width - 1.)) as f64;
                let span = (n - 2) as f64;
                whole = match self {
                    Edge::Linear => (1.5 + f * span) as i32,
                    Edge::Smooth => (1.5 + span / 2. - (f * PI).cos() * span / 2.) as i32,
                    Edge::Rounded => (1.5 + rounded() * span) as i32,
                    Edge::Sheer => n,
                };
            }
            if smoothing && dist < width {
                let f = (dist / (width + 1.)) as f64;
                smooth = (match self {
                    Edge::Linear => f,
                    Edge::Smooth => (1. - (f * PI).cos()) / 2.,
                    Edge::Rounded => rounded(),
                    Edge::Sheer => 1.,
                } * n as f64) as f32;
            }
        }
        (
            (whole as f64 + delta) as i32,
            (smooth as f64 + delta) as f32,
        )
    }
}

/// Capture the layer parameters once when a script renders a chunk.
pub fn thickness_profile(
    shape: &str,
    thickness: i32,
    width: i32,
    smooth: bool,
) -> impl Fn(f32, f64) -> (i32, f32) {
    let edge = match shape {
        "LINEAR" => Edge::Linear,
        "SMOOTH" => Edge::Smooth,
        "ROUNDED" => Edge::Rounded,
        _ => Edge::Sheer,
    };
    move |distance, delta| edge.thickness(thickness, width, smooth, distance, delta)
}
impl GroundCover {
    fn offset(&self, height: i32, whole: i32) -> i32 {
        let Some(pattern) = self.material.pattern_height() else {
            return 0;
        };
        match (&self.anchor, self.thickness > 0) {
            (Anchor::Bedrock, _) => 0,
            (Anchor::Terrain, true) => -height - 1,
            (Anchor::Terrain, false) => whole - height - 1,
            (Anchor::Top, true) => pattern - height - whole - 1,
            (Anchor::Top, false) => pattern - height - 1,
        }
    }
}
impl FirstPassLayerExporter for GroundCover {
    fn layer(&self) -> Layer {
        self.layer
    }
    fn priority(&self) -> i32 {
        self.order.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.order.index
    }
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        self.order.view()
    }
    fn apply_everywhere(&self) -> bool {
        false
    }
    fn render(
        &mut self,
        d: &Dimension,
        tile: &Tile,
        c: &mut Chunk,
        p: &mut dyn TerrainPalette,
    ) -> Result<()> {
        let min = c.min + i32::from(!d.bottomless);
        let missing = if crate::world_io::platform::mcem()
            && self.thickness.abs() > 1
            && self.edge != Edge::Sheer
        {
            let (tx, ty) = (c.x >> 3, c.z >> 3);
            [
                !d.present(tx - 1, ty),
                !d.present(tx + 1, ty),
                !d.present(tx, ty - 1),
                !d.present(tx, ty + 1),
            ]
        } else {
            [false; 4]
        };
        for dx in 0..16 {
            for dy in 0..16 {
                let (x, y) = (c.x * 16 + dx, c.z * 16 + dy);
                let (u, v) = ((x & 127) as usize, (y & 127) as usize);
                if !tile.bit(self.layer, u, v) {
                    continue;
                }
                let h = tile.int_height(u, v);
                if !(c.min..c.max).contains(&h) {
                    continue;
                }
                let limit = c.write_limit();
                let col = &mut c.columns[(dx + dy * 16) as usize];
                let base = p.properties(col[(h - c.min) as usize]);
                if base.empty || base.insubstantial {
                    continue;
                }
                let (whole, smooth) = self.thickness_at(d, tile, [x, y], missing);
                let offset = self.offset(h, whole);
                if self.thickness < 0 {
                    for dy in 0..whole.min(h - min + 1) {
                        let z = h - dy;
                        let old = &mut col[(z - c.min) as usize];
                        if !p.properties(*old).empty {
                            c.nbt.replace_block(
                                c.min,
                                z,
                                old,
                                p.stored(self.material.sample(x, y, (z + offset) as f32)),
                            );
                        }
                    }
                } else {
                    let mut eighths = if self.smooth {
                        (((tile.height(u, v) + smooth - h as f32) * 8.).round() as i32).max(1)
                    } else {
                        whole.saturating_mul(8)
                    };
                    for z in h + 1..c.max {
                        if eighths <= 0 {
                            break;
                        }
                        let old = &mut col[(z - c.min) as usize];
                        let existing = p.properties(*old);
                        let id = self.material.sample(x, y, (z + offset) as f32);
                        let info = p.properties(id);
                        if z < limit
                            && !info.empty
                            && (!info.very_insubstantial
                                || existing.empty
                                || existing.insubstantial)
                        {
                            let mat = if self.smooth && eighths < 8 {
                                p.cover_layers(id, eighths as u8)?
                            } else if self.smooth && id == self.full_snow {
                                self.snow_block
                            } else {
                                id
                            };
                            *old = p.stored(mat);
                        }
                        eighths -= 8;
                    }
                }
            }
        }
        Ok(())
    }
}
