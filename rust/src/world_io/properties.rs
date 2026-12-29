// SPDX-License-Identifier: GPL-3.0-or-later
//! World2 and BorderSettings fields shared by the script host, WorldIO and export.
use super::*;
use crate::object_stream::Field::{Float, Number, Ref};
use serde_json::{json, Value};

const MODES: [&str; 4] = ["SURVIVAL", "CREATIVE", "ADVENTURE", "HARDCORE"];
const BORDER: [(&str, i32); 8] = [
    ("centreX", 0),
    ("centreY", 0),
    ("size", 60000000),
    ("safeZone", 5),
    ("warningBlocks", 5),
    ("warningTime", 15),
    ("sizeLerpTarget", 60000000),
    ("sizeLerpTime", 0),
];

impl World2 {
    pub fn script_properties(&self) -> Value {
        let s = &self.stream;
        let w = self.source;
        let version = s.int(w, "wpVersion", 0);
        let game = if version < 6 {
            MODES.get(s.int(w, "gameType", 0) as usize).copied()
        } else {
            s.string_field(w, "gameTypeObj")
        }
        .unwrap_or("SURVIVAL");
        let b = s.reference(w, "borderSettings");
        let mut border = json!({"damagePerBlock":s.real(b,"damagePerBlock",0.2f32 as f64)});
        for (k, n) in BORDER {
            border[k] = json!(s.int(b, k, n));
        }
        let spawn = s.reference(w, "spawnPointDimension");
        let spawn_anchor = (spawn != Handle::default()).then(|| Anchor {
            dim: s.int(spawn, "dim", 0),
            role: s.string_field(spawn, "role").unwrap_or("DETAIL").into(),
            invert: s.int(spawn, "invert", 0) != 0,
            id: s.int(spawn, "id", 0),
        });
        let (lo, hi) = self
            .dimensions
            .values()
            .next()
            .map(|p| p.dimension.build_limits())
            .unwrap_or((0, 256));
        json!({
            "name":self.name,"spawnPoint":self.spawn,"spawnPointDimension":spawn_anchor,
            "minHeight":s.int(w,"minHeight",lo),"maxHeight":s.int(w,"maxheight",hi),
            "gameType":game,"difficulty":s.int(w,"difficulty",if version<2 && game=="HARDCORE"{3}else{2}),
            "createGoodiesChest":s.int(w,"createGoodiesChest",1)!=0,"mapFeatures":s.int(w,"mapFeatures",1)!=0,
            "allowCheats":s.int(w,"allowCheats",0)!=0,"allowMerging":s.int(w,"allowMerging",1)!=0,
            "extendedBlockIds":s.int(w,"extendedBlockIds",0)!=0,
            "border":border,"anchors":self.dimensions.keys().collect::<Vec<_>>(),
            "platform":if version<6 {
                Some(if matches!(self.export_version(),Ok(0)) {"org.pepsoft.mcregion"}else{"org.pepsoft.anvil"})
            }else{s.string_field(s.reference(w,"platform"),"id")}
        })
    }
    pub fn set_script_property(&mut self, key: &str, v: &Value) -> Result<()> {
        let w = self.source;
        let s = &mut self.stream;
        let int = || -> Result<i32> { Ok(v.as_i64().ok_or("integer required")?.try_into()?) };
        match key {
            "name" => self.name = v.as_str().ok_or("name required")?.into(),
            "spawnPoint" => self.spawn = serde_json::from_value(v.clone())?,
            "spawnPointDimension" => {
                let h = if v.is_null() {
                    Handle::default()
                } else {
                    let a: Anchor = serde_json::from_value(v.clone())?;
                    let p = self.dimensions.get(&a).ok_or("missing spawn dimension")?;
                    let existing = s.reference(p.source, "anchor");
                    if existing != Handle::default() {
                        existing
                    } else {
                        let role = s.append_node(Node::Text(a.role));
                        s.object(
                            "org.pepsoft.worldpainter.Dimension$Anchor",
                            &[
                                ("dim", Number(a.dim.into())),
                                ("id", Number(a.id.into())),
                                ("invert", Number(a.invert.into())),
                                ("role", Ref(role)),
                            ],
                        )
                    }
                };
                s.set_field(w, key, Ref(h))?;
            }
            "gameType" => {
                let mode = v.as_str().ok_or("game type required")?;
                let ordinal = MODES
                    .iter()
                    .position(|m| *m == mode)
                    .ok_or("invalid game type")?;
                if s.int(w, "wpVersion", 0) < 6 {
                    s.set_field(w, key, Number(ordinal as i64))?;
                } else {
                    let h = s.append_node(Node::Text(mode.into()));
                    s.set_field(w, "gameTypeObj", Ref(h))?;
                }
            }
            "difficulty" => s.set_field(w, key, Number(int()?.into()))?,
            "createGoodiesChest" | "mapFeatures" | "allowCheats" | "allowMerging"
            | "extendedBlockIds" => s.set_field(
                w,
                key,
                Number(v.as_bool().ok_or("boolean required")?.into()),
            )?,
            _ => {
                let field = key
                    .strip_prefix("border.")
                    .ok_or("unknown world property")?;
                let value = if field == "damagePerBlock" {
                    Float(v.as_f64().ok_or("number required")? as f32 as f64)
                } else if BORDER.iter().any(|(k, _)| *k == field) {
                    Number(int()?.into())
                } else {
                    return Err("unknown border property".into());
                };
                let mut h = s.reference(w, "borderSettings");
                if h == Handle::default() {
                    h = s.object(
                        "org.pepsoft.worldpainter.World2$BorderSettings",
                        &[("damagePerBlock", Float(0.2f32 as f64))],
                    );
                    for (k, n) in BORDER {
                        s.set_field(h, k, Number(n.into()))?;
                    }
                    s.set_field(w, "borderSettings", Ref(h))?;
                }
                s.set_field(h, field, value)?;
            }
        }
        Ok(())
    }
    pub fn set_dimension_property(&mut self, a: &Anchor, key: &str, value: &Value) -> Result<()> {
        let p = self.dimensions.get_mut(a).ok_or("missing dimension")?;
        match key {
            "name" => {
                let name = self
                    .stream
                    .append_node(Node::Text(value.as_str().ok_or("name required")?.into()));
                self.stream.set_field(p.source, key, Ref(name))?;
            }
            "scale" => self.stream.set_field(
                p.source,
                key,
                Float(value.as_f64().ok_or("scale required")? as f32 as f64),
            )?,
            "bottomless" => p.dimension.bottomless = value.as_bool().ok_or("boolean required")?,
            "ceilingHeight" => p.ceiling_height = serde_json::from_value(value.clone())?,
            _ => return Err("unknown dimension property".into()),
        }
        Ok(())
    }
}
