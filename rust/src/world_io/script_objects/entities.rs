// SPDX-License-Identifier: GPL-3.0-or-later
//! Script-visible WPObject entity lists. Keep the tag kind separate from
//! its value. JavaScript numbers cannot represent arbitrary NBT longs.
use super::*;
use crate::object_stream::Field::Float;
use std::collections::HashSet;

const BO3: &str = "org.pepsoft.worldpainter.layers.bo2.Bo3Object";
const ENTITY: &str = "org.pepsoft.minecraft.Entity";
const TILE: &str = "org.pepsoft.minecraft.TileEntity";

#[derive(Serialize, Deserialize)]
pub struct Entity {
    class: String,
    tag: Tag,
    relative: Option<[f64; 3]>,
    // When editing an existing entry, keep the original entity subclass.
    original: Option<usize>,
}

#[derive(Serialize, Deserialize)]
struct Tag(String, Data);
#[derive(Serialize, Deserialize)]
enum Data {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(String),
    Float(String),
    Double(String),
    String(String),
    ByteArray(Vec<i8>),
    IntArray(Vec<i32>),
    LongArray(Vec<String>),
    List(String, Vec<Tag>),
    Compound(Vec<(String, Tag)>),
}

fn kind(s: &Stream, h: Handle) -> Option<&str> {
    s.class_name(h)
        .or_else(|| s.text(h))?
        .strip_prefix("org.jnbt.")?
        .strip_suffix("Tag")
}

impl Tag {
    fn read(s: &Stream, h: Handle, depth: usize) -> Result<Self> {
        if depth >= 96 {
            return Err("excessively nested JNBT object".into());
        }
        let name = s.string_field(h, "name").unwrap_or_default().to_owned();
        let v = s.reference(h, "value");
        let number = || s.number(h, "value").ok_or("missing JNBT number");
        let data = match kind(s, h).ok_or("invalid entity tag")? {
            "Byte" => Data::Byte(number()? as i8),
            "Short" => Data::Short(number()? as i16),
            "Int" => Data::Int(number()? as i32),
            "Long" => Data::Long(number()?.to_string()),
            "Float" => Data::Float((s.real(h, "value", 0.) as f32).to_string()),
            "Double" => Data::Double(s.real(h, "value", 0.).to_string()),
            "String" => Data::String(s.text(v).ok_or("missing JNBT string")?.into()),
            "ByteArray" => Data::ByteArray(
                s.array(h, "value", b'B')?
                    .iter()
                    .map(|n| *n as i8)
                    .collect(),
            ),
            "IntArray" => Data::IntArray(
                s.array(h, "value", b'I')?
                    .chunks_exact(4)
                    .map(|n| i32::from_be_bytes(n.try_into().unwrap()))
                    .collect(),
            ),
            "LongArray" => Data::LongArray(
                s.array(h, "value", b'J')?
                    .chunks_exact(8)
                    .map(|n| i64::from_be_bytes(n.try_into().unwrap()).to_string())
                    .collect(),
            ),
            "List" => {
                let list = s.list(v)?;
                let ty = kind(s, s.reference(h, "type"))
                    .or_else(|| list.first().and_then(|&x| kind(s, x)))
                    .unwrap_or("Byte");
                Data::List(
                    ty.into(),
                    list.into_iter()
                        .map(|x| Self::read(s, x, depth + 1))
                        .collect::<Result<_>>()?,
                )
            }
            "Compound" => Data::Compound(
                s.entries(v)?
                    .into_iter()
                    .map(|(k, t)| {
                        Ok((
                            s.text(k).ok_or("missing tag name")?.into(),
                            Self::read(s, t, depth + 1)?,
                        ))
                    })
                    .collect::<Result<_>>()?,
            ),
            _ => return Err("unknown JNBT tag".into()),
        };
        Ok(Self(name, data))
    }
    fn write(&self, s: &mut Stream) -> Result<Handle> {
        let name = s.text_node(&self.0);
        let (ty, value) = match &self.1 {
            Data::Byte(v) => ("Byte", Number((*v).into())),
            Data::Short(v) => ("Short", Number((*v).into())),
            Data::Int(v) => ("Int", Number((*v).into())),
            Data::Long(v) => ("Long", Number(v.parse()?)),
            Data::Float(v) => ("Float", Float(v.parse::<f32>()?.into())),
            Data::Double(v) => ("Double", Float(v.parse()?)),
            Data::String(v) => ("String", Ref(s.text_node(v))),
            Data::ByteArray(a) => (
                "ByteArray",
                Ref(s.append_node(Node::PrimitiveArray(
                    b'B',
                    a.iter().map(|n| *n as u8).collect(),
                    Handle::default(),
                ))),
            ),
            Data::IntArray(a) => (
                "IntArray",
                Ref(s.append_node(Node::PrimitiveArray(
                    b'I',
                    a.iter().flat_map(|v| v.to_be_bytes()).collect(),
                    Handle::default(),
                ))),
            ),
            Data::LongArray(a) => {
                let mut bytes = Vec::with_capacity(a.len() * 8);
                for n in a {
                    bytes.extend(n.parse::<i64>()?.to_be_bytes());
                }
                (
                    "LongArray",
                    Ref(s.append_node(Node::PrimitiveArray(b'J', bytes, Handle::default()))),
                )
            }
            Data::List(element, items) => {
                if !matches!(
                    element.as_str(),
                    "Byte"
                        | "Short"
                        | "Int"
                        | "Long"
                        | "Float"
                        | "Double"
                        | "String"
                        | "ByteArray"
                        | "IntArray"
                        | "LongArray"
                        | "List"
                        | "Compound"
                ) {
                    return Err("invalid list element type".into());
                }
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    let h = item.write(s)?;
                    if kind(s, h) != Some(element.as_str()) {
                        return Err("mixed JNBT list types".into());
                    }
                    values.push(h);
                }
                let list = s.append_node(Node::Objects(values, Handle::default()));
                let class = s.text_node(&format!("org.jnbt.{element}Tag"));
                return Ok(s.object(
                    "org.jnbt.ListTag",
                    &[
                        ("name", Ref(name)),
                        ("value", Ref(list)),
                        ("type", Ref(class)),
                    ],
                ));
            }
            Data::Compound(items) => {
                let entries = items
                    .iter()
                    .map(|(k, v)| Ok((s.text_node(k), v.write(s)?)))
                    .collect::<Result<_>>()?;
                ("Compound", Ref(s.map_node(entries)))
            }
        };
        Ok(s.object(
            &format!("org.jnbt.{ty}Tag"),
            &[("name", Ref(name)), ("value", value)],
        ))
    }
}

