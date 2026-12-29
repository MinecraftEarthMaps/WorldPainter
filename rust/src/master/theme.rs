// SPDX-License-Identifier: GPL-3.0-or-later
//! HeightMapTileFactory and SimpleTheme defaults for new and scaled tiles.
use super::*;
use crate::{object_stream::Node, random::Random, terrain::Terrain, tile::DataSize};

pub(crate) enum Theme {
    Simple(Simple),
    Fancy(Box<fancy::Fancy>),
}
pub(crate) struct Simple {
    min: i32,
    water: i32,
    beaches: bool,
    noise: Option<PerlinNoise>,
    terrain: Vec<Terrain>,
    levels: Vec<(Layer, Vec<u8>)>,
}

impl Theme {
    /// SimpleTheme.createDefault used by TileFactoryFactory.createNoiseTileFactory.
    pub(crate) fn imported(seed: i64, min: i32, max: i32, water: i32) -> Self {
        let factor = max.min(320) as f32 / 128.;
        let line = |n: f32| water.saturating_add((n * factor) as i32);
        let terrain = (min..max)
            .map(|z| {
                if z > line(80.) {
                    Terrain::DEEP_SNOW
                } else if z > line(48.) {
                    Terrain::STONE_MIX
                } else if z > line(32.) {
                    Terrain::PERMADIRT
                } else {
                    Terrain::GRASS
                }
            })
            .collect();
        let frost = line(64.);
        let start = (frost - 2).max(min);
        let full = if frost > min { frost + 2 } else { min };
        let levels = (min..max)
            .map(|z| {
                if z < start {
                    0
                } else if z < full {
                    (15 - (full - z) * 15 / (full - start + 1)) as u8
                } else {
                    15
                }
            })
            .collect();
        Self::Simple(Simple {
            min,
            water,
            beaches: true,
            noise: Some(PerlinNoise::new(seed)),
            terrain,
            levels: vec![(crate::tile::FROST, levels)],
        })
    }

