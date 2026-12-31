// SPDX-License-Identifier: GPL-3.0-or-later
//! Script-facing MapGenerator values. Keep seeds and JNBT longs as strings
//! across the JS boundary, including elements of long arrays.
use super::*;
use crate::{
    object_stream::{
        schema::Graph,
        Field::{Number, Ref},
    },
    superflat::Preset,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize)]
struct Tag {
    name: String,
    #[serde(flatten)]
    data: TagValue,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
enum TagValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(String),
    Float(f32),
    Double(f64),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<String>),
    Compound(Vec<(String, Tag)>),
    List { element: String, items: Vec<Tag> },
}
impl Tag {
    fn read(s: &Stream, h: Handle, depth: usize) -> Result<Self> {
        if depth >= 96 {
            return Err("excessively nested generator settings".into());
        }
        use fastnbt::Value as N;
        let name = s.string_field(h, "name").unwrap_or_default().to_owned();
        let value = s.reference(h, "value");
        let data = match s.class_name(h) {
            Some("org.jnbt.CompoundTag") => {
                let mut values = Vec::new();
                for (k, v) in s.entries(value)? {
                    values.push((
                        s.text(k).ok_or("missing compound key")?.into(),
                        Self::read(s, v, depth + 1)?,
                    ));
                }
                TagValue::Compound(values)
            }
            Some("org.jnbt.ListTag") => {
                let element = s
                    .class_name(s.reference(h, "type"))
                    .and_then(|t| t.strip_prefix("org.jnbt."))
                    .and_then(|t| t.strip_suffix("Tag"))
                    .unwrap_or("Byte")
                    .into();
                let items = s
                    .list(value)?
                    .into_iter()
                    .map(|v| Self::read(s, v, depth + 1))
                    .collect::<Result<_>>()?;
                TagValue::List { element, items }
            }
            _ => match s.nbt(h)? {
                N::Byte(n) => TagValue::Byte(n),
                N::Short(n) => TagValue::Short(n),
                N::Int(n) => TagValue::Int(n),
                N::Long(n) => TagValue::Long(n.to_string()),
                N::Float(n) => TagValue::Float(n),
                N::Double(n) => TagValue::Double(n),
                N::String(v) => TagValue::String(v),
                N::ByteArray(v) => TagValue::ByteArray(v.to_vec()),
                N::IntArray(v) => TagValue::IntArray(v.to_vec()),
                N::LongArray(v) => TagValue::LongArray(v.iter().map(i64::to_string).collect()),
                _ => return Err("invalid generator tag".into()),
            },
        };
        Ok(Self { name, data })
    }
    fn build(self, g: &mut Graph) -> Result<Handle> {
        use fastnbt::Value as N;
        use TagValue::*;
        let value = match self.data {
            Byte(n) => N::Byte(n),
            Short(n) => N::Short(n),
            Int(n) => N::Int(n),
            Long(n) => N::Long(n.parse()?),
            Float(n) => N::Float(n),
            Double(n) => N::Double(n),
            String(v) => N::String(v),
            ByteArray(v) => N::ByteArray(fastnbt::ByteArray::new(v)),
            IntArray(v) => N::IntArray(fastnbt::IntArray::new(v)),
            LongArray(v) => N::LongArray(fastnbt::LongArray::new(
                v.iter()
                    .map(|n| n.parse())
                    .collect::<std::result::Result<_, _>>()?,
            )),
            Compound(entries) => {
                let mut fields = Vec::new();
                for (key, tag) in entries {
                    fields.push((g.s.text_node(&key), tag.build(g)?));
                }
                let name = g.s.text_node(&self.name);
                let values = g.s.map_node(fields);
                return Ok(g.s.object(
                    "org.jnbt.CompoundTag",
                    &[("name", Ref(name)), ("value", Ref(values))],
                ));
            }
            List { element, items } => {
                let ty = g.get(&format!("org.jnbt.{element}Tag"))?;
                let items = items
                    .into_iter()
                    .map(|t| t.build(g))
                    .collect::<Result<Vec<_>>>()?;
                let name = g.s.text_node(&self.name);
                let values = g.s.append_node(Node::Objects(items, Handle::default()));
                return Ok(g.s.object(
                    "org.jnbt.ListTag",
                    &[
                        ("type", Ref(ty)),
                        ("name", Ref(name)),
                        ("value", Ref(values)),
                    ],
                ));
            }
        };
        Ok(g.s.jnbt_node(&self.name, &value))
    }
}
#[derive(Deserialize)]
struct Flat {
    biome: i32,
    name: Option<String>,
    layers: Vec<(String, i32)>,
    structures: BTreeMap<String, BTreeMap<String, String>>,
    features: bool,
    lakes: bool,
}
impl Flat {
    fn preset(&self) -> Preset<'_> {
        Preset {
            biome: self.biome,
            name: self.name.as_deref(),
            features: self.features,
            lakes: self.lakes,
            layers: self.layers.iter().map(|(k, v)| (k.as_str(), *v)).collect(),
            structures: self
                .structures
                .iter()
                .map(|(k, v)| {
                    (
                        k.to_lowercase(),
                        v.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
                    )
                })
                .collect(),
        }
    }
    fn build(self, g: &mut Graph) -> Result<Handle> {
        let mut layers = Vec::new();
        for (material, n) in self.layers {
            let material = g.s.text_node(&material);
            layers.push(g.s.object(
                "org.pepsoft.minecraft.SuperflatPreset$Layer",
                &[
                    ("materialName", Ref(material)),
                    ("thickness", Number(n.into())),
                ],
            ));
        }
        let layers = g.s.append_node(Node::Objects(layers, Handle::default()));
        let mut structures = Vec::new();
        for (key, params) in self.structures {
            let ty = g.get(&format!("structure.{}", key.to_ascii_uppercase()))?;
            let pairs = params
                .into_iter()
                .map(|(k, v)| (g.s.text_node(&k), g.s.text_node(&v)))
                .collect();
            structures.push((ty, g.s.map_node(pairs)));
        }
        let structures = g.s.map_node(structures);
        let name = self.name.map(|n| g.s.text_node(&n)).unwrap_or_default();
        Ok(g.s.object(
            "org.pepsoft.minecraft.SuperflatPreset",
            &[
                ("biome", Number(self.biome.into())),
                ("biomeName", Ref(name)),
                ("layers", Ref(layers)),
                ("structuresMap", Ref(structures)),
                ("features", Number(self.features.into())),
                ("lakes", Number(self.lakes.into())),
            ],
        ))
    }
}

