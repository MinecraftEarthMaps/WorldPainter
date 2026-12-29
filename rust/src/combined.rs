// SPDX-License-Identifier: GPL-3.0-or-later
//! CombinedLayer.apply and AbstractWorldExporter.setupDimensionForExport.
use crate::{
    anvil::Result,
    dimension::Dimension,
    object_stream::{Handle, Stream},
    random::Random,
    terrain::Terrain,
    tile::{DataSize, Layer, Tile, BIOME, SIZE},
    world_io::{layer, Layers, World2},
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
};

const CLASS: &str = "org.pepsoft.worldpainter.layers.CombinedLayer";
impl Stream {
    // Subclasses can declare their own version field. CustomLayer.readObject
    // always migrates biome, palette and export using the base class version.
    pub(crate) fn custom_layer_version(&self, h: Handle) -> i32 {
        self.int(h, "org.pepsoft.worldpainter.layers.CustomLayer#version", 0)
    }
    pub fn exports_custom_layer(&self, h: Handle) -> bool {
        self.custom_layer_version(h) < 3 || self.int(h, "export", 1) != 0
    }
    pub(crate) fn layer_id(&self, h: Handle) -> Result<&str> {
        self.string_field(h, "id")
            .or_else(|| self.string_field(h, "name"))
            .or_else(|| self.class_name(h))
            .ok_or_else(|| "missing layer identity".into())
    }
}

/// Children saved only in the CombinedLayer list still need a stable project ID.
pub(crate) fn register_children(s: &Stream, layers: &mut Layers) -> Result<()> {
    let mut stack: Vec<_> = layers.values().map(|&(_, h)| h).collect();
    while let Some(parent) = stack.pop() {
        if !s.exports_custom_layer(parent) {
            continue;
        }
        let children = match s.class_name(parent) {
            Some(CLASS) => s.list(s.reference(parent, "layers"))?,
            Some("org.pepsoft.worldpainter.layers.tunnel.TunnelLayer") => {
                let mut children = Vec::new();
                for roof in [false, true] {
                    children.extend(
                        crate::tunnel::decoration::settings(s, parent, roof)?
                            .into_iter()
                            .map(|(key, _)| key),
                    );
                }
                children
            }
            _ => continue,
        };
        for child in children {
            if !layers.contains_key(s.layer_id(child)?) {
                layer(s, child, layers)?;
                stack.push(child);
            }
        }
    }
    Ok(())
}

