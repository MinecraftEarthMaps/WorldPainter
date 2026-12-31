// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
#[derive(Clone)]
pub(super) struct Floating {
    shape: Arc<Shape>,
    walls: shape::Walls,
    first: First,
    above: i32,
    below: bool,
}
impl Floating {
    pub fn new(
        shape: Arc<Shape>,
        first: First,
        s: &Stream,
        h: Handle,
        volume_biomes: bool,
    ) -> Self {
        let above = if volume_biomes && s.int(h, "applyBiomesAboveGround", 0) != 0 {
            if s.int(h, "wpVersion", 0) < 5 {
                16
            } else {
                s.int(h, "biomeHeightAboveGround", 16)
            }
        } else {
            0
        };
        Self {
            shape,
            walls: shape::Walls::default(),
            first,
            above,
            below: volume_biomes && s.int(h, "applyBiomesBelowGround", 0) != 0,
        }
    }
}
impl FirstPassLayerExporter for Floating {
    fn layer(&self) -> Layer {
        self.shape.layer
    }
    fn priority(&self) -> i32 {
        self.shape.order.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.shape.order.index
    }
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        self.shape.order.view()
    }
    fn apply_everywhere(&self) -> bool {
        false
    }
    fn render(
        &mut self,
        d: &Dimension,
        surface: &Tile,
        c: &mut Chunk,
        p: &mut dyn TerrainPalette,
    ) -> Result<()> {
        let f = self.shape.custom.as_ref().unwrap();
        let Some(t) = f.tile(surface.x, surface.y) else {
            return Ok(());
        };
        let factory = self.shape.factory();
        let (ox, oy) = ((c.x & 7) * 16, (c.z & 7) * 16);
        let mut rng = Random::new(f.seed().wrapping_add((ox * 3 + oy * 5) as i64));
        let mut bottoms = [c.max; 256];
        for i in 0..16 {
            for j in 0..16 {
                let (u, v) = ((ox + i) as usize, (oy + j) as usize);
                if !surface.bit(self.shape.layer, u, v) {
                    continue;
                }
                let (x, y) = (c.x * 16 + i, c.z * 16 + j);
                let h = t.int_height(u, v);
                let (bottom, layer_bottom) = self.shape.bottoms(&mut self.walls, d, x, y, h);
                bottoms[(i + 16 * j) as usize] = layer_bottom;
                if t.bit(VOID, u, v) {
                    continue;
                }
                factory.apply_column(f, t, c, [u, v], ColumnMode::Floating(bottom), &mut rng, p)?;
                if self.below || self.above > 0 {
                    // FloatingLayerExporter.applyBiomes queries the floor dimension at chunk-local X/Z.
                    // Dimension returns Integer.MIN_VALUE for a missing tile.
                    // Preserve Java's subtraction, then clip writes to the chunk.
                    let height = f.int_height_at(i, j).unwrap_or(i32::MIN);
                    let start = height.wrapping_sub(f.top_layer.depth(i, j, height));
                    let id = biome(f, i, j);
                    if self.below {
                        let underground = f.underground_biome.unwrap_or(id);
                        for z in bottom.max(c.min)..start.min(c.max) {
                            self.shape.set_biome(c, i, j, z, underground)?;
                        }
                    }
                    if self.above > 0 {
                        for z in start.max(c.min)..height.wrapping_add(self.above).min(c.max) {
                            self.shape.set_biome(c, i, j, z, id)?;
                        }
                    }
                }
            }
        }
        crate::chunk_factory::render_tile_layers(&mut self.first, t, |exporter| {
            exporter.render_above(f, t, c, p, &bottoms)
        })
    }
}
