// SPDX-License-Identifier: GPL-3.0-or-later
//! A Tile is a script object in its own right. Until Dimension.addTile,
//! reuse the normal cell and layer operations on an isolated one-tile grid.
use super::*;
use worldpainter::dimension::{Dimension, Realm};

#[derive(Default)]
pub(super) struct Detached {
    registry: Option<usize>,
    next: usize,
    slots: std::collections::HashMap<usize, (usize, Dimension)>,
}
impl Detached {
    fn store(&mut self, wi: usize, d: Dimension) -> Value {
        // A delayed QuickJS finalizer must never release a newer tile.
        let slot = self.next;
        self.next += 1;
        self.slots.insert(slot, (wi, d));
        json!(slot)
    }
    pub(super) fn store_tile(&mut self, wi: usize, tile: worldpainter::tile::Tile) -> Value {
        let (min, max) = tile.build_limits();
        let (x, y) = (tile.x, tile.y);
        let mut d = Dimension::new(Realm::Normal, 0, min, max);
        d.insert_tile(tile);
        json!([self.store(wi, d), x, y])
    }
    pub(super) fn release(&mut self, i: usize) {
        self.slots.remove(&i);
    }
    pub(super) fn get(&mut self, i: usize, wi: usize) -> Result<&mut Dimension> {
        self.slots
            .get_mut(&i)
            .filter(|(owner, _)| *owner == wi)
            .map(|(_, d)| d)
            .ok_or_else(|| "unknown detached tile".into())
    }
}
impl Host {
    pub(super) fn tile_registry(&mut self) -> Result<Value> {
        if let Some(wi) = self.detached.registry {
            return Ok(json!(wi));
        }
        let wi = self.worlds.len();
        self.worlds
            .push(World2::prepare_height_import(String::new(), None)?);
        self.detached.registry = Some(wi);
        Ok(json!(wi))
    }

    pub(super) fn new_tile(&mut self, a: &Value) -> Result<Value> {
        let wi = index(&a[1])?;
        self.worlds.get(wi).ok_or("unknown layer registry")?;
        let [x, y, min, max]: [i32; 4] = serde_json::from_value(a[2].clone())?;
        if !(1..=65536).contains(&(i64::from(max) - i64::from(min))) {
            return Err("invalid tile height range".into());
        }
        let mut d = Dimension::new(Realm::Normal, 0, min, max);
        let t = d.ensure_tile(x, y);
        if !a[3].is_null() {
            let map = self.height_maps.get(index(&a[3])?)?;
            let (_, theme) = self
                .compiled_themes
                .get(index(&a[4])?)
                .and_then(Option::as_ref)
                .filter(|(owner, _)| *owner == wi)
                .ok_or("unknown compiled theme")?;
            let water: i32 = serde_json::from_value(a[5].clone())?;
            let lava = a[6].as_bool().ok_or("expected lava flag")?;
            worldpainter::world_io::scaling::Factory {
                min,
                max,
                water,
                lava,
                map,
                theme,
            }
            .fill(t);
        }
        Ok(self.detached.store(wi, d))
    }

    pub(super) fn move_tile(
        &mut self,
        wi: usize,
        anchor: Anchor,
        method: &str,
        a: &Value,
    ) -> Result<Value> {
        let x: i32 = serde_json::from_value(a[4].clone())?;
        let y: i32 = serde_json::from_value(a[5].clone())?;
        let d = &mut self
            .worlds
            .get_mut(wi)
            .ok_or("unknown world")?
            .dimensions
            .get_mut(&anchor)
            .ok_or("unknown dimension")?
            .dimension;
        if method == "removeTile" {
            let tile = d.remove_tile(x, y).ok_or("Tile not set")?;
            if a[6] != true {
                return Ok(Value::Null);
            }
            let (min, max) = tile.build_limits();
            let mut detached = Dimension::new(Realm::Normal, 0, min, max);
            detached.insert_tile(tile);
            return Ok(self.detached.store(wi, detached));
        }
        let id = index(&a[6])?;
        let owner = index(&a[7])?;
        let tile = self
            .detached
            .get(id, owner)?
            .tile(x, y)
            .ok_or("missing tile")?;
        if tile.build_limits().1 != d.build_limits().1 {
            return Err(format!(
                "Tile has different max height ({}) than dimension ({})",
                tile.build_limits().1,
                d.build_limits().1
            )
            .into());
        }
        if d.tile(x, y).is_some() {
            return Err("Tile already set".into());
        }
        let mut mapping = std::collections::BTreeMap::new();
        if owner != wi {
            let keys: Vec<_> = tile.layers().collect();
            for key in keys {
                let asset =
                    super::super::assets::LayerAsset::reference(&mut self.layers, owner, key);
                let bound = self.bind_layer(wi, asset)?;
                if bound.size != key.size {
                    return Err("incompatible layer data size".into());
                }
                mapping.insert(key, bound);
            }
            let [source, dest] = self
                .worlds
                .get_disjoint_mut([owner, wi])
                .map_err(|_| "missing tile world")?;
            dest.import_tile_seeds(source, self.detached.get(id, owner)?.ensure_tile(x, y))?;
        }
        let mut tile = self
            .detached
            .get(id, owner)?
            .remove_tile(x, y)
            .ok_or("missing tile")?;
        if !mapping.is_empty() {
            tile.remap_layers(&mapping);
        }
        self.worlds[wi]
            .dimensions
            .get_mut(&anchor)
            .ok_or("unknown dimension")?
            .dimension
            .insert_tile(tile);
        self.detached.release(id);
        Ok(Value::Null)
    }
}

