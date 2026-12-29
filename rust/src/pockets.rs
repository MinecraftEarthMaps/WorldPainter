// SPDX-License-Identifier: GPL-3.0-or-later
//! UndergroundPocketsLayerExporter.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, FirstPassLayerExporter, Sample, TerrainPalette},
    dimension::Dimension,
    materials::NamedPalette,
    mixed_material::MixedMaterial,
    object_stream::{Handle, Stream},
    perlin::{level_for_promillage, PerlinNoise},
    terrain::Terrain,
    tile::{Layer, Tile, VOID},
    world_io::World2,
};
#[derive(Clone)]
enum Source {
    Mixed(MixedMaterial),
    Terrain(Terrain),
}
#[derive(Clone)]
pub(crate) struct Pockets {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
    source: Source,
    noise: PerlinNoise,
    thresholds: [f32; 15],
    scale: f64,
    min: i32,
    max: i32,
}

fn material_hash(s: &Stream, mixed: Handle) -> Option<i32> {
    let id = s.reference(mixed, "id");
    let value = s.number(id, "mostSigBits")? ^ s.number(id, "leastSigBits")?;
    Some((value ^ (value >> 32)) as i32)
}
fn has_saved_seed(s: &Stream, h: Handle) -> bool {
    material_hash(s, s.reference(h, "mixedMaterial")).is_some()
}
impl Pockets {
    pub fn load(
        w: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
        scope: crate::world_export::LayerScope,
        pending: &mut std::collections::BTreeSet<String>,
    ) -> Result<Vec<Self>> {
        let s = &w.stream;
        let mut layers = w
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h)
                    == Some("org.pepsoft.worldpainter.layers.pockets.UndergroundPocketsLayer")
                    && scope.includes_custom(s, h)
                    && d.has_layer(l)
            })
            .collect::<Vec<_>>();
        layers.sort_by_key(|&(layer, _)| layer);
        let mut out = Vec::new();
        for (layer, h) in layers {
            if !has_saved_seed(s, h) {
                let id = s.layer_id(h)?;
                pending.insert(format!(
                    "{id} uses a stable seed offset because the Java identity hash is not saved"
                ));
            }
            let mixed = s.reference(h, "mixedMaterial");
            let legacy = s.reference(h, "material");
            // MixedMaterial.hashCode delegates to UUID.hashCode. Java enum identity
            // hashes are process-local, so use the saved terrain ordinal in that case.
            let (source, offset) = if mixed != Handle::default() {
                (
                    Source::Mixed(MixedMaterial::load(s, mixed, d.seed(), p)?),
                    material_hash(s, mixed).unwrap_or(0),
                )
            } else if legacy != Handle::default() {
                let state = s.material_state(legacy)?;
                let hash = state
                    .encode_utf16()
                    .fold(0i32, |v, c| v.wrapping_mul(31).wrapping_add(c as i32));
                (
                    Source::Mixed(MixedMaterial::simple(p.project_material(s, legacy)?)),
                    hash,
                )
            } else {
                let terrain = s
                    .string_field(h, "terrain")
                    .and_then(Terrain::from_enum_name)
                    .ok_or("missing underground pockets terrain")?;
                (Source::Terrain(terrain), terrain.0 as i32)
            };
            let scale = 4.099f32 as f64 * (s.int(h, "scale", 100) as f64 / 100.);
            if scale <= 0. {
                return Err("invalid pocket scale".into());
            }
            let frequency = s.int(h, "frequency", 0) as f64;
            let thresholds = std::array::from_fn(|i| {
                level_for_promillage((frequency * 0.9f64.powi(7 - i as i32)) as f32)
            });
            out.push(Self {
                layer,
                order: crate::layer_order::LayerOrder::load(s, h, 15),
                source,
                scale,
                thresholds,
                noise: PerlinNoise::new(d.seed().wrapping_add(offset as i64)),
                min: s.int(h, "minLevel", i32::MIN),
                max: s.int(h, "maxLevel", i32::MAX),
            });
        }
        Ok(out)
    }
}
impl FirstPassLayerExporter for Pockets {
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
        t: &Tile,
        c: &mut Chunk,
        p: &mut dyn TerrainPalette,
    ) -> Result<()> {
        self.render_above(d, t, c, p, &[c.min; 256])
    }
    fn render_above(
        &mut self,
        d: &Dimension,
        t: &Tile,
        c: &mut Chunk,
        p: &mut dyn TerrainPalette,
        bottoms: &[i32; 256],
    ) -> Result<()> {
        for dx in 0..16 {
            for dy in 0..16 {
                let (x, y) = (c.x * 16 + dx, c.z * 16 + dy);
                let (u, v) = ((x & 127) as usize, (y & 127) as usize);
                let value = t.value(self.layer, u, v);
                if value == 0 || t.bit(VOID, u, v) {
                    continue;
                }
                let threshold = self.thresholds[value as usize - 1];
                let idx = (dx + dy * 16) as usize;
                let min = self.min.max(c.min + 1).max(bottoms[idx]);
                let surface = t.int_height(u, v);
                let max = d
                    .top_layer
                    .subsurface(x, y, surface, |a, b| d.int_height_at(a, b))
                    .min(self.max)
                    .min(c.max - 1);
                let coord = |v: i32| (v as f64 / self.scale) as f32;
                for z in (min..=max).rev() {
                    if threshold <= -0.5 || self.noise.at(coord(x), coord(y), coord(z)) >= threshold
                    {
                        let block = match &mut self.source {
                            Source::Mixed(m) => m.sample(x, y, z as f32),
                            Source::Terrain(terrain) => p.material_at_seed(
                                d.seed(),
                                Sample {
                                    terrain: *terrain,
                                    x,
                                    y,
                                    z: z as f32,
                                    surface,
                                },
                            )?,
                        };
                        if z < c.write_limit() {
                            c.columns[idx][(z - c.min) as usize] = p.stored(block);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