pub fn flat_conversion(method: &str, value: &Value) -> Result<Value> {
    if method == "parse" {
        let preset = value
            .as_str()
            .and_then(Preset::from_v3)
            .ok_or("Invalid Superflat preset")?;
        return Ok(json!(preset));
    }
    let flat: Flat = serde_json::from_value(value.clone())?;
    let p = flat.preset();
    let (name, settings) = match method {
        "legacy" => return Ok(json!(p.legacy_string())),
        "1.15" => ("generatorOptions", p.compound()),
        "1.18" => ("settings", p.modern_settings()),
        _ => return Err("unknown preset conversion".into()),
    };
    let mut s = Stream::empty();
    let h = s.jnbt_node(name, &settings);
    let mut tag = Tag::read(&s, h, 0)?;
    if let TagValue::Compound(fields) = &mut tag.data {
        if let Some((
            _,
            Tag {
                data: TagValue::List { element, .. },
                ..
            },
        )) = fields.iter_mut().find(|(k, _)| k == "layers")
        {
            *element = "Compound".into();
        }
    }
    Ok(json!(tag))
}

pub fn biome_id(name: &str, modern: bool) -> i32 {
    (0..=254)
        .find(|&id| {
            if modern {
                crate::mc118::modern_id(id as u8) == Some(name)
            } else {
                crate::mc115::biome_name(id).eq_ignore_ascii_case(name)
            }
        })
        .unwrap_or(1)
}

