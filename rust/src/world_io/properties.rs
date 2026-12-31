// SPDX-License-Identifier: GPL-3.0-or-later
//! World2 and BorderSettings fields shared by the script host, WorldIO and export.
use super::*;
use crate::border::Border;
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
            "upIs":s.string_field(w,"upIs").unwrap_or(if version<1 {"WEST"} else {"NORTH"}),
            "name":self.name,"spawnPoint":self.spawn,"spawnPointDimension":spawn_anchor,
            "minHeight":s.int(w,"minHeight",lo),"maxHeight":s.int(w,"maxheight",hi),
            "gameType":game,"difficulty":s.int(w,"difficulty",if version<2 && game=="HARDCORE"{3}else{2}),
            "createGoodiesChest":s.int(w,"createGoodiesChest",1)!=0,"mapFeatures":s.int(w,"mapFeatures",1)!=0,
            "allowCheats":s.int(w,"allowCheats",0)!=0,"allowMerging":s.int(w,"allowMerging",1)!=0,
            "extendedBlockIds":s.int(w,"extendedBlockIds",0)!=0,
            "askToConvertToAnvil":s.int(w,"dontAskToConvertToAnvil",1)==0,
            "askToRotate":s.int(w,"askToRotate",0)!=0,
            "importedFrom":s.string_field(s.reference(w,"importedFrom"),"path"),
            "mergedWith":s.string_field(s.reference(w,"mergedWith"),"path"),
            "border":border,"anchors":self.dimensions.keys().collect::<Vec<_>>(),
            "platform":if version<6 && s.int(w,"scriptPlatform",0)==0 {
                Some(if matches!(self.export_version(),Ok(0)) {"org.pepsoft.mcregion"}else{"org.pepsoft.anvil"})
            }else{s.string_field(s.reference(w,"platform"),"id")}
        })
    }
    pub fn set_script_property(&mut self, key: &str, v: &Value) -> Result<()> {
        let w = self.source;
        let s = &mut self.stream;
        let int = || -> Result<i32> { Ok(v.as_i64().ok_or("integer required")?.try_into()?) };
        match key {
            "minHeight" => s.set_field(w, key, Number(int()?.into()))?,
            "maxHeight" => s.set_field(w, "maxheight", Number(int()?.into()))?,
            "platform" => {
                let id = v.as_str().ok_or("platform required")?;
                platform::Platform::get(id)?;
                let id = s.text_node(id);
                let platform = s.object("org.pepsoft.worldpainter.Platform", &[("id", Ref(id))]);
                s.set_field(w, key, Ref(platform))?;
                s.set_field(w, "scriptPlatform", Number(1))?;
            }
            "importedFrom" | "mergedWith" => {
                let file = if v.is_null() {
                    Handle::default()
                } else {
                    let path = s.text_node(v.as_str().ok_or("file path required")?);
                    s.object("java.io.File", &[("path", Ref(path))])
                };
                s.set_field(w, key, Ref(file))?;
            }
            "askToConvertToAnvil" => s.set_field(
                w,
                "dontAskToConvertToAnvil",
                Number((!v.as_bool().ok_or("boolean required")?).into()),
            )?,
            "upIs" => {
                let name = v.as_str().ok_or("direction required")?;
                if !matches!(name, "NORTH" | "SOUTH" | "WEST" | "EAST") {
                    return Err("invalid world orientation".into());
                }
                let value = s.text_node(name);
                s.set_field(w, key, Ref(value))?;
            }
            "name" => self.name = v.as_str().ok_or("name required")?.into(),
            "spawnPoint" => self.spawn = serde_json::from_value(v.clone())?,
            "spawnPointDimension" => {
                let h = if v.is_null() {
                    Handle::default()
                } else {
                    let a: Anchor = serde_json::from_value(v.clone())?;
                    let existing = self
                        .dimensions
                        .get(&a)
                        .map(|p| s.reference(p.source, "anchor"))
                        .unwrap_or_default();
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
            | "extendedBlockIds" | "askToRotate" => s.set_field(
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
    /// Dimension.readObject assigns a fresh identity to pre-UUID dimensions.
    pub fn dimension_uuid(&mut self, a: &Anchor) -> Result<uuid::Uuid> {
        let h = self.dimensions.get(a).ok_or("missing dimension")?.source;
        let s = &mut self.stream;
        let mut id = s.reference(h, "id");
        if id == Handle::default() {
            id = s.new_id();
            s.set_field(h, "id", Ref(id))?;
        }
        Ok(uuid::Uuid::from_u64_pair(
            s.number(id, "mostSigBits").unwrap_or(0) as u64,
            s.number(id, "leastSigBits").unwrap_or(0) as u64,
        ))
    }

    pub fn dimension_property(&self, a: &Anchor, key: &str) -> Result<Value> {
        let p = self.dimensions.get(a).ok_or("missing dimension")?;
        let (s, h, d) = (&self.stream, p.source, &p.dimension);
        let anchor = |relative| if relative { "TERRAIN" } else { "BEDROCK" };
        Ok(match key {
            "lastViewPosition" => {
                let point = s.reference(h, key);
                json!([s.int(point, "x", 0), s.int(point, "y", 0)])
            }
            "fixOverlayCoords" => json!(s.int(h, key, 0) != 0),
            "overlaysEnabled" => json!(s.int(h, "overlayEnabled", 0) != 0),
            "overlays" => serde_json::to_value(self.script_overlays(h)?)?,
            "soloedPalette" => json!(s.string_field(h, key)),
            "hiddenPalettes" => {
                let values = s.reference(h, key);
                if values == Handle::default() {
                    Value::Null
                } else {
                    json!(s
                        .set_elements(values)?
                        .into_iter()
                        .filter_map(|item| s.text(item))
                        .collect::<Vec<_>>())
                }
            }
            "subsurfaceMaterial" => json!(d.subsurface.0),
            "topLayerMinDepth" => json!(d.top_layer.minimum),
            "topLayerVariation" => json!(d.top_layer.variation),
            "coverSteepTerrain" => json!(d.top_layer.cover_steep_terrain),
            "topLayerAnchor" => json!(anchor(d.top_relative)),
            "subsurfaceLayerAnchor" => json!(anchor(d.subsurface_relative)),
            "undergroundBiome" => json!(d.underground_biome),
            "border" => json!(s.string_field(h, key)),
            "borderLevel" => json!(d.border.level()),
            "borderSize" => json!(Border::configured_size(s, h)),
            "wallType" => json!(Border::wall_type(s, h)),
            "roofType" => json!(s.roof_type(h)),
            "gridSize" => json!(s.int(h, key, 128)),
            "contourSeparation" => json!(s.int(h, key, 10)),
            "gridEnabled" | "contoursEnabled" => {
                json!(s.int(h, key, i32::from(key == "contoursEnabled")) != 0)
            }
            _ => return Err("unknown dimension property".into()),
        })
    }
    pub fn set_dimension_property(&mut self, a: &Anchor, key: &str, value: &Value) -> Result<()> {
        if matches!(key, "minHeight" | "maxHeight") {
            // Materialize an imported factory with its original build limits.
            self.script_factory(a)?;
        }
        let p = self.dimensions.get_mut(a).ok_or("missing dimension")?;
        let (s, h, d) = (&mut self.stream, p.source, &mut p.dimension);
        let integer = || serde_json::from_value::<i32>(value.clone());
        let flag = || value.as_bool().ok_or("boolean required");
        let text = || value.as_str().ok_or("string required");
        // Dimension fields have a serialized representation and an editable
        // export representation. Keep both current for save and export.
        let field = match key {
            "minHeight" | "maxHeight" => {
                let n = integer()?;
                let (min, max) = d.build_limits();
                if key == "minHeight" {
                    d.set_build_limits(n, max)
                } else {
                    d.set_build_limits(min, n)
                }
                Number(n.into())
            }
            "lastViewPosition" => {
                let [x, y]: [i32; 2] = serde_json::from_value(value.clone())?;
                Ref(s.object(
                    "java.awt.Point",
                    &[("x", Number(x.into())), ("y", Number(y.into()))],
                ))
            }
            "overlaysEnabled" => return s.set_field(h, "overlayEnabled", Number(flag()?.into())),
            "overlays" => {
                let overlays: Vec<ScriptOverlay> = serde_json::from_value(value.clone())?;
                let items = overlays.into_iter().map(|o| o.store(s)).collect();
                Ref(s.append_node(Node::Objects(items, Handle::default())))
            }
            "soloedPalette" => Ref(if value.is_null() {
                Handle::default()
            } else {
                s.text_node(text()?)
            }),
            "hiddenPalettes" => Ref(if value.is_null() {
                Handle::default()
            } else {
                let values: Vec<String> = serde_json::from_value(value.clone())?;
                let items = values.iter().map(|v| s.text_node(v)).collect();
                s.append_node(Node::Objects(items, Handle::default()))
            }),
            "name" => Ref(s.text_node(text()?)),
            "scale" => Float(value.as_f64().ok_or("scale required")? as f32 as f64),
            "bottomless" => {
                d.bottomless = flag()?;
                Number(d.bottomless.into())
            }
            "ceilingHeight" => {
                p.ceiling_height = integer()?;
                Number(p.ceiling_height.into())
            }
            "subsurfaceMaterial" => {
                let name = text()?;
                d.subsurface = Terrain::from_enum_name(name).ok_or("unknown terrain")?;
                Ref(s.text_node(name))
            }
            "topLayerMinDepth" | "topLayerVariation" => {
                let n = integer()?;
                if key == "topLayerMinDepth" {
                    d.top_layer.minimum = n
                } else {
                    d.top_layer.variation = n
                }
                Number(n.into())
            }
            "coverSteepTerrain" => {
                d.top_layer.cover_steep_terrain = flag()?;
                Number(d.top_layer.cover_steep_terrain.into())
            }
            "topLayerAnchor" | "subsurfaceLayerAnchor" => {
                let relative = match text()? {
                    "TERRAIN" => true,
                    "BEDROCK" => false,
                    _ => return Err("invalid layer anchor".into()),
                };
                if key == "topLayerAnchor" {
                    d.top_relative = relative
                } else {
                    d.subsurface_relative = relative
                }
                Ref(s.text_node(text()?))
            }
            "undergroundBiome" => {
                d.underground_biome = serde_json::from_value(value.clone())?;
                Ref(d
                    .underground_biome
                    .map(|id| s.boxed_int(id.into()))
                    .unwrap_or_default())
            }
            "gridSize" | "contourSeparation" | "borderLevel" | "borderSize" => {
                Number(integer()?.into())
            }
            "gridEnabled" | "contoursEnabled" | "fixOverlayCoords" => Number(flag()?.into()),
            "wallType" | "roofType" | "border" => {
                if key != "border" {
                    let legacy = if key == "wallType" {
                        "bedrockWall"
                    } else {
                        "darkLevel"
                    };
                    s.set_field(h, legacy, Number(0))?;
                }
                Ref(if value.is_null() {
                    Handle::default()
                } else {
                    s.text_node(text()?)
                })
            }
            _ => return Err("unknown dimension property".into()),
        };
        s.set_field(h, key, field)?;
        if matches!(key, "border" | "wallType" | "borderLevel" | "borderSize") {
            d.border = Border::load(s, h)?;
        }
        Ok(())
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScriptOverlay {
    path: String,
    scale: f32,
    transparency: f32,
    offset_x: i32,
    offset_y: i32,
    enabled: bool,
}

impl ScriptOverlay {
    fn store(self, s: &mut Stream) -> Handle {
        let path = s.text_node(&self.path);
        let file = s.object("java.io.File", &[("path", Ref(path))]);
        s.object(
            "org.pepsoft.worldpainter.Overlay",
            &[
                ("file", Ref(file)),
                ("scale", Float(self.scale.into())),
                ("transparency", Float(self.transparency.into())),
                ("offsetX", Number(self.offset_x.into())),
                ("offsetY", Number(self.offset_y.into())),
                ("enabled", Number(self.enabled.into())),
            ],
        )
    }
}

impl World2 {
    fn script_overlays(&self, h: Handle) -> Result<Vec<ScriptOverlay>> {
        let s = &self.stream;
        let path = |file| {
            s.string_field(file, "path")
                .map(str::to_owned)
                .ok_or("missing overlay path")
        };
        if s.int(h, "wpVersion", 0) < 9 && s.reference(h, "overlays") == Handle::default() {
            let old = s.reference(h, "overlay");
            if old == Handle::default() {
                return Ok(vec![]);
            }
            return Ok(vec![ScriptOverlay {
                path: path(old)?,
                scale: s.real(h, "overlayScale", 1.) as f32,
                transparency: s.real(h, "overlayTransparency", 0.5) as f32,
                offset_x: s.int(h, "overlayOffsetX", 0),
                offset_y: s.int(h, "overlayOffsetY", 0),
                enabled: true,
            }]);
        }
        s.list(s.reference(h, "overlays"))?
            .into_iter()
            .map(|o| {
                Ok(ScriptOverlay {
                    path: path(s.reference(o, "file"))?,
                    scale: s.real(o, "scale", 1.) as f32,
                    transparency: s.real(o, "transparency", 0.5) as f32,
                    offset_x: s.int(o, "offsetX", 0),
                    offset_y: s.int(o, "offsetY", 0),
                    enabled: s.int(o, "enabled", 1) != 0,
                })
            })
            .collect()
    }
}

impl World2 {
    /// Dimension.transform places the upper left of the transformed image
    /// bounds at the new offset. A missing image disables only that overlay.
    pub fn transform_overlays(
        &mut self,
        anchor: &Anchor,
        turns: u8,
        dx: i32,
        dy: i32,
        scale: f32,
    ) -> Result<()> {
        let h = self
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?
            .source;
        let s = &mut self.stream;
        let overlays = s.reference(h, "overlays");
        if overlays == Handle::default() {
            return Ok(());
        }
        for overlay in s.list(overlays)? {
            let x = s.int(overlay, "offsetX", 0);
            let y = s.int(overlay, "offsetY", 0);
            let (a, b) = if turns == 0 && scale == 1. {
                (x.wrapping_add(dx), y.wrapping_add(dy))
            } else {
                let file = s.reference(overlay, "file");
                let Some((w, h)) = s
                    .string_field(file, "path")
                    .and_then(|p| image::image_dimensions(p).ok())
                else {
                    s.set_field(overlay, "enabled", Number(0))?;
                    continue;
                };
                let old = s.real(overlay, "scale", 1.) as f32;
                s.set_field(overlay, "scale", Float((old * scale).into()))?;
                let transform = |x: i32, y: i32| match turns {
                    1 => (!y, x),
                    2 => (!x, !y),
                    3 => (y, !x),
                    _ => (
                        crate::tile::round_height(x as f32 * scale),
                        crate::tile::round_height(y as f32 * scale),
                    ),
                };
                let end = |start: i32, n: u32| {
                    start
                        .wrapping_add(crate::tile::round_height(n as f32 * old))
                        .wrapping_sub(1)
                };
                let (u, v) = transform(x, y);
                let (p, q) = transform(end(x, w), end(y, h));
                (u.min(p), v.min(q))
            };
            s.set_field(overlay, "offsetX", Number(a.into()))?;
            s.set_field(overlay, "offsetY", Number(b.into()))?;
        }
        Ok(())
    }
}