struct Combined {
    terrain: Option<Terrain>,
    biome: Option<u8>,
    children: Vec<(Layer, f32)>,
}
impl Combined {
    fn load(w: &World2, h: Handle) -> Result<Self> {
        let s = &w.stream;
        let mut factors = BTreeMap::new();
        for (k, v) in s.entries(s.reference(h, "factors"))? {
            factors.insert(s.layer_id(k)?, s.real(v, "value", f64::NAN) as f32);
        }
        let mut children = Vec::new();
        for child in s.list(s.reference(h, "layers"))? {
            let id = s.layer_id(child)?;
            let factor = *factors
                .get(id)
                .ok_or_else(|| format!("missing factor for {id}"))?;
            if !factor.is_finite() {
                return Err(format!("invalid factor for {id}").into());
            }
            children.push((
                w.layers.get(id).ok_or("unregistered child layer")?.0,
                factor,
            ));
        }
        let paint = s.int(h, "applyTerrainAndBiomeOnExport", 0) != 0;
        let terrain = if paint {
            s.string_field(h, "terrain")
                .map(|n| Terrain::from_enum_name(n).ok_or("unrecognised combined terrain"))
                .transpose()?
        } else {
            None
        };
        let biome = if paint && s.custom_layer_version(h) >= 1 {
            s.number(h, "biome").and_then(|v| v.try_into().ok())
        } else {
            None
        };
        Ok(Self {
            terrain,
            biome,
            children,
        })
    }
    fn apply(&self, source: Layer, tile: &mut Tile, rng: &mut Random) {
        if self.terrain.is_some() || self.biome.is_some() {
            for x in 0..SIZE {
                for y in 0..SIZE {
                    let strength = tile.value(source, x, y) as f32 / 15.;
                    if strength <= 0. {
                        continue;
                    }
                    if let Some(t) = self.terrain {
                        if strength >= 0.5 || rng.fraction() / 2. < strength as f64 {
                            tile.set_terrain(x, y, t.0);
                        }
                    }
                    if let Some(b) = self.biome {
                        if strength >= 0.5 || rng.fraction() / 2. < strength as f64 {
                            tile.set_value(BIOME, x, y, b);
                        }
                    }
                }
            }
        }
        for &(child, factor) in &self.children {
            for x in 0..SIZE {
                for y in 0..SIZE {
                    let intensity = tile.value(source, x, y) as f32;
                    let value = match child.size {
                        DataSize::Bit | DataSize::BitPerChunk => {
                            let strength = (intensity / 15. * factor).min(1.);
                            u8::from(strength > 0.95 || rng.fraction() < strength as f64)
                        }
                        DataSize::Nibble | DataSize::Byte => {
                            let max = if child.size == DataSize::Nibble {
                                15
                            } else {
                                255
                            };
                            ((intensity * factor).round() as u8).min(max)
                        }
                    };
                    if value > 0 {
                        tile.set_value(child, x, y, value);
                    }
                }
            }
        }
        tile.clear_layer(source);
    }
}
impl World2 {
    pub fn expanded_dimension<'a>(&self, source: &'a Dimension) -> Result<Cow<'a, Dimension>> {
        self.expand_selected(source, None)
    }

    pub(crate) fn expand_selected<'a>(
        &self,
        source: &'a Dimension,
        selection: Option<&HashSet<crate::export::Coordinates>>,
    ) -> Result<Cow<'a, Dimension>> {
        // setupDimensionForExport applies CombinedLayer only to the selected
        // tiles. Keep neighbouring terrain and masks intact for sampling.
        let definitions: BTreeMap<_, _> = self
            .layers
            .values()
            .copied()
            .filter(|&(_, h)| {
                self.stream.class_name(h) == Some(CLASS) && self.stream.exports_custom_layer(h)
            })
            .collect();
        if definitions.is_empty() {
            return Ok(Cow::Borrowed(source));
        }
        let positions: Vec<_> = match selection {
            Some(tiles) => tiles
                .iter()
                .copied()
                .filter(|&(x, y)| source.tile(x, y).is_some())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            None => source.tiles().map(|t| (t.x, t.y)).collect(),
        };
        let mut needed: BTreeSet<_> = positions
            .iter()
            .filter_map(|&(x, y)| source.tile(x, y))
            .flat_map(Tile::layers)
            .filter(|l| definitions.contains_key(l))
            .collect();
        let mut rules = BTreeMap::new();
        while let Some(key) = needed.pop_first() {
            if rules.contains_key(&key) {
                continue;
            }
            let rule = Combined::load(self, definitions[&key])?;
            needed.extend(
                rule.children
                    .iter()
                    .map(|&(l, _)| l)
                    .filter(|l| definitions.contains_key(l)),
            );
            rules.insert(key, rule);
        }
        if rules.is_empty() {
            return Ok(Cow::Borrowed(source));
        }
        // Process parents before shared children, allowing several parents to
        // contribute to the same child mask before it is expanded.
        let mut incoming: BTreeMap<_, usize> = rules.keys().map(|&key| (key, 0)).collect();
        for rule in rules.values() {
            for (key, _) in &rule.children {
                if let Some(n) = incoming.get_mut(key) {
                    *n += 1;
                }
            }
        }
        let mut ready: BTreeSet<_> = incoming
            .iter()
            .filter_map(|(&k, &n)| (n == 0).then_some(k))
            .collect();
        let mut result = Cow::Borrowed(source);
        let mut rng = Random::unseeded();
        while let Some(key) = ready.pop_first() {
            let rule = rules.remove(&key).unwrap();
            for &(x, y) in &positions {
                if result
                    .tile(x, y)
                    .is_some_and(|t| t.layers().any(|l| l == key))
                {
                    rule.apply(key, result.to_mut().ensure_tile(x, y), &mut rng);
                }
            }
            for (child, _) in rule.children {
                if let Some(n) = incoming.get_mut(&child) {
                    *n -= 1;
                    if *n == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
        if !rules.is_empty() {
            return Err("cyclic combined layer definitions".into());
        }
        Ok(result)
    }
}
