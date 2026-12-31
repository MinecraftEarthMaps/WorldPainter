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
        // CustomAnnotationLayer overrides isExport regardless of the base field.
        self.class_name(h) != Some("org.pepsoft.worldpainter.layers.CustomAnnotationLayer")
            && (self.custom_layer_version(h) < 3 || self.int(h, "export", 1) != 0)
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
    let roots = layers.values().map(|&(_, h)| h).collect();
    register_from(s, layers, roots)
}
pub(crate) fn register_from(s: &Stream, layers: &mut Layers, mut stack: Vec<Handle>) -> Result<()> {
    while let Some(parent) = stack.pop() {
        // An excluded tunnel can still be painted on a custom floor.
        let children = match s.class_name(parent) {
            Some(CLASS) => {
                let mut children = s.list(s.reference(parent, "layers"))?;
                // setLayers and setFactors are independent. Retain map keys
                // even when the script has removed a child from the list.
                children.extend(
                    s.entries(s.reference(parent, "factors"))?
                        .into_iter()
                        .map(|(k, _)| k),
                );
                children
            }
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

/// CombinedLayer.apply inhibits events separately for each painted tile.
/// A listener sees at most one terrain and one layer event on release.
#[derive(Default)]
pub struct CombinedChanges {
    pub added: Vec<Layer>,
    pub terrain_tiles: usize,
    pub biome_tiles: usize,
    pub layer_tiles: usize,
    pub failure: Option<String>,
}

struct Combined {
    missing_factor: Option<String>,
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
        let mut missing_factor = None;
        for child in s.list(s.reference(h, "layers"))? {
            let id = s.layer_id(child)?;
            let Some(&factor) = factors.get(id) else {
                // Java unboxes this Float after painting the terrain, biome
                // and all preceding children. Keep those writes on failure.
                missing_factor = Some(format!("NullPointerException: missing factor for {id}"));
                break;
            };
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
            missing_factor,
            terrain,
            biome,
            children,
        })
    }
    // Only request mutable access after seeing paint on the tile. In
    // particular, a read-only export may still be borrowing its dimension.
    fn apply_dimension(
        &self,
        key: Layer,
        dimension: &mut impl PaintTarget,
        positions: &[(i32, i32)],
        rng: &mut Random,
        hash: impl Fn(&Layer) -> usize,
    ) -> CombinedChanges {
        let mut changes = CombinedChanges::default();
        let mut added = Vec::new();
        for &(x, y) in positions {
            if !dimension
                .view()
                .tile(x, y)
                .is_some_and(|t| t.layers().any(|l| l == key))
            {
                continue;
            }
            let mut painted =
                self.apply(key, dimension.edit().ensure_tile(x, y), rng, &mut changes);
            let mask = capacity(painted.len()) - 1;
            painted.sort_by_key(|l| hash(l) & mask);
            for child in painted {
                if !added.contains(&child) {
                    added.push(child);
                }
            }
            if changes.failure.is_some() {
                break;
            }
        }
        let mask = capacity(added.len()) - 1;
        added.sort_by_key(|l| hash(l) & mask);
        changes.added = added;
        changes
    }
    fn apply(
        &self,
        source: Layer,
        tile: &mut Tile,
        rng: &mut Random,
        changes: &mut CombinedChanges,
    ) -> Vec<Layer> {
        let mut added = Vec::new();
        let mut terrain = false;
        let mut biome = false;
        let mut layer = false;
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
                            terrain = true;
                        }
                    }
                    if let Some(b) = self.biome {
                        if strength >= 0.5 || rng.fraction() / 2. < strength as f64 {
                            biome |= tile.write_layer_value(BIOME, x, y, b);
                        }
                    }
                }
            }
        }
        for &(child, factor) in &self.children {
            let mut painted = false;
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
                        layer |= tile.write_layer_value(child, x, y, value);
                        painted = true;
                    }
                }
            }
            if painted && !added.contains(&child) {
                added.push(child);
            }
        }
        if let Some(error) = &self.missing_factor {
            changes.failure = Some(error.clone());
        } else {
            tile.clear_layer(source);
            layer = true;
        }
        changes.terrain_tiles += usize::from(terrain);
        changes.biome_tiles += usize::from(biome);
        changes.layer_tiles += usize::from(layer || biome);
        added
    }
}