#[derive(serde::Deserialize)]
struct ImportTile {
    map: usize,
    position: [i32; 2],
    limits: [i32; 2],
    image: [f64; 2],
    levels: [i32; 2],
    water: i32,
    scaled: bool,
    seed: String,
    void: Option<f64>,
    // A new detached tile with no observers can be painted in place.
    target: Option<(usize, usize, Option<usize>)>,
}

impl Host {
    pub(super) fn import_tile(&mut self, request: Value) -> Result<Value> {
        use worldpainter::{terrain::Terrain, tile::VOID, world_io::import::HeightMapping};
        let options: ImportTile = serde_json::from_value(request)?;
        let [tx, ty] = options.position;
        let map = self.height_maps.get(options.map)?;
        let [x0, y0, w, h] = map.extent().ok_or("Height map must have an extent")?;
        if options.limits[0] >= options.limits[1] {
            return Err("invalid import limits".into());
        }
        let mapping = HeightMapping::new(
            options.limits,
            options.image,
            options.levels,
            options.water,
            options.scaled,
            options.seed.parse()?,
        );
        let mut target = if let Some((wi, slot, compiled)) = options.target {
            let (tile, _, _) = self
                .detached
                .get(slot, wi)?
                .at_mut(tx << 7, ty << 7)
                .ok_or("unknown import tile")?;
            let theme = compiled
                .map(|id| {
                    self.compiled_themes
                        .get(id)
                        .and_then(Option::as_ref)
                        .filter(|(owner, _)| *owner == wi)
                        .map(|(_, theme)| theme)
                        .ok_or("unknown compiled theme")
                })
                .transpose()?;
            Some((tile, theme))
        } else {
            None
        };
        let mut heights = Vec::new();
        let mut voids = Vec::new();
        for u in 0..128 {
            let x = (tx << 7) | u as i32;
            for v in 0..128 {
                let y = (ty << 7) | v as i32;
                let inside =
                    (0..w).contains(&x.wrapping_sub(x0)) && (0..h).contains(&y.wrapping_sub(y0));
                let (height, void) = if inside {
                    let level = map.sample(x, y);
                    (
                        mapping.height(level),
                        options.void.is_some_and(|limit| level <= limit),
                    )
                } else {
                    (mapping.edge(x, y), options.void.is_some())
                };
                if let Some((tile, theme)) = &mut target {
                    tile.set_height(u, v, height);
                    if !inside {
                        tile.set_terrain(u, v, Terrain::BEACHES.0);
                    }
                    tile.set_water_level(u, v, options.water);
                    if void {
                        tile.set_value(VOID, u, v, 1);
                    }
                    if inside {
                        if let Some(theme) = theme {
                            theme.apply(tile, u, v);
                        }
                    }
                } else {
                    // Existing tiles go through the binding's setters for
                    // change tracking, inhibited events and undo snapshots.
                    heights.push(height);
                    if void {
                        voids.push(u * 128 + v);
                    }
                }
            }
        }
        if target.is_some() {
            Ok(Value::Null)
        } else {
            Ok(json!([heights, voids]))
        }
    }
}

