// SPDX-License-Identifier: GPL-3.0-or-later
// Resolve direct members only. Nested containers are inspected lazily so a
// project with shared or cyclic references cannot recurse through the host.
use super::{super::assets::LayerAsset, *};
use worldpainter::world_io::script_tunnel;
impl Host {
    pub(super) fn combined_members(&mut self, i: usize) -> Result<Value> {
        let asset = self.layers.get(i).ok_or("unknown combined layer")?;
        let file;
        let (s, h, owner) = if let Some((wi, key)) = asset.project_key() {
            let world = &self.worlds[wi];
            (&world.stream, world.script_layer_handle(key), Some(wi))
        } else {
            file = asset.file_stream()?;
            (&file, *file.roots.first().ok_or("missing layer")?, None)
        };
        let mut members = std::collections::HashMap::new();
        let mut info = |child: Handle| -> Result<Value> {
            if let Some(v) = members.get(&child) {
                return Ok(Value::clone(v));
            }
            let value = if let Some(wi) = owner {
                let world = &self.worlds[wi];
                layer_info(
                    world,
                    wi,
                    world.combined_member(child)?,
                    &mut self.layers,
                    &mut self.material_refs,
                )
            } else {
                if let Some(key) = s.builtin_layer(child) {
                    let idx = LayerAsset::builtin_reference(&mut self.layers, key);
                    json!({"index":idx,"name":s.text(s.reference(child,"name")),
                        "id":s.text(s.reference(child,"id")),"size":super::super::mapping::size(key),
                        "priority":key.script_priority(),"default":key.default})
                } else {
                    let (asset, mut data) = LayerAsset::embedded(s, child, &mut self.terrains)?;
                    data["index"] = json!(self.layers.len());
                    self.layers.push(asset);
                    data
                }
            };
            members.insert(child, value.clone());
            Ok(value)
        };
        if s.class_name(h) == Some(script_tunnel::CLASS) {
            let mut data = s.tunnel_settings(h, &mut info)?;
            for key in script_tunnel::MATERIALS {
                let m = s.reference(h, key);
                if m == Handle::default() {
                    data[key] = Value::Null;
                    continue;
                }
                let mut material = material_info(s, m);
                if let Some(wi) = owner {
                    material["reference"] = json!(self.material_refs.len());
                    self.material_refs.push((wi, m));
                } else {
                    material["index"] = json!(self.terrains.len());
                    self.terrains.push(s.encode_mixed(m)?);
                }
                data[key] = material;
            }
            return Ok(data);
        }
        let layers = s
            .list(s.reference(h, "layers"))?
            .into_iter()
            .map(&mut info)
            .collect::<Result<Vec<_>>>()?;
        let mut factors = Vec::new();
        for (k, v) in s.entries(s.reference(h, "factors"))? {
            factors.push((info(k)?, s.real(v, "value", 0.)));
        }
        let present = s.number(h, "customTerrainPresent").unwrap_or(0) != 0;
        let mut material = Value::Null;
        if let Some(m) = s
            .elements(h)
            .last()
            .filter(|m| present && *m != Handle::default())
        {
            material = material_info(s, m);
            if let Some(wi) = owner {
                material["reference"] = json!(self.material_refs.len());
                self.material_refs.push((wi, m));
            } else {
                material["index"] = json!(self.terrains.len());
                self.terrains.push(s.encode_mixed(m)?);
            }
        }
        Ok(json!({"layers":layers,"factors":factors,"present":present,"material":material}))
    }

    // A layer is world-independent until first used. Follow references from
    // bound layers only, and retain the same native identity for every use.
    pub(super) fn sync_combined(
        &mut self,
        wi: usize,
        definitions: &Value,
        explicit: &Value,
    ) -> Result<Value> {
        use std::collections::{HashMap, HashSet};
        self.worlds.get(wi).ok_or("unknown world")?;
        let mut defs = HashMap::new();
        let mut pending = Vec::new();
        if !explicit.is_null() {
            pending.push(index(explicit)?);
        }
        for item in definitions.as_array().ok_or("expected combined layers")? {
            let i = index(&item[0])?;
            if self.layers.get(i).ok_or("unknown layer")?.is_bound(wi) {
                pending.push(i);
            }
            defs.insert(i, item);
        }
        let mut visited = HashSet::new();
        while let Some(i) = pending.pop() {
            if !visited.insert(i) {
                continue;
            }
            let Some(&def) = defs.get(&i) else {
                continue;
            };
            let key = LayerAsset::bind(&mut self.layers, i, wi, &mut self.worlds)?;
            let ids: Vec<usize> = serde_json::from_value(def[2].clone())?;
            let weights: Vec<(usize, f32)> = serde_json::from_value(def[3].clone())?;
            pending.extend(ids.iter().copied());
            pending.extend(weights.iter().map(|&(i, _)| i));
            if self.combined_snapshots.get(&(wi, i)) == Some(def) {
                continue;
            }
            let mut bind = |n| LayerAsset::bind(&mut self.layers, n, wi, &mut self.worlds);
            let children = ids.into_iter().map(&mut bind).collect::<Result<Vec<_>>>()?;
            if def[4] == "tunnel" {
                let materials = script_tunnel::MATERIALS
                    .into_iter()
                    .map(|field| {
                        let value = &def[1][field];
                        if value.is_null() {
                            Ok(None)
                        } else {
                            self.material_bytes(value).map(Some)
                        }
                    })
                    .collect::<Result<Vec<_>>>()?;
                self.worlds[wi].configure_tunnel(key, &def[1], children, materials)?;
                self.combined_snapshots.insert((wi, i), def.clone());
                continue;
            }
            let factors = weights
                .into_iter()
                .map(|(k, v)| Ok((bind(k)?, v)))
                .collect::<Result<Vec<_>>>()?;
            self.worlds[wi].configure_combined(
                key,
                serde_json::from_value(def[1].clone())?,
                children,
                factors,
            )?;
            self.combined_snapshots.insert((wi, i), def.clone());
        }
        Ok(Value::Null)
    }
}