pub(super) fn build(s: &mut Stream, v: &Value) -> Result<Handle> {
    let kind = v["kind"].as_str().ok_or("missing generator type")?;
    let ty = s.text_node(kind);
    if let Some(seed) = v["seed"].as_str() {
        return Ok(s.object(
            "org.pepsoft.minecraft.SeededGenerator",
            &[("type", Ref(ty)), ("seed", Number(seed.parse()?))],
        ));
    }
    let mut g = Graph::new(&Stream::empty(), vec![], &Default::default())?;
    let (class, settings) = match kind {
        "FLAT" if v["settings"].is_null() => ("SuperflatGenerator", Handle::default()),
        "FLAT" => (
            "SuperflatGenerator",
            serde_json::from_value::<Flat>(v["settings"].clone())?.build(&mut g)?,
        ),
        "CUSTOM" => (
            "CustomGenerator",
            if v["settings"].is_null() {
                Handle::default()
            } else {
                serde_json::from_value::<Tag>(v["settings"].clone())?.build(&mut g)?
            },
        ),
        "UNKNOWN" => ("MapGenerator$1", Handle::default()),
        _ => return Err("invalid generator".into()),
    };
    let settings = s.import_graph(&g.s, settings)?;
    let name = v["name"]
        .as_str()
        .map(|n| s.text_node(n))
        .unwrap_or_default();
    Ok(s.object(
        &format!("org.pepsoft.minecraft.{class}"),
        &[
            ("type", Ref(ty)),
            ("settings", Ref(settings)),
            ("name", Ref(name)),
        ],
    ))
}

fn read(s: &Stream, h: Handle, kind: &str, seed: i64) -> Result<Value> {
    let settings = s.reference(h, "settings");
    Ok(match kind {
        "UNKNOWN" => json!({"kind":kind}),
        "FLAT" if s.number(h, "seed").is_none() => {
            let preset = if settings == Handle::default() {
                None
            } else {
                Some(Preset::read(s, h, true)?)
            };
            json!({"kind":kind,"settings":preset})
        }
        "CUSTOM" if s.number(h, "seed").is_none() => {
            let tag = if settings == Handle::default() {
                None
            } else {
                Some(Tag::read(s, settings, 0)?)
            };
            json!({"kind":kind,"name":s.string_field(h,"name"),"settings":tag})
        }
        _ => json!({"kind":kind,"seed":seed.to_string()}),
    })
}
pub fn config_generator(s: &Stream, h: Handle, platform_id: &str) -> Result<Value> {
    let g = s.reference(h, "defaultGeneratorObj");
    let kind = s
        .string_field(g, "type")
        .or_else(|| s.string_field(h, "defaultGenerator"))
        .unwrap_or("LARGE_BIOMES");
    if s.int(h, "version", 27) < 21 {
        let platform = super::platform::Platform::get(platform_id)?;
        if kind == "DEFAULT"
            && platform
                .supported_generators
                .iter()
                .any(|k| k == "LARGE_BIOMES")
        {
            return Ok(json!({"kind":"LARGE_BIOMES","seed":"27594263"}));
        }
        if kind == "FLAT" && g == Handle::default() {
            let settings = s
                .string_field(h, "defaultGeneratorOptions")
                .and_then(Preset::from_v3)
                .unwrap_or_else(|| Preset::default_for(platform.export_version()));
            return Ok(json!({"kind":kind,"settings":settings}));
        }
    }
    read(s, g, kind, s.number(g, "seed").unwrap_or(27594263))
}
impl World2 {
    pub fn script_generator(&self, a: &Anchor) -> Result<Value> {
        let p = self.dimensions.get(a).ok_or("missing dimension")?;
        let (kind, seed, h) = self.generator_settings(a.dim, p);
        if h == Handle::default()
            && (a.role != "DETAIL"
                || self.stream.int(p.source, "scriptDimension", 0) != 0
                || self.stream.int(p.source, "scriptGenerator", 0) != 0)
        {
            return Ok(Value::Null);
        }
        if h == Handle::default() && kind == "FLAT" {
            return Ok(
                json!({"kind":kind,"settings":Preset::load(self,h,self.export_version()?)?}),
            );
        }
        read(&self.stream, h, kind, seed)
    }
    pub fn set_script_generator(&mut self, a: &Anchor, v: &Value) -> Result<()> {
        let source = self.dimensions.get(a).ok_or("missing dimension")?.source;
        let h = if v.is_null() {
            Handle::default()
        } else {
            build(&mut self.stream, v)?
        };
        self.stream.set_field(source, "generator", Ref(h))?;
        self.stream.set_field(source, "scriptGenerator", Number(1))
    }
}
