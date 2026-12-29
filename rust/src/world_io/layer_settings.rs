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
    legacy: Option<u16>,
    min: i32,
    max: i32,
    chance: i32,
    offset: String,
}
impl World2 {
    pub fn script_settings(&self, anchor: &Anchor, name: &str) -> Result<Value> {
        let p = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        Self::read_settings(&self.stream, p.source, name, Some((self, p)))
    }

    pub fn config_settings(s: &Stream, name: &str) -> Result<Value> {
        let config = s.roots.first().copied().unwrap_or_default();
        let source = s.reference(config, "defaultTerrainAndLayerSettings");
        Self::read_settings(s, source, name, None)
    }

    fn read_settings(
        s: &Stream,
        source: Handle,
        name: &str,
        world: Option<(&Self, &ProjectDimension)>,
    ) -> Result<Value> {
        let Some((_, class, everywhere)) = layer_info(name) else {
            return Ok(Value::Null);
        };
        let class = format!("org.pepsoft.worldpainter.layers.{class}");
        let h = s
            .entries(s.reference(source, "layerSettings"))?
            .into_iter()
            .find(|(k, _)| s.class_name(*k) == Some(&class))
            .map(|(_, v)| v)
            .unwrap_or_default();
        match name {
            "Resources" => {
                let Some(minimum) = resources::configured_minimum(s, source, h) else {
                    return Ok(Value::Null);
                };
                let rows = if h == Handle::default() {
                    let Some((world, p)) = world else {
                        return Ok(Value::Null);
                    };
                    resources::defaults(&p.dimension, world.export_version()?, false)
                } else {
                    resources::saved(s, h)?
                };
                Ok(resource_data(minimum, rows))
            }
            "Frost" if h != Handle::default() || s.int(source, "importFlatSnow", 0) != 0 => Ok(
                json!({"mode":s.int(h,"mode",0),"snowUnderTrees":s.int(h,"snowUnderTrees",1)!=0,"frostEverywhere":s.int(h,"frostEverywhere",0)!=0}),
            ),
            _ if h == Handle::default() => Ok(Value::Null),
            "River" => Ok(
                json!({"shoreHeight":s.int(h,"shoreHeight",2),"minDepth":s.int(h,"minDepth",4),"maxDepth":s.int(h,"maxDepth",7),"riverConnectionRadius":s.int(h,"riverConnectionRadius",10)}),
            ),
            "Annotations" => Ok(
                json!({"export":s.int(h,"export",0)!=0,"defaultFont":s.string_field(h,"defaultFont").unwrap_or("SansSerif"),"defaultSize":s.int(h,"defaultSize",18)}),
            ),
            "Deciduous" | "Pine" | "Jungle" | "Swamp" => {
                let mut data = Self::tree_defaults(name)?;
                if s.int(h, "treeChance", 0) != 0 {
                    for (key, v) in data.as_object_mut().unwrap() {
                        *v = if key == "mushroomChance" {
                            json!(s.real(h, key, v.as_f64().unwrap()))
                        } else {
                            json!(s.int(h, key, v.as_i64().unwrap() as i32))
                        };
                    }
                }
                data["minimumLevel"] = json!(s.int(h, "minimumLevel", 0));
                Ok(data)
            }
            "Caves" | "Caverns" | "Chasms" => {
                let max = s.int(h, "maximumLevel", i32::MAX);
                let decorations = s.reference(h, "decorationSettings");
                let mut data = json!({"waterLevel":s.int(h,"waterLevel",i32::MIN),"floodWithLava":s.int(h,"floodWithLava",0)!=0,
                    "minimumLevel":s.int(h,"minimumLevel",i32::MIN),"maximumLevel":if max==0 && name!="Caves"{i32::MAX}else{max},
                    "leaveWater":s.int(h,"leaveWater",1)!=0,"surfaceBreaking":s.int(h,"surfaceBreaking",(name=="Caves").into())!=0,
                    "decorationSettings":if decorations!=Handle::default(){read_decorations(s,decorations)?}else if name=="Caves"{Value::Null}else{json!({"enabled":{"BROWN_MUSHROOM":null},"noise":{}})}});
                if name != "Caves" {
                    data["glassCeiling"] = json!(s.int(h, "glassCeiling", 0) != 0)
                }
                data[everywhere] = json!(s.int(h, everywhere, 0));
                Ok(data)
            }
            _ => Ok(Value::Null),
        }
    }
    pub fn river_bed(&self, anchor: &Anchor) -> Result<Handle> {
        let src = self
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?
            .source;
        Self::river_bed_at(&self.stream, src)
    }

