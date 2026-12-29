// SPDX-License-Identifier: GPL-3.0-or-later
//! A Tile is a script object in its own right. Until Dimension.addTile,
//! reuse the normal cell and layer operations on an isolated one-tile grid.
use super::*;
use wp_slope::{
    dimension::{Dimension, Realm},
    tile::FLOOD_WITH_LAVA,
};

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
            // HeightMapTileFactory.createTile narrows to float before clamping,
            // then applies the theme after water and lava for each column.
            for u in 0..128 {
                for v in 0..128 {
                    let bx = x.wrapping_shl(7).wrapping_add(u as i32);
                    let by = y.wrapping_shl(7).wrapping_add(v as i32);
                    let height = (map.sample(bx, by) as f32).clamp(min as f32, (max - 1) as f32);
                    t.set_height(u, v, height);
                    t.set_water_level(u, v, water);
                    if lava {
                        t.set_value(FLOOD_WITH_LAVA, u, v, 1);
                    }
                    theme.apply(t, u, v);
                }
            }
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