#[derive(serde::Deserialize)]
struct ScaleRequest {
    owner: usize,
    dimension: Option<Value>,
    tiles: Vec<(i32, i32, usize, Value)>,
    layers: Vec<(usize, bool)>,
    scale: f32,
    limits: [i32; 2],
    original: usize,
    mapped: usize,
    theme: usize,
    water: i32,
    lava: bool,
    position: [i32; 2],
    create: bool,
    layer: Option<usize>,
}
impl Host {
    pub(super) fn scale_tile(&mut self, request: &Value) -> Result<Value> {
        use std::collections::BTreeMap;
        use worldpainter::world_io::scaling::{Factory, ScalingHelper};
        let a: ScaleRequest = serde::Deserialize::deserialize(request)?;
        let [min, max] = a.limits;
        if !(1..=65536).contains(&(i64::from(max) - i64::from(min)))
            || !a.scale.is_finite()
            || a.scale <= 0.
        {
            return Err("invalid scale or height range".into());
        }
        let wi = a.owner;
        self.worlds.get(wi).ok_or("unknown scaling registry")?;
        let mut discrete = Vec::new();
        let mut smooth = Vec::new();
        let mut keys = Vec::new();
        for (id, is_discrete) in a.layers {
            let key = self.bind_layer(wi, id)?;
            keys.push((id, key));
            if is_discrete {
                discrete.push(key);
            } else {
                smooth.push(key);
            }
        }
        let layer = a.layer.map(|id| self.bind_layer(wi, id)).transpose()?;
        let source = if let Some(route) = a.dimension {
            let anchor = serde::Deserialize::deserialize(&route)?;
            let d = if let Some(slot) = route.get("loose") {
                super::dimensions::lookup(&self.loose, index(slot)?, wi, &anchor)?
            } else {
                &self.worlds[wi]
                    .dimensions
                    .get(&anchor)
                    .ok_or("missing scaled dimension")?
                    .dimension
            };
            std::borrow::Cow::Borrowed(d)
        } else {
            let mut d = Dimension::new(Realm::Normal, 0, min, max);
            let mut remaps = BTreeMap::new();
            for (x, y, owner, route) in a.tiles {
                self.worlds.get(owner).ok_or("unknown tile registry")?;
                if let std::collections::btree_map::Entry::Vacant(entry) = remaps.entry(owner) {
                    let mut mapping = BTreeMap::new();
                    if wi != owner {
                        for &(id, dest) in &keys {
                            let source = self.bind_layer(owner, id)?;
                            if source.size != dest.size {
                                return Err("incompatible layer data size".into());
                            }
                            mapping.insert(source, dest);
                        }
                    }
                    entry.insert(mapping);
                }
                let source = self.tile_source(owner, &route)?;
                let chunks = route
                    .get("chunks")
                    .map(|v| -> Result<u64> {
                        let mut mask = 0;
                        for chunk in v.as_array().ok_or("invalid chunk list")? {
                            let i = index(chunk)?;
                            if i >= 64 {
                                return Err("invalid chunk index".into());
                            }
                            mask |= 1u64 << i;
                        }
                        Ok(mask)
                    })
                    .transpose()?;
                if !d.add_scaling_source((x, y), source, &remaps[&owner], chunks) {
                    return Err("missing scaling source tile".into());
                }
            }
            std::borrow::Cow::Owned(d)
        };
        let (_, theme) = self
            .compiled_themes
            .get(a.theme)
            .and_then(Option::as_ref)
            .filter(|(owner, _)| *owner == wi)
            .ok_or("unknown compiled theme")?;
        let sampler = ScalingHelper {
            source: &source,
            scale: a.scale,
            original: self.height_maps.get(a.original)?,
            factory: Factory {
                min,
                max,
                water: a.water,
                lava: a.lava,
                map: self.height_maps.get(a.mapped)?,
                theme,
            },
        };
        let [x, y] = a.position;
        if a.create {
            let (tile, _) = sampler.create(x, y, &discrete, &smooth);
            Ok(self.detached.store_tile(wi, tile))
        } else {
            Ok(json!(sampler.sample(x, y, layer)))
        }
    }
}

impl Host {
    fn tile_source(&self, owner: usize, route: &Value) -> Result<&Dimension> {
        if let Some(slot) = route.get("detached") {
            return self
                .detached
                .slots
                .get(&index(slot)?)
                .filter(|(wi, _)| *wi == owner)
                .map(|(_, d)| d)
                .ok_or_else(|| "missing detached tile".into());
        }
        let anchor = serde::Deserialize::deserialize(route)?;
        if let Some(slot) = route.get("loose") {
            super::dimensions::lookup(&self.loose, index(slot)?, owner, &anchor)
        } else {
            Ok(&self
                .worlds
                .get(owner)
                .ok_or("missing tile owner")?
                .dimensions
                .get(&anchor)
                .ok_or("missing tile dimension")?
                .dimension)
        }
    }
    // Keep only source indices in the JS view. Tile contents remain live,
    // including after the source tile is detached from its dimension.
    pub(super) fn flattening_tile(&self, a: &Value) -> Result<Value> {
        let [x, y]: [i32; 2] = serde::Deserialize::deserialize(&a[1])?;
        let mut tiles = Vec::new();
        for route in a[2].as_array().ok_or("expected tile sources")? {
            let d = self.tile_source(index(&route[0])?, &route[1])?;
            tiles.push(d.tile(x, y).ok_or("missing flattening tile")?);
        }
        if tiles.is_empty() {
            return Err("empty flattening tile".into());
        }
        if a[3].is_null() {
            return Ok(json!(
                worldpainter::tile::Tile::flattening_sources(&tiles).as_slice()
            ));
        }
        let owners: Vec<usize> = serde::Deserialize::deserialize(&a[3])?;
        if owners.len() != 64 || owners.iter().any(|&id| id >= tiles.len()) {
            return Err("invalid flattened chunk indices".into());
        }
        let mut terrains = [false; 256];
        let (mut lo, mut hi, mut water) = (i32::MAX, i32::MIN, i32::MIN);
        for x in 0..128 {
            for y in 0..128 {
                let tile = tiles[owners[(x >> 4) * 8 + (y >> 4)]];
                let h = tile.raw_height(x, y);
                lo = lo.min(h);
                hi = hi.max(h);
                water = water.max(tile.water_level(x, y));
                terrains[tile.terrain(x, y) as usize] = true;
            }
        }
        let ordinals: Vec<_> = terrains
            .iter()
            .enumerate()
            .filter_map(|(i, &set)| set.then_some(i))
            .collect();
        Ok(json!({"raw":[lo,hi],"water":water,"terrains":ordinals}))
    }
}