// Layer.hashCode is String.hashCode on the saved ID. HashMap spreads its
// upper bits into the lower half before selecting the iteration bucket.
fn layer_hash(id: &str) -> usize {
    let hash = crate::object_stream::string_hash(id);
    (hash ^ (hash >> 16)) as usize
}

fn capacity(n: usize) -> usize {
    (n * 4).div_ceil(3).max(16).next_power_of_two()
}

impl World2 {
    // AbstractWorldExporter.getExportersForRegion includes an extra ring of
    // tiles. Outside the selection the combined paint is still intact. Only
    // expand its list of exporters, without applying factors to those tiles.
    pub(crate) fn prepare_region_layers(
        &self,
        dimension: &mut Cow<'_, Dimension>,
        selection: &HashSet<crate::export::Coordinates>,
    ) -> Result<()> {
        if !self.layers.values().any(|&(_, h)| {
            self.stream.class_name(h) == Some(CLASS) && self.stream.exports_custom_layer(h)
        }) {
            return Ok(());
        }
        let regions: BTreeSet<_> = selection.iter().map(|&(x, y)| (x >> 2, y >> 2)).collect();
        let present: BTreeSet<_> = regions
            .into_iter()
            .flat_map(|pos| dimension.region_layers(pos).into_keys())
            .collect();
        let mut members = BTreeMap::new();
        for &(parent, handle) in self.layers.values() {
            if self.stream.class_name(handle) != Some(CLASS)
                || !self.stream.exports_custom_layer(handle)
                || !present.contains(&parent)
            {
                continue;
            }
            let mut pending = vec![handle];
            let mut visited = BTreeSet::new();
            let mut children = BTreeSet::new();
            while let Some(h) = pending.pop() {
                let key = self
                    .layers
                    .get(self.stream.layer_id(h)?)
                    .ok_or("unregistered combined layer member")?
                    .0;
                if !visited.insert(key) {
                    continue;
                }
                if self.stream.class_name(h) == Some(CLASS) {
                    if self.stream.exports_custom_layer(h) {
                        pending.extend(self.stream.list(self.stream.reference(h, "layers"))?);
                    }
                } else {
                    children.insert(key);
                }
            }
            members.insert(parent, children.into_iter().collect());
        }
        if !members.is_empty() {
            dimension.to_mut().combined_members = std::sync::Arc::new(members);
        }
        Ok(())
    }

    pub fn expanded_dimension<'a>(&self, source: &'a Dimension) -> Result<Cow<'a, Dimension>> {
        self.expand_selected(source, None)
    }

    pub(crate) fn expand_selected<'a>(
        &self,
        source: &'a Dimension,
        selection: Option<&crate::export::TileSelection>,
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
        let positions = if let Some(tiles) = selection {
            tiles
                .order
                .iter()
                .copied()
                .filter(|&(x, y)| source.tile(x, y).is_some())
                .collect()
        } else {
            source.ordered_tiles()
        };
        // Tile.getLayers sorts by Layer.compareTo before adding the keys
        // to the dimension HashSet. Preserve insertion order within a bucket.
        let mut active = Vec::new();
        let mut seen = BTreeSet::new();
        let mut orders = BTreeMap::new();
        let mut hashes = BTreeMap::new();
        for (id, &(key, h)) in &self.layers {
            hashes.insert(key, layer_hash(id));
            if definitions.contains_key(&key) {
                orders.insert(
                    key,
                    crate::layer_order::LayerOrder::load(&self.stream, h, 55),
                );
            }
        }
        for &(x, y) in &positions {
            let tile = source.tile(x, y).unwrap();
            let mut combined = Vec::new();
            for layer in tile.layers() {
                if seen.insert(layer) {
                    if definitions.contains_key(&layer) {
                        combined.push(layer);
                    } else {
                        active.push(layer);
                    }
                }
            }
            combined.sort_by(|a, b| orders[a].view().compare(orders[b].view()));
            active.extend(combined);
        }
        for &layer in &source.minimum_layers {
            if seen.insert(layer) {
                active.push(layer);
            }
        }
        let hash = |key: &Layer| hashes.get(key).copied().unwrap_or(0);
        let mut buckets = capacity(active.len());
        let mut result = Cow::Borrowed(source);
        let mut rng = Random::unseeded();
        let mut rules = BTreeMap::new();
        // AbstractWorldExporter.setupDimensionForExport iterates a fresh
        // HashSet copy each round. A child already applied earlier in this
        // snapshot can be painted again and must run in the next round.
        for _ in 0..=definitions.len() {
            let mut snapshot: Vec<_> = active
                .iter()
                .copied()
                .filter(|key| definitions.contains_key(key))
                .collect();
            if snapshot.is_empty() {
                return Ok(result);
            }
            // JDK 17 HashSet(Collection) sizes the copy from *all* layers,
            // including non-combined ones, with a 0.75 load factor.
            let copy = (active.len() * 4 / 3 + 1).max(16).next_power_of_two();
            snapshot.sort_by_key(|key| (hash(key) & (copy - 1), hash(key) & (buckets - 1)));
            for key in snapshot {
                let rule = match rules.entry(key) {
                    std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(Combined::load(self, definitions[&key])?)
                    }
                };
                let changes = rule.apply_dimension(key, &mut result, &positions, &mut rng, &hash);
                if let Some(error) = changes.failure {
                    return Err(error.into());
                }
                let added = changes.added;
                active.retain(|l| *l != key);
                seen.remove(&key);
                for child in added {
                    if seen.insert(child) {
                        active.push(child);
                    }
                }
                buckets = buckets.max(capacity(active.len()));
            }
        }
        Err("cyclic combined layer definitions".into())
    }
}