    pub fn river_bed_at(s: &Stream, src: Handle) -> Result<Handle> {
        let (_, h) = s
            .entries(s.reference(src, "layerSettings"))?
            .into_iter()
            .find(|(k, _)| s.class_name(*k) == Some("org.pepsoft.worldpainter.layers.River"))
            .ok_or("missing river settings")?;
        Ok(s.reference(h, "riverBedMaterial"))
    }
    pub fn set_script_settings(
        &mut self,
        anchor: &Anchor,
        name: &str,
        value: &Value,
        river_bed: Option<&[u8]>,
    ) -> Result<()> {
        let src = self
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?
            .source;
        let s = &mut self.stream;
        let (layer, class, everywhere) = layer_info(name).ok_or("unsupported layer settings")?;
        let class = format!("org.pepsoft.worldpainter.layers.{class}");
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
            let key = index
                .map(|i| entries[i].0)
                .unwrap_or_else(|| s.object(&class, &[]));
            let h = match name {
                "Resources" => {
                    let minimum: i32 = serde_json::from_value(value["minimum"].clone())?;
                    let rows: Vec<Resource> = serde_json::from_value(value["rows"].clone())?;
                    let mut pairs = Vec::new();
                    for r in rows {
                        let key = if let Some(id) = r.legacy {
                            // An identity-only Material would resolve to the canonical
                            // number on read, potentially collapsing distinct map keys.
                            s.object(
                                "org.pepsoft.minecraft.Material",
                                &[
                                    ("blockType", Number((id >> 4).into())),
                                    ("data", Number((id & 15).into())),
                                ],
                            )
                        } else {
                            let (name, properties) =
                                r.state.split_once('[').unwrap_or((&r.state, ""));
                            let properties = properties
                                .trim_end_matches(']')
                                .split(',')
                                .filter_map(|pair| pair.split_once('='))
                                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                                .collect();
                            s.material_node(&Material {
                                name: name.into(),
                                properties,
                            })
                        };
                        let entry=s.object("org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourceSettings",&[
                            ("material",Ref(key)),("minLevel",Number(r.min.into())),("maxLevel",Number(r.max.into())),
                            ("chance",Number(r.chance.into())),("seedOffset",Number(r.offset.parse()?))]);
                        pairs.push((key, entry));
                    }
                    let settings = s.map_node(pairs);
                    s.set_field(src, "importResourcesMinimumLevel", Ref(Handle::default()))?;
                    s.object("org.pepsoft.worldpainter.layers.exporters.ResourcesExporter$ResourcesExporterSettings",&[("version",Number(3)),("minimumLevel",Number(minimum.into())),("settings",Ref(settings))])
                }
                _ => {
                    let tree = matches!(name, "Pine" | "Deciduous" | "Swamp" | "Jungle");
                    let kind = if tree {
                        "TreesExporter$TreeLayerSettings".to_owned()
                    } else {
                        format!("{name}Exporter${name}Settings")
                    };
                    let h = s.object(&format!("{EXPORTERS}{kind}"), &[]);
                    if tree {
                        s.set_field(h, "layer", Ref(key))?;
                    }
                    for (field, v) in value.as_object().ok_or("invalid settings")? {
                        let field_value = match field.as_str() {
                            "decorationSettings" => Ref(write_decorations(s, v)?),
                            "riverBedMaterial" if name == "River" => {
                                if let Some(bytes) = river_bed {
                                    let m = s.append_one(GzDecoder::new(bytes))?;
                                    if s.class_name(m)
                                        != Some("org.pepsoft.worldpainter.MixedMaterial")
                                    {
                                        return Err("expected MixedMaterial".into());
                                    }
                                    Ref(m)
                                } else {
                                    Ref(Handle::default())
                                }
                            }
                            "defaultFont" => Ref(s.text_node(v.as_str().ok_or("invalid font")?)),
                            "mushroomChance" => crate::object_stream::Field::Float(
                                v.as_f64().ok_or("invalid mushroom chance")?,
                            ),
                            _ if v.is_boolean() => Number(v.as_bool().unwrap().into()),
                            _ => Number(i64::from(serde_json::from_value::<i32>(v.clone())?)),
                        };
                        s.set_field(h, field, field_value)?;
                    }
                    h
                }
            };
            if let Some(i) = index {
                entries[i].1 = h;
            } else {
                entries.push((key, h));
            }
        }
        let map = s.map_node(entries);
        s.set_field(src, "layerSettings", Ref(map))?;
        if name == "Frost" {
            s.set_field(src, "importFlatSnow", Number(0))?;
        }
        let layers = &mut self
            .dimensions
            .get_mut(anchor)
            .unwrap()
            .dimension
            .minimum_layers;
        layers.retain(|l| *l != layer);
        if value[everywhere].as_bool() == Some(true)
            || value[everywhere].as_i64().unwrap_or_default() > 0
        {
            layers.push(layer)
        }
        Ok(())
    }
}

