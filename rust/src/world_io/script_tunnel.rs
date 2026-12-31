// SPDX-License-Identifier: GPL-3.0-or-later
//! TunnelLayer settings shared by script objects, saved layers and export.
use super::{script_material::Noise, *};
use crate::object_stream::Field::{Number, Ref};
use serde_json::{json, Value};

pub const CLASS: &str = "org.pepsoft.worldpainter.layers.tunnel.TunnelLayer";
const SETTINGS: &str = "org.pepsoft.worldpainter.layers.tunnel.TunnelLayer$LayerSettings";
const INTS: [&str; 11] = [
    "floorLevel",
    "roofLevel",
    "floorMin",
    "floorMax",
    "roofMin",
    "roofMax",
    "floorWallDepth",
    "roofWallDepth",
    "floodLevel",
    "fillLightLevel",
    "biomeHeightAboveGround",
];
const FLAGS: [&str; 6] = [
    "stalactites",
    "stalagmites",
    "floodWithLava",
    "removeWater",
    "applyBiomesAboveGround",
    "applyBiomesBelowGround",
];
const MODES: [&str; 5] = [
    "mode",
    "floorMode",
    "roofMode",
    "fillMode",
    "bottomEdgeShape",
];
const OPTIONAL: [&str; 2] = ["floorDimensionId", "tunnelBiome"];
const NOISE: [&str; 3] = ["floorNoise", "roofNoise", "wallNoise"];
pub const MATERIALS: [&str; 4] = [
    "floorMaterial",
    "roofMaterial",
    "wallMaterial",
    "fillMaterial",
];
const LISTS: [&str; 2] = ["orderedFloorLayers", "orderedRoofLayers"];

impl Stream {
    pub fn tunnel_settings(
        &self,
        h: Handle,
        mut member: impl FnMut(Handle) -> Result<Value>,
    ) -> Result<Value> {
        let mut data = json!({});
        let version = self.int(h, "wpVersion", 0);
        for key in INTS {
            let value = self.int(h, key, 0);
            data[key] = json!(match key {
                "floorMin" | "roofMin" | "floodLevel" if version < 1 && value == 0 => i32::MIN,
                "fillLightLevel" if version < 3 => 8,
                "biomeHeightAboveGround" if version < 5 => 16,
                _ => value,
            });
        }
        for key in FLAGS {
            data[key] = json!(self.int(h, key, 0) != 0);
        }
        for key in MODES {
            data[key] = json!(match key {
                "fillMode" if version < 3 => Some("AIR"),
                "mode" if version < 4 => Some("CAVE"),
                "bottomEdgeShape" if version < 5 => Some("LINEAR"),
                _ => self.string_field(h, key),
            });
        }
        for key in OPTIONAL {
            data[key] = json!(self.number(self.reference(h, key), "value"));
        }
        let noise = |n: Handle| {
            if n == Handle::default() {
                Value::Null
            } else {
                json!({"seed":self.number(n,"seed").unwrap_or(0).to_string(),"range":self.int(n,"range",0),
                "roughness":self.int(n,"roughness",0),"scale":self.real(n,"scale",1.)})
            }
        };
        for key in NOISE {
            data[key] = noise(self.reference(h, key));
        }
        for (i, key) in LISTS.into_iter().enumerate() {
            let legacy =
                i == 0 && version < 2 && self.reference(h, "floorLayers") != Handle::default();
            if !legacy && self.reference(h, key) == Handle::default() {
                data[key] = Value::Null;
                continue;
            }
            let mut rows = vec![];
            for (child, cfg) in crate::tunnel::decoration::settings(self, h, i == 1)? {
                rows.push(json!({"layer":member(child)?,"intensity":self.int(cfg,"intensity",50),
                    "minLevel":self.int(cfg,"minLevel",0),"maxLevel":self.int(cfg,"maxLevel",0),
                    "invert":self.int(cfg,"invert",0)!=0,"variation":noise(self.reference(cfg,"variation"))}));
            }
            data[key] = Value::Array(rows);
        }
        Ok(data)
    }

    fn tunnel_noise(&mut self, value: &Value) -> Result<Handle> {
        Ok(serde_json::from_value::<Option<Noise>>(value.clone())?
            .map(|n| n.build(self))
            .transpose()?
            .unwrap_or_default())
    }
}
impl World2 {
    pub fn configure_tunnel(
        &mut self,
        layer: Layer,
        data: &Value,
        children: Vec<Layer>,
        materials: Vec<Option<Vec<u8>>>,
    ) -> Result<()> {
        let h = self.script_layer_handle(layer);
        if self.stream.class_name(h) != Some(CLASS) {
            return Err("expected TunnelLayer".into());
        }
        let mut members = children
            .into_iter()
            .map(|l| self.member_handle(l))
            .collect::<Result<Vec<_>>>()?
            .into_iter();
        let s = &mut self.stream;
        for key in INTS {
            s.set_field(
                h,
                key,
                Number(data[key].as_i64().ok_or("expected tunnel integer")?),
            )?;
        }
        for key in FLAGS {
            s.set_field(
                h,
                key,
                Number(data[key].as_bool().ok_or("expected tunnel flag")?.into()),
            )?;
        }
        for key in MODES {
            let value = data[key]
                .as_str()
                .map(|name| s.text_node(name))
                .unwrap_or_default();
            s.set_field(h, key, Ref(value))?;
        }
        for key in OPTIONAL {
            let value = serde_json::from_value::<Option<i32>>(data[key].clone())?
                .map(|v| s.boxed_int(v))
                .unwrap_or_default();
            s.set_field(h, key, Ref(value))?;
        }
        for key in NOISE {
            let n = s.tunnel_noise(&data[key])?;
            s.set_field(h, key, Ref(n))?;
        }
        for (key, bytes) in MATERIALS.into_iter().zip(materials) {
            let m = bytes
                .map(|b| s.read_script_mixed(&b))
                .transpose()?
                .unwrap_or_default();
            s.set_field(h, key, Ref(m))?;
        }
        for key in LISTS {
            let mut list = Handle::default();
            if let Some(rows) = data[key].as_array() {
                let mut items = Vec::with_capacity(rows.len());
                for row in rows {
                    let child = members.next().ok_or("missing tunnel decoration")?;
                    let variation = s.tunnel_noise(&row["variation"])?;
                    let mut fields = vec![
                        ("layer", Ref(child)),
                        ("variation", Ref(variation)),
                        (
                            "invert",
                            Number(
                                row["invert"]
                                    .as_bool()
                                    .ok_or("expected invert flag")?
                                    .into(),
                            ),
                        ),
                    ];
                    for k in ["minLevel", "maxLevel", "intensity"] {
                        fields.push((k, Number(row[k].as_i64().ok_or("expected layer setting")?)));
                    }
                    items.push(s.object(SETTINGS, &fields));
                }
                list = s.append_node(Node::Objects(items, Handle::default()));
            }
            s.set_field(h, key, Ref(list))?;
        }
        s.set_field(h, "floorLayers", Ref(Handle::default()))?;
        s.set_field(h, "wpVersion", Number(5))
    }
}