fn field(tile: bool) -> &'static str {
    if tile {
        "tileEntities"
    } else {
        "entities"
    }
}

impl ScriptModel {
    /// The public Schematic and Schem constructors accept a JNBT compound
    /// directly. Reuse the same tag type checks and parsers as the file path.
    pub fn from_compound(
        format: &str,
        name: &str,
        encoded: serde_json::Value,
    ) -> Result<(Self, Info)> {
        let tag: Tag = serde_json::from_value(encoded)?;
        let mut stream = Stream::empty();
        let h = tag.write(&mut stream)?;
        let value = stream.nbt(h)?;
        match (format, value) {
            ("schematic", v) => Self::schematic(None, name, v),
            ("schem", fastnbt::Value::Compound(root)) => Self::schem(None, name, root),
            _ => Err("expected schematic compound tag".into()),
        }
    }

    pub fn entities(&self, tile: bool) -> Result<Option<Vec<Entity>>> {
        let s = &self.source;
        let h = self.root;
        let list = s.reference(h, field(tile));
        let bo3 = tile && s.class_name(h) == Some(BO3);
        let mut origin = [0; 3];
        let items = if list != Handle::default() {
            s.list(list)?
        } else if bo3 {
            // Bo3Object builds a transient list of clones in object coordinates.
            origin = ["x", "z", "y"].map(|k| s.int(s.reference(h, "origin"), k, 0));
            let mut out = Vec::new();
            for (_, block) in s.entries(s.reference(h, "blocks"))? {
                let random = s.reference(block, "randomBlocks");
                let mut seen = HashSet::new();
                let specs = if random == Handle::default() {
                    vec![block]
                } else {
                    s.list(random)?
                };
                for spec in specs {
                    let t = s.reference(spec, "tileEntity");
                    if t != Handle::default() && seen.insert(t) {
                        out.push(t);
                    }
                }
            }
            out
        } else {
            return Ok(None);
        };
        if bo3 && items.is_empty() {
            return Ok(None);
        }
        let mut result = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            let mut tag = Tag::read(s, s.reference(item, "tag"), 0)?;
            let Data::Compound(entries) = &mut tag.1 else {
                return Err("entity requires compound tag".into());
            };
            if origin != [0; 3] {
                for (key, d) in ["x", "y", "z"].into_iter().zip(origin) {
                    if let Some((_, Tag(_, Data::Int(n)))) =
                        entries.iter_mut().find(|(k, _)| k == key)
                    {
                        *n = n.wrapping_add(d);
                    } else {
                        entries.push((key.into(), Tag(key.into(), Data::Int(d))));
                    }
                }
            }
            let relative = if tile {
                None
            } else if s.class_name(h) == Some("org.pepsoft.worldpainter.layers.bo2.Schematic")
                && s.int(h, "version", 0) < 2
            {
                let mut pos = [0.; 3];
                if let Some((_, Tag(_, Data::List(_, coords)))) =
                    entries.iter().find(|(k, _)| k == "Pos")
                {
                    for (n, c) in pos.iter_mut().zip(coords) {
                        if let Data::Double(v) = &c.1 {
                            *n = v.parse()?;
                        }
                    }
                }
                Some(pos)
            } else if s.reference(item, "relPos") != Handle::default() {
                let b = s.array(item, "relPos", b'D')?;
                if b.len() != 24 {
                    return Err("invalid entity relative position".into());
                }
                Some([0, 1, 2].map(|i| f64::from_be_bytes(b[8 * i..8 * i + 8].try_into().unwrap())))
            } else {
                None
            };
            result.push(Entity {
                class: s
                    .class_name(item)
                    .unwrap_or(if tile { TILE } else { ENTITY })
                    .into(),
                tag,
                relative,
                original: Some(i),
            });
        }
        Ok(Some(result))
    }
}

