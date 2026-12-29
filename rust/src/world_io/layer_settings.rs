// SPDX-License-Identifier: GPL-3.0-or-later
//! Dimension layer settings used by the scripting API. Keep seed offsets
//! lossless across the JavaScript number boundary.
use super::{scripted::Material, *};
use crate::{
    object_stream::Field::{Number, Ref},
    resources,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Resource {
    state: String,
    min: i32,
    max: i32,
    chance: i32,
    offset: String,
}
impl World2 {
    pub fn script_settings(&self, anchor: &Anchor, name: &str, defaults: bool) -> Result<Value> {
        let p = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        let s = &self.stream;
        let class = format!("org.pepsoft.worldpainter.layers.{name}");
        let h = s
            .entries(s.reference(p.source, "layerSettings"))?
            .into_iter()
            .find(|(k, _)| s.class_name(*k) == Some(&class))
            .map(|(_, v)| v)
            .unwrap_or_default();
        match name {
            "Resources" => {
                let minimum = if defaults {
                    if p.dimension.cave_floor {
                        0
                    } else {
                        8
                    }
                } else {
                    let Some(n) = resources::configured_minimum(s, p.source, h) else {
                        return Ok(Value::Null);
                    };
                    n
                };
                let rows = if defaults || h == Handle::default() {
                    resources::defaults(&p.dimension, self.export_version()?, false)
                } else {
                    resources::saved(s, h)?
                };
                let rows=rows.into_iter().map(|r|{
                    let state=if r.state.contains(':'){r.state}else{format!("minecraft:{}",r.state)};
                    let name=state.split('[').next().unwrap();
                    json!({"name":name,"state":state,"chance":r.chance,"offset":r.offset.to_string(),"min":r.min,"max":r.max})
                }).collect::<Vec<_>>();
                Ok(json!({"minimum":minimum,"rows":rows}))
            }
            "Caves" | "Caverns" | "Chasms" if h != Handle::default() => Ok(
                json!({"water":s.int(h,"waterLevel",i32::MIN),"lava":s.int(h,"floodWithLava",0)!=0}),
            ),
            _ => Ok(Value::Null),
        }
    }
    pub fn set_script_settings(
        &mut self,
        anchor: &Anchor,
        name: &str,
        value: &Value,
    ) -> Result<()> {
        let src = self
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?
            .source;
        let s = &mut self.stream;
        let class = format!("org.pepsoft.worldpainter.layers.{name}");
        let mut entries = s.entries(s.reference(src, "layerSettings"))?;
        let index = entries
            .iter()
            .position(|&(k, _)| s.class_name(k) == Some(&class));
        if value.is_null() {
            if let Some(i) = index {
                entries.remove(i);
            }
            if name == "Resources" {
                s.set_field(src, "importResourcesMinimumLevel", Ref(Handle::default()))?;
            }
        } else {
            let h = match name {
                "Resources" => {
                    let minimum: i32 = serde_json::from_value(value["minimum"].clone())?;
                    let rows: Vec<Resource> = serde_json::from_value(value["rows"].clone())?;
                    let mut pairs = Vec::new();
                    for r in rows {
                        let (name, properties) = r.state.split_once('[').unwrap_or((&r.state, ""));
                        let properties = properties
                            .trim_end_matches(']')
                            .split(',')
                            .filter_map(|pair| pair.split_once('='))
                            .map(|(k, v)| (k.to_owned(), v.to_owned()))
                            .collect();
                        let key = s.material_node(&Material {
                            name: name.into(),
                            properties,
                        });
                        let entry=s.object("org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourceSettings",&[
                            ("material",Ref(key)),("minLevel",Number(r.min.into())),("maxLevel",Number(r.max.into())),
                            ("chance",Number(r.chance.into())),("seedOffset",Number(r.offset.parse()?))]);
                        pairs.push((key, entry));
                    }
                    let settings = s.map_node(pairs);
                    s.set_field(src, "importResourcesMinimumLevel", Ref(Handle::default()))?;
                    s.object("org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourcesExporterSettings",&[("version",Number(3)),("minimumLevel",Number(minimum.into())),("settings",Ref(settings))])
                }
                "Caves" | "Caverns" | "Chasms" => {
                    let old = entries[index.ok_or("no cave settings to clone")?].1;
                    let h = s.copy_object(old)?;
                    s.set_field(
                        h,
                        "waterLevel",
                        Number(value["water"].as_i64().ok_or("invalid water level")?),
                    )?;
                    s.set_field(
                        h,
                        "floodWithLava",
                        Number(value["lava"].as_bool().ok_or("invalid lava flag")?.into()),
                    )?;
                    h
                }
                _ => return Err("unsupported layer settings".into()),
            };
            if let Some(i) = index {
                entries[i].1 = h;
            } else {
                let key = s.object(&class, &[]);
                entries.push((key, h));
            }
        }
        let map = s.map_node(entries);
        s.set_field(src, "layerSettings", Ref(map))
    }
}
