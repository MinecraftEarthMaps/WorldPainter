// SPDX-License-Identifier: GPL-3.0-or-later
//! Values in World2 and Dimension attribute maps. References are local to a
//! single value, never raw arena handles supplied by a script. Zero is null.
use super::{
    schema::Graph,
    Field::{Float, Number},
    *,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value")]
pub(crate) enum Item {
    Text(String),
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Integer(i32),
    Long(String),
    Single(String),
    Double(String),
    File(String),
    Point(i32, i32),
    UUID(String),
    Primitive(char, Vec<u8>),
    Array(Vec<usize>),
    List(Vec<usize>),
    Set(Vec<usize>),
    Map(Vec<(usize, usize)>),
}

impl Stream {
    pub(crate) fn attribute_items(&self, root: Handle) -> Result<Vec<Item>> {
        if root == Handle::default() {
            return Ok(vec![]);
        }
        let mut handles = vec![root];
        let mut positions = HashMap::from([(root, 1usize), (Handle::default(), 0)]);
        let mut result = Vec::new();
        while result.len() < handles.len() {
            let h = handles[result.len()];
            let mut index = |child| {
                *positions.entry(child).or_insert_with(|| {
                    handles.push(child);
                    handles.len()
                })
            };
            let class = self.class_name(h).unwrap_or("");
            let int = || self.number(h, "value").ok_or("missing boxed integer value");
            let item = match self.node(h) {
                Node::Text(s) => Item::Text(s.clone()),
                Node::Objects(items, _) => Item::Array(items.iter().copied().map(index).collect()),
                Node::PrimitiveArray(kind, bytes, _) if b"BSIJFD".contains(kind) => {
                    Item::Primitive(*kind as char, bytes.clone())
                }
                _ => match class {
                    "java.lang.Boolean" => Item::Boolean(int()? != 0),
                    "java.lang.Byte" => Item::Byte(int()? as i8),
                    "java.lang.Short" => Item::Short(int()? as i16),
                    "java.lang.Integer" => Item::Integer(int()? as i32),
                    "java.lang.Long" => Item::Long(int()?.to_string()),
                    "java.lang.Float" => {
                        Item::Single((self.real(h, "value", 0.) as f32).to_string())
                    }
                    "java.lang.Double" => Item::Double(self.real(h, "value", 0.).to_string()),
                    "java.io.File" => {
                        Item::File(self.string_field(h, "path").ok_or("missing path")?.into())
                    }
                    "java.awt.Point" => Item::Point(self.int(h, "x", 0), self.int(h, "y", 0)),
                    "java.util.UUID" => Item::UUID(
                        uuid::Uuid::from_u64_pair(
                            self.number(h, "mostSigBits").unwrap_or(0) as u64,
                            self.number(h, "leastSigBits").unwrap_or(0) as u64,
                        )
                        .to_string(),
                    ),
                    "java.util.HashMap"
                    | "java.util.LinkedHashMap"
                    | "java.util.TreeMap"
                    | "java.util.Collections$SingletonMap"
                    | "java.util.Collections$EmptyMap" => Item::Map(
                        self.entries(h)?
                            .into_iter()
                            .map(|(k, v)| (index(k), index(v)))
                            .collect(),
                    ),
                    "java.util.HashSet"
                    | "java.util.LinkedHashSet"
                    | "java.util.TreeSet"
                    | "java.util.Collections$SingletonSet"
                    | "java.util.Collections$EmptySet" => {
                        Item::Set(self.set_elements(h)?.into_iter().map(index).collect())
                    }
                    "java.util.ArrayList"
                    | "java.util.LinkedList"
                    | "java.util.Arrays$ArrayList"
                    | "java.util.Collections$SingletonList"
                    | "java.util.Collections$EmptyList" => {
                        Item::List(self.list(h)?.into_iter().map(index).collect())
                    }
                    _ => return Err(format!("unsupported script attribute class {class}").into()),
                },
            };
            result.push(item);
        }
        Ok(result)
    }

    pub(crate) fn import_attribute(&mut self, items: Vec<Item>) -> Result<Handle> {
        if items.is_empty() {
            return Ok(Handle::default());
        }
        let mut g = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        // Allocate every slot before filling containers so repeated and
        // cyclic collection references survive a save/load round trip.
        let slots: Vec<_> = std::iter::once(Handle::default())
            .chain(items.iter().map(|_| g.s.append_node(Node::Null)))
            .collect();
        let lookup = |id: usize| slots.get(id).copied().ok_or("invalid attribute reference");
        let refs = |ids: Vec<usize>| {
            ids.into_iter()
                .map(lookup)
                .collect::<std::result::Result<Vec<_>, _>>()
        };
        for (slot, item) in slots.iter().skip(1).zip(items) {
            let h = match item {
                Item::Text(s) => g.text(&s),
                Item::Boolean(v) => {
                    g.object("java.lang.Boolean", &[("value", Number(v.into()))])?
                }
                Item::Byte(v) => g.object("java.lang.Byte", &[("value", Number(v.into()))])?,
                Item::Short(v) => g.object("java.lang.Short", &[("value", Number(v.into()))])?,
                Item::Integer(v) => {
                    g.object("java.lang.Integer", &[("value", Number(v.into()))])?
                }
                Item::Long(v) => g.object("java.lang.Long", &[("value", Number(v.parse()?))])?,
                Item::Single(v) => g.object(
                    "java.lang.Float",
                    &[("value", Float(v.parse::<f32>()?.into()))],
                )?,
                Item::Double(v) => g.object("java.lang.Double", &[("value", Float(v.parse()?))])?,
                Item::File(path) => {
                    let path = g.text(&path);
                    g.file(path)?
                }
                Item::Point(x, y) => g.object(
                    "java.awt.Point",
                    &[("x", Number(x.into())), ("y", Number(y.into()))],
                )?,
                Item::UUID(text) => {
                    let (hi, lo) = uuid::Uuid::parse_str(&text)?.as_u64_pair();
                    g.object(
                        "java.util.UUID",
                        &[
                            ("mostSigBits", Number(hi as i64)),
                            ("leastSigBits", Number(lo as i64)),
                        ],
                    )?
                }
                Item::Primitive(code, bytes) => {
                    if !matches!(code, 'B' | 'S' | 'I' | 'J' | 'F' | 'D')
                        || bytes.len() % width(code as u8)? != 0
                    {
                        return Err("invalid attribute array".into());
                    }
                    g.array(code as u8, bytes)?
                }
                Item::Array(ids) => g.objects("[Ljava.lang.Object;", refs(ids)?)?,
                Item::List(ids) => g.list(refs(ids)?)?,
                Item::Set(ids) => g.ordered_set(refs(ids)?)?,
                Item::Map(pairs) => g.map(
                    pairs
                        .into_iter()
                        .map(|(k, v)| Ok((lookup(k)?, lookup(v)?)))
                        .collect::<Result<_>>()?,
                )?,
            };
            g.s.nodes.swap(slot.0, h.0);
        }
        self.import_graph(&g.s, slots[1])
    }
}