const EXPORTERS: &str = "org.pepsoft.worldpainter.layers.exporters.";
fn layer_info(name: &str) -> Option<(Layer, &'static str, &'static str)> {
    Some(match name {
        "Resources" => (RESOURCES, "Resources", "minimum"),
        "Pine" => (PINE, "PineForest", "minimumLevel"),
        "Deciduous" => (DECIDUOUS, "DeciduousForest", "minimumLevel"),
        "Swamp" => (SWAMP, "SwampLand", "minimumLevel"),
        "Jungle" => (JUNGLE, "Jungle", "minimumLevel"),
        "Frost" => (FROST, "Frost", "frostEverywhere"),
        "River" => (RIVER, "River", ""),
        "Annotations" => (ANNOTATIONS, "Annotations", ""),
        "Caves" => (CAVES, "Caves", "cavesEverywhereLevel"),
        "Caverns" => (CAVERNS, "Caverns", "cavernsEverywhereLevel"),
        "Chasms" => (CHASMS, "Chasms", "chasmsEverywhereLevel"),
        _ => return None,
    })
}

fn read_decorations(s: &Stream, h: Handle) -> Result<Value> {
    let mut enabled = json!({});
    let mut noise = json!({});
    for (k, v) in s.entries(s.reference(h, "enabledDecorations"))? {
        enabled[s.text(k).ok_or("invalid decoration")?] = match s.node(v) {
            Node::Null => Value::Null,
            Node::PrimitiveArray(b'I', bytes, _) if bytes.len() == 8 => json!([
                i32::from_be_bytes(bytes[..4].try_into()?),
                i32::from_be_bytes(bytes[4..].try_into()?)
            ]),
            _ => return Err("invalid decoration height range".into()),
        };
    }
    for (k, v) in s.entries(s.reference(h, "noiseSettingsMap"))? {
        noise[s.text(k).ok_or("invalid decoration")?] = json!({"seed":s.number(v,"seed").unwrap_or_default().to_string(),"scale":s.real(v,"scale",2.5),"range":s.int(v,"range",500),"roughness":s.int(v,"roughness",1)});
    }
    Ok(json!({"enabled":enabled,"noise":noise}))
}