// Unlike setupDimensionForExport, CombinedLayer.apply edits the actual tiles
// and leaves any nested combined layers for a subsequent explicit application.
impl World2 {
    pub fn apply_combined(
        &mut self,
        anchor: &crate::world_io::Anchor,
        key: Layer,
        selection: Option<Vec<(i32, i32)>>,
    ) -> Result<Vec<Layer>> {
        self.apply_combined_to(anchor, key, selection, None)
    }

    pub fn apply_combined_to(
        &mut self,
        anchor: &crate::world_io::Anchor,
        key: Layer,
        selection: Option<Vec<(i32, i32)>>,
        detached: Option<&mut Dimension>,
    ) -> Result<Vec<Layer>> {
        let changes = self.script_apply_combined(anchor, key, selection, detached)?;
        if let Some(error) = changes.failure {
            return Err(error.into());
        }
        Ok(changes.added)
    }

    pub fn script_apply_combined(
        &mut self,
        anchor: &crate::world_io::Anchor,
        key: Layer,
        selection: Option<Vec<(i32, i32)>>,
        detached: Option<&mut Dimension>,
    ) -> Result<CombinedChanges> {
        let h = self.script_layer_handle(key);
        if self.stream.class_name(h) != Some(CLASS) {
            return Err("expected CombinedLayer".into());
        }
        let d = match detached.as_deref() {
            Some(d) => d,
            None => {
                &self
                    .dimensions
                    .get(anchor)
                    .ok_or("missing dimension")?
                    .dimension
            }
        };
        let positions = selection.unwrap_or_else(|| d.ordered_tiles());
        if !positions
            .iter()
            .any(|&(x, y)| d.tile(x, y).is_some_and(|t| t.layers().any(|l| l == key)))
        {
            return Ok(CombinedChanges::default());
        }
        let rule = Combined::load(self, h)?;
        let hashes = self
            .layers
            .iter()
            .map(|(id, &(l, _))| (l, layer_hash(id)))
            .collect::<BTreeMap<_, _>>();
        let d = match detached {
            Some(d) => d,
            None => {
                &mut self
                    .dimensions
                    .get_mut(anchor)
                    .ok_or("missing dimension")?
                    .dimension
            }
        };
        // Splitting at listener boundaries must not restart the random stream.
        thread_local! {
            static RANDOM: std::cell::RefCell<Random> = std::cell::RefCell::new(Random::unseeded());
        }
        Ok(RANDOM
            .with_borrow_mut(|rng| rule.apply_dimension(key, d, &positions, rng, |k| hashes[k])))
    }
}

trait PaintTarget {
    fn view(&self) -> &Dimension;
    fn edit(&mut self) -> &mut Dimension;
}
impl PaintTarget for Dimension {
    fn view(&self) -> &Dimension {
        self
    }
    fn edit(&mut self) -> &mut Dimension {
        self
    }
}
impl PaintTarget for Cow<'_, Dimension> {
    fn view(&self) -> &Dimension {
        self.as_ref()
    }
    fn edit(&mut self) -> &mut Dimension {
        self.to_mut()
    }
}