    pub fn load(
        w: &World2,
        h: Handle,
        factory: Handle,
        reseed: Option<i64>,
        d: &Dimension,
        pending: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let s = &w.stream;
        if s.class_name(h).is_some_and(|name| {
            name.ends_with(".FancyTheme") || name.ends_with(".FancyPostGenerationTheme")
        }) {
            return Ok(Self::Fancy(Box::new(fancy::Fancy::load(
                w, h, factory, reseed,
            )?)));
        }
        let seed = reseed
            .or_else(|| s.number(h, "seed"))
            .or_else(|| s.number(factory, "seed"))
            .unwrap_or(0);
        let (min, max) = d.build_limits();
        let n = (max - min) as usize;
        let mut terrain = s
            .elements(s.reference(h, "terrainRangesTable"))
            .map(|v| {
                s.text(v)
                    .and_then(Terrain::from_enum_name)
                    .unwrap_or(Terrain::BARE_GRASS)
            })
            .collect::<Vec<_>>();
        let legacy = s.instance_of(h, HEIGHT_MAP_FACTORY);
        // SimpleTheme.readObject repairs null terrain bands with BARE_GRASS
        // and rebuilds the whole table, even if its saved length is correct.
        let ranges = s.entries(s.reference(h, "terrainRanges"))?;
        let repair = ranges
            .iter()
            .any(|&(_, terrain)| terrain == Handle::default());
        if terrain.len() != n || legacy || repair {
            let ranges = ranges
                .into_iter()
                .map(|(k, v)| {
                    (
                        s.int(k, "value", min - 1),
                        s.text(v)
                            .and_then(Terrain::from_enum_name)
                            .unwrap_or(Terrain::BARE_GRASS),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if ranges.is_empty() && !terrain.is_empty() {
                let old_min = s.int(h, "minHeight", min);
                terrain = (min..max)
                    .map(|z| {
                        terrain[(z.saturating_sub(old_min).max(0) as usize).min(terrain.len() - 1)]
                    })
                    .collect();
            } else if ranges.is_empty() {
                pending.insert("missing tile factory terrain theme uses bare grass".into());
                terrain = vec![Terrain::BARE_GRASS; n];
            } else {
                let first = *ranges.first_key_value().unwrap().1;
                terrain = (min..max)
                    .map(|z| ranges.range(..z).next_back().map_or(first, |(_, v)| *v))
                    .collect();
            }
        }
        let mut levels = Vec::new();
        let discrete = s.entries(s.reference(h, "discreteValues"))?;
        let mut occurrences = BTreeMap::<Layer, usize>::new();
        for (filter, key) in s.entries(s.reference(h, "layerMap"))? {
            let &(layer, _) = w
                .layers
                .get(s.layer_id(key)?)
                .ok_or("unregistered tile factory theme layer")?;
            // initCaches appends one row per filter, including the filters
            // we can evaluate ourselves. Track the corresponding occurrence
            // when recovering levels for a filter supplied by a plugin.
            let occurrence = occurrences.entry(layer).or_default();
            let row = *occurrence;
            *occurrence += 1;
            // SimpleTheme.readObject rebuilds these levels per filter. Multiple
            // height bands can target the same layer, so a lookup by layer
            // alone can silently reuse the wrong band's values.
            let discrete = discrete
                .iter()
                .find(|&&(k, _)| k == key || s.layer_id(k).ok() == s.layer_id(key).ok())
                .map(|&(_, v)| s.int(v, "value", 0) as u8);
            // The floor dialogs store Filter.EVERYWHERE as a serialized
            // lambda. Recognise only Filter's own identity implementation.
            let everywhere = s.is_everywhere_filter(filter);
            let values = if everywhere {
                vec![discrete.unwrap_or(15); n]
            } else if s
                .class_name(filter)
                .is_some_and(|c| c.ends_with(".HeightFilter"))
            {
                let start = s.int(filter, "start", min);
                let full_start = s.int(filter, "fullStart", start);
                let end = s.int(filter, "end", max - 1);
                let full_end = s.int(filter, "fullEnd", end);
                (min..max)
                    .map(|z| {
                        let strength = if z < start || z > end {
                            0
                        } else if z < full_start {
                            15 - (full_start - z) * 15 / (full_start - start + 1)
                        } else if z <= full_end {
                            15
                        } else {
                            15 - (z - full_end) * 15 / (end - full_end + 1)
                        };
                        discrete.map_or(strength as u8, |v| {
                            if strength > 0 {
                                v
                            } else {
                                layer.default
                            }
                        })
                    })
                    .collect()
            } else {
                let mut table = None;
                for (names, values) in [
                    ("layerCache", "layerLevelCache"),
                    ("bitLayerCache", "bitLayerLevelCache"),
                ] {
                    if let Some((i, _)) = s
                        .elements(s.reference(h, names))
                        .enumerate()
                        .filter(|&(_, v)| v == key || s.layer_id(v).ok() == s.layer_id(key).ok())
                        .nth(row)
                    {
                        if let Some(Node::PrimitiveArray(b'I', bytes, _)) =
                            s.elements(s.reference(h, values)).nth(i).map(|v| s.node(v))
                        {
                            if bytes.len() == n * 4 {
                                table =
                                    Some(bytes.chunks_exact(4).map(|b| b[3]).collect::<Vec<_>>());
                            }
                        }
                    }
                }
                if let Some(values) = table {
                    levels.push((layer, values));
                    continue;
                }
                pending.insert(format!(
                    "uncached tile factory theme filter {:?}",
                    s.class_name(filter)
                ));
                continue;
            };
            levels.push((layer, values));
        }
        // SimpleTheme applies layerCache first, followed by bitLayerCache.
        // Retain filter order within each cache, including repeated layers.
        levels.sort_by_key(|(l, _)| matches!(l.size, DataSize::Bit | DataSize::BitPerChunk));
        Ok(Self::Simple(Simple {
            min,
            terrain,
            levels,
            water: s.int(h, "waterHeight", 62),
            beaches: if legacy {
                s.int(
                    h,
                    "org.pepsoft.worldpainter.HeightMapTileFactory#beaches",
                    0,
                ) != 0
            } else {
                s.int(h, "beaches", 0) != 0
            },
            noise: (s.int(h, "randomise", 0) != 0).then(|| PerlinNoise::new(seed)),
        }))
    }
    // HeightMapImporter starts with HeightMapTileFactory.createTile. The
    // importer replaces terrain, water and height on every column but keeps
    // layers outside the image and the allocation state of layers inside it.
    pub(crate) fn needs_import_pass(&self) -> bool {
        let Self::Simple(theme) = self else {
            return true;
        };
        // FastPerlin's 2D gradient dot products are bounded by two and
        // scaled by 0.5. Allow a block of slack for float rounding in the
        // factory's 58 + (noise + 0.5) * 20. Most default themes place
        // frost above this entire interval, so no initial layer can be set.
        let max = theme.min + theme.terrain.len() as i32 - 1;
        let at = |z: i32| (z.clamp(theme.min, max) - theme.min) as usize;
        theme
            .levels
            .iter()
            .any(|(layer, values)| values[at(47)..=at(89)].iter().any(|&v| v != layer.default))
    }

    pub(crate) fn initialise_import_tile(
        &self,
        t: &mut Tile,
        noise: &PerlinNoise,
        min: i32,
        max: i32,
    ) {
        let scale = f64::from(65.537f32);
        for u in 0..crate::tile::SIZE {
            let x = f64::from(t.x * 128 + u as i32) / scale;
            for v in 0..crate::tile::SIZE {
                let y = f64::from(t.y * 128 + v as i32) / scale;
                let value = noise.at_2d_double(x, y);
                let z = (58.0 + (f64::from(value) + 0.5) * 20.0) as f32;
                t.set_height(u, v, z.clamp(min as f32, (max - 1) as f32));
                match self {
                    Self::Simple(theme) => {
                        theme.apply_layers(t, u, v, t.int_height(u, v).clamp(min, max - 1))
                    }
                    Self::Fancy(theme) => theme.apply(t, u, v),
                }
            }
        }
    }

    pub fn contains(&self, l: Layer) -> bool {
        match self {
            Self::Simple(theme) => theme.levels.iter().any(|(key, _)| *key == l),
            Self::Fancy(theme) => theme.contains(l),
        }
    }
    pub(super) fn water_height(&self) -> i32 {
        match self {
            Self::Simple(s) => s.water,
            Self::Fancy(f) => f.water,
        }
    }
    pub fn apply(&self, t: &mut Tile, u: usize, v: usize) {
        match self {
            Self::Simple(theme) => theme.apply(t, u, v),
            Self::Fancy(theme) => theme.apply(t, u, v),
        }
    }
}
// SimpleTheme.random is static. Only fractional bit strengths draw from it,
// including when the scaled dimension regenerates an evicted tile.
static BIT_RANDOM: std::sync::LazyLock<Mutex<Random>> =
    std::sync::LazyLock::new(|| Mutex::new(Random::unseeded()));

pub(crate) fn sample_bit(level: u8) -> bool {
    match level {
        0 => false,
        15 => true,
        _ => {
            BIT_RANDOM
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .bounded(15)
                < i32::from(level)
        }
    }
}

impl Simple {
    // A fractional bit strength consumes SimpleTheme's shared random
    // stream. Defer the entire column (including repeated layer writes)
    // so draws can be replayed in importer order. Chunk bits also share
    // storage across columns and need the serial path.
    pub(crate) fn deferred_heights(&self) -> Option<Vec<bool>> {
        let mut pending = vec![false; self.terrain.len()];
        for (layer, values) in &self.levels {
            match layer.size {
                DataSize::BitPerChunk => return None,
                DataSize::Bit => {
                    for (flag, &value) in pending.iter_mut().zip(values) {
                        *flag |= value != 0 && value != 15;
                    }
                }
                _ => {}
            }
        }
        Some(pending)
    }

    pub(crate) fn apply_import_column(
        &self,
        tile: &mut Tile,
        u: usize,
        v: usize,
        deferred: &[bool],
        pending: &mut Vec<u16>,
    ) {
        let (z, terrain) = self.column(tile, u, v);
        tile.set_terrain(u, v, terrain.0);
        if deferred[(z - self.min) as usize] {
            pending.push((u * 128 + v) as u16);
        } else {
            self.apply_layers(tile, u, v, z);
        }
    }

    pub(crate) fn finish_import(&self, tile: &mut Tile, pending: Vec<u16>) {
        for index in pending {
            let (u, v) = (usize::from(index) / 128, usize::from(index) % 128);
            let z = tile
                .int_height(u, v)
                .clamp(self.min, self.min + self.terrain.len() as i32 - 1);
            self.apply_layers(tile, u, v, z);
        }
    }

    fn apply(&self, t: &mut Tile, u: usize, v: usize) {
        let (z, terrain) = self.column(t, u, v);
        t.set_terrain(u, v, terrain.0);
        self.apply_layers(t, u, v, z);
    }

    pub(crate) fn column(&self, t: &Tile, u: usize, v: usize) -> (i32, Terrain) {
        let max = self.min + self.terrain.len() as i32 - 1;
        let z = t.int_height(u, v).clamp(self.min, max);
        let terrain = if self.beaches && (self.water - 2..=self.water + 1).contains(&z) {
            Terrain::BEACHES
        } else {
            let mut a = z;
            if let Some(noise) = &self.noise {
                for scale in [16.411, 4.099] {
                    a = (a as f32 + noise.scaled(u as i32, v as i32, a, scale, scale) * 5.) as i32;
                }
            }
            self.terrain[(a.clamp(self.min, max) - self.min) as usize]
        };
        (z, terrain)
    }

    fn apply_layers(&self, t: &mut Tile, u: usize, v: usize, z: i32) {
        self.visit_layers(z, false, |l, value| {
            if t.value(l, u, v) != value {
                t.set_value(l, u, v, value);
            }
        });
    }

    pub(crate) fn visit_layers(&self, z: i32, defer_bits: bool, mut write: impl FnMut(Layer, u8)) {
        for (l, values) in &self.levels {
            let level = values[(z - self.min) as usize];
            let value = match l.size {
                DataSize::Bit | DataSize::BitPerChunk => {
                    if defer_bits {
                        level
                    } else {
                        u8::from(sample_bit(level))
                    }
                }
                DataSize::Nibble => level.min(15),
                DataSize::Byte => level,
            };
            write(*l, value);
        }
    }
}