fn write_decorations(s: &mut Stream, v: &Value) -> Result<Handle> {
    use crate::object_stream::{schema::Graph, Field::Float};
    if v.is_null() {
        return Ok(Handle::default());
    }
    let mut graph = Graph::new(&Stream::empty(), vec![], &Default::default())?;
    let mut enabled = vec![];
    let mut noise = vec![];
    for (name, limits) in v["enabled"].as_object().ok_or("invalid decoration map")? {
        let k = graph.get(&format!("decoration.{name}"))?;
        let levels = if limits.is_null() {
            Handle::default()
        } else {
            let range: [i32; 2] = serde_json::from_value(limits.clone())?;
            graph.array(b'I', range.into_iter().flat_map(i32::to_be_bytes).collect())?
        };
        enabled.push((k, levels));
        let n = &v["noise"][name];
        if !n.is_null() {
            let cfg = graph.s.object(
                "org.pepsoft.worldpainter.NoiseSettings",
                &[
                    (
                        "seed",
                        Number(n["seed"].as_str().ok_or("invalid seed")?.parse()?),
                    ),
                    ("range", Number(n["range"].as_i64().ok_or("invalid range")?)),
                    (
                        "roughness",
                        Number(n["roughness"].as_i64().ok_or("invalid roughness")?),
                    ),
                    ("scale", Float(n["scale"].as_f64().ok_or("invalid scale")?)),
                ],
            );
            noise.push((k, cfg));
        }
    }
    let enabled = graph.s.map_node(enabled);
    let noise = graph.s.map_node(noise);
    let root = graph.s.object(
        &format!("{EXPORTERS}AbstractCavesExporter$CaveDecorationSettings"),
        &[
            ("enabledDecorations", Ref(enabled)),
            ("noiseSettingsMap", Ref(noise)),
        ],
    );
    s.import_graph(&graph.s, root)
}

impl World2 {
    pub fn tree_defaults(name: &str) -> Result<Value> {
        let (layer, _, _) = layer_info(name).ok_or("unknown tree layer")?;
        let defaults = crate::trees::TreeDefaults::new(layer);
        Ok(json!({
            "minimumLevel":0, "treeChance":defaults.chance, "maxWaterDepth":defaults.depth,
            "mushroomIncidence":defaults.incidence, "mushroomChance":defaults.threshold,
            "layerStrengthCap":defaults.cap
        }))
    }
    pub fn resource_defaults(anchor: &Anchor, min: i32, max: i32, platform: &str) -> Result<Value> {
        if !(1..=65536).contains(&(i64::from(max) - i64::from(min))) {
            return Err("invalid build limits".into());
        }
        let realm = match anchor.dim {
            0 => Realm::Normal,
            1 => Realm::Nether,
            2 => Realm::End,
            _ => return Err("unsupported dimension".into()),
        };
        let version = platform::Platform::get(platform)?.export_version();
        let d = Dimension::new(realm, 0, min, max);
        let minimum = if anchor.role == "CAVE_FLOOR" { 0 } else { 8 };
        Ok(resource_data(
            minimum,
            resources::defaults(&d, version, false),
        ))
    }
}

pub(super) fn resource_data(minimum: u8, rows: Vec<resources::Settings>) -> Value {
    let rows = rows
        .into_iter()
        .map(|r| {
            let state = if r.state.contains(':') {
                r.state
            } else {
                format!("minecraft:{}", r.state)
            };
            let name = state.split('[').next().unwrap();
            // Only carry an explicit legacy ID when named lookup would lose it.
            let legacy = r.exact.filter(|&id| {
                if crate::numbered::exact_identity(&state) == Some(id) {
                    return false;
                }
                let numbered = crate::materials::legacy_state((id >> 4).into(), (id & 15).into());
                numbered.trim_start_matches("minecraft:") == state.trim_start_matches("minecraft:")
            });
            json!({
                "name": name, "state": state, "legacy": legacy, "chance": r.chance,
                "offset": r.offset.to_string(), "min": r.min, "max": r.max
            })
        })
        .collect::<Vec<_>>();
    json!({"minimum":minimum,"rows":rows})
}