pub(super) fn replace(s: &mut Stream, h: Handle, tile: bool, items: &[Entity]) -> Result<()> {
    let old = s.list(s.reference(h, field(tile)))?;
    let mut list = Vec::with_capacity(items.len());
    for item in items {
        if !matches!(item.tag.1, Data::Compound(_)) {
            return Err("entity requires compound tag".into());
        }
        let entity = if let Some(&original) = item.original.and_then(|i| old.get(i)) {
            s.copy_object(original)?
        } else {
            let class = match (tile, item.class.as_str()) {
                (true, TILE | "org.pepsoft.minecraft.Chest" | "org.pepsoft.minecraft.Sign")
                | (
                    false,
                    ENTITY
                    | "org.pepsoft.minecraft.Mob"
                    | "org.pepsoft.minecraft.Player"
                    | "org.pepsoft.minecraft.Painting"
                    | "org.pepsoft.minecraft.Villager",
                ) => item.class.as_str(),
                _ => return Err("invalid WPObject entity type".into()),
            };
            s.object(class, &[])
        };
        let tag = item.tag.write(s)?;
        s.set_field(entity, "tag", Ref(tag))?;
        if !tile {
            let rel = item
                .relative
                .map(|pos| {
                    s.append_node(Node::PrimitiveArray(
                        b'D',
                        pos.iter().flat_map(|v| v.to_be_bytes()).collect(),
                        Handle::default(),
                    ))
                })
                .unwrap_or_default();
            s.set_field(entity, "relPos", Ref(rel))?;
        }
        list.push(entity);
    }
    // readObject normally performs this upgrade before scripts run. An
    // edited relPos must no longer be replaced by the absolute Pos tag.
    if !tile
        && s.class_name(h) == Some("org.pepsoft.worldpainter.layers.bo2.Schematic")
        && s.int(h, "version", 0) < 2
    {
        if s.int(h, "version", 0) < 1
            && !s
                .entries(s.reference(h, "attributes"))?
                .iter()
                .any(|&(k, _)| s.text(k) == Some("WPObject.leafDecay"))
        {
            Edit::Attribute("leafDecay".into(), Some(2)).apply(s, h)?;
        }
        s.set_field(h, "version", Number(2))?;
    }
    let list = s.append_node(Node::Objects(list, Handle::default()));
    s.set_field(h, field(tile), Ref(list))
}
