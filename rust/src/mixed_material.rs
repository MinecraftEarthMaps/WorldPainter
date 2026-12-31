// SPDX-License-Identifier: GPL-3.0-or-later
//! MixedMaterial.init/getMaterial and NoiseHeightMap variation.
use crate::{
    anvil::Result,
    chunk_factory::MaterialId,
    materials::NamedPalette,
    object_stream::{Field, Handle, Stream},
    perlin::{level_for_promillage, PerlinNoise},
    random::Random,
    terrain::Terrain,
};
use std::sync::{Arc, Mutex};

const LAYER_NOISE_OFFSET: i64 = 55904327;

#[derive(Clone)]
pub struct NoiseHeightMap {
    seed: i64,
    noise: PerlinNoise,
    scale: f64,
    octaves: i32,
    range: i32,
}
impl Stream {
    pub fn real(&self, h: Handle, name: &str, default: f64) -> f64 {
        match self.field(h, name) {
            Some(Field::Float(v)) => *v,
            Some(Field::Number(v)) => *v as f64,
            _ => default,
        }
    }
    fn mixed_mode(&self, h: Handle, count: usize) -> &str {
        self.string_field(h, "mode").unwrap_or(if count == 1 {
            "SIMPLE"
        } else if self.int(h, "noise", 0) != 0 {
            "NOISE"
        } else {
            "BLOBS"
        })
    }
    // MixedMaterialManager.register compares pre-UUID materials by settings.
    // NoiseSettings.equals excludes seed. Row.equals uses floatToIntBits.
    pub(crate) fn same_material_settings(&self, a: Handle, b: Handle) -> Result<bool> {
        let bits = |f: f32| {
            if f.is_nan() {
                f32::NAN.to_bits()
            } else {
                f.to_bits()
            }
        };
        let scale = |h| bits(self.real(h, "scale", 1.) as f32);
        let variation = |h| {
            let v = self.reference(h, "variation");
            (v != Handle::default()).then(|| {
                (
                    self.int(v, "range", 0),
                    self.int(v, "roughness", 0),
                    scale(v),
                )
            })
        };
        if ["biome", "repeat"]
            .iter()
            .any(|k| self.int(a, k, 0) != self.int(b, k, 0))
            || ["scale", "layerXSlope", "layerYSlope"]
                .iter()
                .any(|k| self.real(a, k, 0.) != self.real(b, k, 0.))
            || variation(a) != variation(b)
        {
            return Ok(false);
        }
        let rows = |h| self.elements(self.reference(h, "rows")).collect::<Vec<_>>();
        let (left, right) = (rows(a), rows(b));
        if left.len() != right.len()
            || self.mixed_mode(a, left.len()) != self.mixed_mode(b, right.len())
        {
            return Ok(false);
        }
        // BLOBS.init sorts stably by occurrence and overwrites chance
        // on every row except the last (the background). The recomputed
        // values agree whenever the ordered occurrence counts agree.
        let blobs = self.mixed_mode(a, left.len()) == "BLOBS";
        let background = left
            .iter()
            .copied()
            .max_by_key(|&h| self.int(h, "occurrence", 0));
        let chance = |h| bits(self.real(h, "chance", 0.) as f32);
        for (x, y) in left.into_iter().zip(right) {
            if self.int(x, "occurrence", 0) != self.int(y, "occurrence", 0)
                || scale(x) != scale(y)
                || ((!blobs || Some(x) == background) && chance(x) != chance(y))
                || self.material_key(self.reference(x, "material"))?
                    != self.material_key(self.reference(y, "material"))?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub fn custom_terrains(&self, world: Handle) -> impl Iterator<Item = (Terrain, Handle)> + '_ {
        // World2 version zero used a sparse Material[] with the same slot
        // indices. Keep the empty slots when resolving the terrain ordinal.
        let mixed = self.reference(world, "mixedMaterials");
        let array = if mixed == Handle::default() && self.int(world, "wpVersion", 0) < 1 {
            self.reference(world, "customMaterials")
        } else {
            mixed
        };
        self.elements(array).enumerate().filter_map(|(i, h)| {
            if h == Handle::default() {
                return None;
            }
            Terrain::from_enum_name(&format!("CUSTOM_{}", i + 1)).map(|t| (t, h))
        })
    }
}
impl NoiseHeightMap {
    pub fn load(s: &Stream, h: Handle, seed: i64) -> Result<Self> {
        Self::configured(
            seed,
            s.int(h, "range", 0),
            s.int(h, "roughness", 0),
            s.real(h, "scale", 1.) as f32,
        )
    }
    pub fn configured(seed: i64, range: i32, roughness: i32, scale: f32) -> Result<Self> {
        let scale = scale / 5.;
        if !(0..10).contains(&roughness) || !scale.is_finite() || scale <= 0. {
            return Err("invalid noise settings".into());
        }
        Ok(Self {
            seed,
            noise: PerlinNoise::new(seed),
            scale: scale as f64,
            octaves: roughness + 1,
            range,
        })
    }
    pub(crate) fn height(&self) -> f64 {
        self.range.wrapping_mul(2) as f64
    }
    fn height_2d(&self, x: i32, y: i32) -> f64 {
        self.noise.height_value(
            &[x as f64, y as f64],
            self.height(),
            self.scale,
            self.octaves,
        )
    }
    pub fn variation_2d(&self, x: i32, y: i32) -> f64 {
        self.height_2d(x, y) - self.range as f64
    }
    /// TunnelLayerHelper casts the sampled height before removing the
    /// offset. Floating bottoms and ground cover retain fractional values.
    pub(crate) fn integer_variation_2d(&self, x: i32, y: i32) -> i32 {
        (self.height_2d(x, y) as i32).wrapping_sub(self.range)
    }
    pub fn variation(&self, x: i32, y: i32, z: f32) -> f64 {
        self.value(x, y, z as f64) - self.range as f64
    }
    pub(crate) fn value(&self, x: i32, y: i32, z: f64) -> f64 {
        self.noise.height_value(
            &[x as f64, y as f64, z],
            self.height(),
            self.scale,
            self.octaves,
        )
    }
}

struct Row {
    material: MaterialId,
    count: i32,
    scale: f32,
}
#[derive(Clone)]
struct Blob {
    material: MaterialId,
    noise: PerlinNoise,
    chance: f32,
    scale: f32,
}
#[derive(Clone)]
struct Pattern {
    ends: Vec<(i32, MaterialId)>,
    height: i32,
}
impl Pattern {
    fn at(&self, i: i32) -> MaterialId {
        self.ends[self.ends.partition_point(|&(end, _)| end <= i)].1
    }
}
#[derive(Clone)]
enum Mode {
    Simple(MaterialId),
    Noise(Pattern, Arc<Mutex<Random>>),
    Blobs(Vec<Blob>, MaterialId, i64),
    Layered {
        pattern: Pattern,
        repeat: bool,
        slopes: [f64; 2],
        variation: Option<Box<NoiseHeightMap>>,
    },
}
#[derive(Clone)]
pub struct MixedMaterial(Mode);
impl MixedMaterial {
    pub fn simple(id: MaterialId) -> Self {
        Self(Mode::Simple(id))
    }
    /// Create a non-repeating pattern from editor rows (top to bottom).
    pub fn layered(rows: &[(MaterialId, i32)]) -> Result<Self> {
        let mut height = 0i32;
        let mut ends = Vec::with_capacity(rows.len());
        for &(id, count) in rows.iter().rev() {
            if count <= 0 {
                return Err("invalid layer thickness".into());
            }
            height = height
                .checked_add(count)
                .ok_or("layer thickness overflow")?;
            ends.push((height, id));
        }
        if height == 0 {
            return Err("empty material pattern".into());
        }
        Ok(Self(Mode::Layered {
            pattern: Pattern { height, ends },
            repeat: false,
            slopes: [0.; 2],
            variation: None,
        }))
    }
    pub fn single(&self) -> Option<MaterialId> {
        match self.0 {
            Mode::Simple(id) => Some(id),
            _ => None,
        }
    }
    pub fn load(s: &Stream, h: Handle, seed: i64, palette: &mut NamedPalette) -> Result<Self> {
        let mut rows = Vec::new();
        let mut total = 0i32;
        for row in s.elements(s.reference(h, "rows")) {
            let count = s.int(row, "occurrence", 0);
            if count < 0 {
                return Err("negative material occurrence".into());
            }
            total = total.checked_add(count).ok_or("material count overflow")?;

            rows.push(Row {
                material: palette.project_material(s, s.reference(row, "material"))?,
                count,
                scale: s.real(row, "scale", 1.) as f32,
            });
        }
        let mode = s.mixed_mode(h, rows.len());
        if mode == "SIMPLE" && rows.len() == 1 {
            return Ok(Self(Mode::Simple(rows[0].material)));
        }
        if rows.len() < 2 || total == 0 {
            return Err("invalid mixed material rows".into());
        }
        if mode == "BLOBS" {
            return Self::blobs(rows, total, seed, s.real(h, "scale", 1.) as f32);
        }
        if mode == "LAYERED" {
            rows.reverse();
        }
        let mut end = 0;
        let ends = rows
            .into_iter()
            .map(|row| {
                end += row.count;
                (end, row.material)
            })
            .collect();
        let pattern = Pattern {
            ends,
            height: total,
        };
        match mode {
            "NOISE" => {
                // One stream per MixedMaterial. Worker copies must not repeat
                // the same random pattern at every region boundary.
                let rng = s
                    .material_noise
                    .lock()
                    .map_err(|_| "material registry poisoned")?
                    .entry(h)
                    .or_insert_with(|| Arc::new(Mutex::new(Random::unseeded())))
                    .clone();
                Ok(Self(Mode::Noise(pattern, rng)))
            }
            "LAYERED" => {
                let repeat = s.int(h, "repeat", 0) != 0;
                let slopes = [s.real(h, "layerXSlope", 0.), s.real(h, "layerYSlope", 0.)];
                if !repeat && slopes != [0., 0.] {
                    return Err("non-repeating layers cannot have a slope".into());
                }
                let v = s.reference(h, "variation");
                let variation = if v != Handle::default() {
                    Some(Box::new(NoiseHeightMap::load(
                        s,
                        v,
                        seed.wrapping_add(LAYER_NOISE_OFFSET),
                    )?))
                } else {
                    None
                };
                Ok(Self(Mode::Layered {
                    pattern,
                    repeat,
                    slopes,
                    variation,
                }))
            }
            _ => Err(format!("unknown mixed material mode {mode}").into()),
        }
    }
    pub(crate) fn riverbed(seed: i64, blocks: [MaterialId; 4]) -> Self {
        let rows = blocks
            .into_iter()
            .zip([650, 200, 50, 100])
            .map(|(material, count)| Row {
                material,
                count,
                scale: 1.,
            })
            .collect();
        Self::blobs(rows, 1000, seed, 3.).expect("fixed riverbed scale")
    }
    fn blobs(mut rows: Vec<Row>, total: i32, seed: i64, scale_factor: f32) -> Result<Self> {
        rows.sort_by_key(|row| row.count);
        let background = rows.pop().unwrap().material;
        let mut blobs = Vec::new();
        let mut cumulative = 0.;
        for (i, row) in rows.into_iter().enumerate() {
            let permillage = row.count as f32 * 1000. / total as f32;
            cumulative += permillage * (1000. - cumulative) / 1000.;
            let scale = row.scale * scale_factor;
            if !scale.is_finite() || scale <= 0. {
                return Err("invalid blob scale".into());
            }
            blobs.push(Blob {
                material: row.material,
                noise: PerlinNoise::new(seed.wrapping_add(i as i64 + 1)),
                chance: level_for_promillage(cumulative),
                scale,
            });
        }
        Ok(Self(Mode::Blobs(blobs, background, seed)))
    }
    pub fn pattern_height(&self) -> Option<i32> {
        match &self.0 {
            Mode::Layered { pattern, .. } => Some(pattern.height),
            _ => None,
        }
    }
    /// A custom terrain slot is shared across dimensions. Only spatial
    /// patterns depend on the seed. NOISE consumes one continuous Random.
    pub(crate) fn sample_at_seed(&mut self, seed: i64, x: i32, y: i32, z: f32) -> MaterialId {
        match &mut self.0 {
            Mode::Blobs(blobs, _, current) if *current != seed => {
                for (i, blob) in blobs.iter_mut().enumerate() {
                    blob.noise = PerlinNoise::new(seed.wrapping_add(i as i64 + 1));
                }
                *current = seed;
            }
            Mode::Layered {
                variation: Some(v), ..
            } => {
                let key = seed.wrapping_add(LAYER_NOISE_OFFSET);
                if v.seed != key {
                    v.seed = key;
                    v.noise = PerlinNoise::new(key);
                }
            }
            _ => {}
        }
        self.sample(x, y, z)
    }
    pub fn sample(&mut self, x: i32, y: i32, mut z: f32) -> MaterialId {
        match &mut self.0 {
            Mode::Simple(id) => *id,
            Mode::Noise(pattern, rng) => pattern.at(rng
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .bounded(pattern.height)),
            Mode::Blobs(blobs, base, _) => {
                // MixedMaterial computes the first division in float, stores
                // it in double, then divides by the row scale in double.
                let [xx, yy, zz] = [x as f32, y as f32, z].map(|v| f64::from(v / 4.099f32));
                for blob in blobs {
                    let scale = f64::from(blob.scale);
                    if blob.noise.at_double(xx / scale, yy / scale, zz / scale) >= blob.chance {
                        return blob.material;
                    }
                }
                *base
            }
            Mode::Layered {
                pattern,
                repeat,
                slopes,
                variation,
            } => {
                if let Some(v) = variation {
                    z = (z as f64 + v.variation(x, y, z)) as f32;
                }
                if *repeat {
                    z = (z as f64 + slopes[0] * x as f64) as f32;
                    z = (z as f64 + slopes[1] * y as f64) as f32;
                }
                let i = crate::tile::round_height(z);
                pattern.at(if *repeat {
                    i.rem_euclid(pattern.height)
                } else {
                    i.clamp(0, pattern.height - 1)
                })
            }
        }
    }
}
