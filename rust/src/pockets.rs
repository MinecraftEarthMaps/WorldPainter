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

// MixedMaterialManager assigns a new UUID to each distinct pre-UUID
// material. A legacy single-block layer creates its own MixedMaterial.
// Both identities last for the lifetime of the loaded project.
fn material_hash(
    s: &Stream,
    owner: Handle,
    layer: Handle,
    pending: &mut std::collections::BTreeSet<String>,
) -> Result<i32> {
    let id = s.reference(owner, "id");
    let (most, least) = match (s.number(id, "mostSigBits"), s.number(id, "leastSigBits")) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            pending.insert(format!(
                "{} has no saved material UUID and receives a fresh one on load",
                s.layer_id(layer)?
            ));
            let mut ids = s.migrated_ids.lock().unwrap_or_else(|e| e.into_inner());
            let (a, b) = ids
                .entry(owner)
                .or_insert_with(uuid::Uuid::new_v4)
                .as_u64_pair();
            (a as i64, b as i64)
        }
    };
    let value = most ^ least;
    Ok((value ^ (value >> 32)) as i32)
}

// Enum.hashCode is an identity hash. Share a process-local value for
// each terrain, including across independently loaded projects.
fn terrain_hash(terrain: Terrain) -> i32 {
    static HASHES: std::sync::LazyLock<[i32; 256]> = std::sync::LazyLock::new(|| {
        let mut rng = crate::random::Random::unseeded();
        std::array::from_fn(|_| rng.next(31) as i32)
    });
    HASHES[terrain.0 as usize]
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
            let mixed = s.reference(h, "mixedMaterial");
            let legacy = s.reference(h, "material");
            // UndergroundPocketsLayer.readObject replaces mixedMaterial
            // whenever the deprecated single material is present.
            let (source, offset) = if legacy != Handle::default() {
                (
                    Source::Mixed(MixedMaterial::simple(p.project_material(s, legacy)?)),
                    material_hash(s, h, h, pending)?,
                )
            } else if mixed != Handle::default() {
                (
                    Source::Mixed(MixedMaterial::load(s, mixed, d.seed(), p)?),
                    material_hash(s, mixed, h, pending)?,
                )
            } else {
                let id = s.layer_id(h)?;
                pending.insert(format!(
                    "{id} uses a process-local terrain identity hash which can differ from Java"
                ));
                let terrain = s
                    .string_field(h, "terrain")
                    .and_then(Terrain::from_enum_name)
                    .ok_or("missing underground pockets terrain")?;
                (Source::Terrain(terrain), terrain_hash(terrain))
            };
            let scale = 4.099f32 as f64 * (s.int(h, "scale", 0) as f64 / 100.);
            if scale < 0. {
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
                // The Java constructor permits scale zero. Non-finite
                // coordinates cannot pass the noise comparison, but the
                // replace-everything branch never samples noise.
                if self.scale == 0. && threshold > -0.5 {
                    continue;
                }
                let idx = (dx + dy * 16) as usize;
                let min = self.min.max(c.min + 1).max(bottoms[idx]);
                let surface = t.int_height(u, v);
                let max = d
                    .top_layer
                    .subsurface(x, y, surface, |a, b| d.int_height_at(a, b))
                    .min(self.max)
                    .min(c.max - 1);
                let dx = f64::from(x) / self.scale;
                let dy = f64::from(y) / self.scale;
                for z in (min..=max).rev() {
                    if threshold <= -0.5
                        || self.noise.at_double(dx, dy, f64::from(z) / self.scale) >= threshold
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
                            c.nbt.replace_block(
                                c.min,
                                z,
                                &mut c.columns[idx][(z - c.min) as usize],
                                p.stored(block),
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
