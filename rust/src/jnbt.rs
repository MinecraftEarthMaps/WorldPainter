// SPDX-License-Identifier: GPL-3.0-or-later
//! Convert org.jnbt tags embedded in WorldPainter object streams into Anvil NBT.
use crate::{
    anvil::Result,
    object_stream::{Handle, Node, Stream},
};
use fastnbt::{ByteArray, IntArray, LongArray, Tag, Value};
use serde::{Deserialize, Serialize};

/// fastnbt::Value retains the elements but loses the type of an empty list.
/// Carry the type alongside each entity through clones, inversions and disk fixups.
/// Paths are relative to the entity, so sorting or deduplicating entities is safe.
#[derive(Clone, Serialize, Deserialize)]
pub struct TypedTag {
    pub value: Value,
    pub(crate) empty_lists: Vec<EmptyList>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct EmptyList {
    path: Vec<String>,
    kind: i8,
}

impl EmptyList {
    pub(crate) fn compounds(types: &mut Vec<Self>, path: &[&str]) {
        let path: Vec<_> = path.iter().map(|s| s.to_string()).collect();
        let index = types.partition_point(|v| v.path < path);
        types.insert(
            index,
            Self {
                path,
                kind: Tag::Compound as i8,
            },
        );
    }
}

impl From<Value> for TypedTag {
    fn from(value: Value) -> Self {
        Self {
            value,
            empty_lists: Vec::new(),
        }
    }
}

impl Stream {
    pub fn nbt(&self, h: Handle) -> Result<Value> {
        Ok(self.typed_tag(h)?.value)
    }
    pub(crate) fn typed_tag(&self, h: Handle) -> Result<TypedTag> {
        let mut empty_lists = Vec::new();
        let value = self.nbt_at(h, &[], &mut empty_lists)?;
        Ok(TypedTag { value, empty_lists })
    }
    // Embedded generators use paths relative to the containing level file.
    pub(crate) fn nbt_at(
        &self,
        h: Handle,
        prefix: &[&str],
        types: &mut Vec<EmptyList>,
    ) -> Result<Value> {
        let mut path = prefix.iter().map(|s| s.to_string()).collect();
        let value = self.tag(h, &mut path, types)?;
        // Keep the path index sorted even when several generators share a file.
        types.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(value)
    }
    fn tag(&self, h: Handle, path: &mut Vec<String>, types: &mut Vec<EmptyList>) -> Result<Value> {
        let depth = path.len();
        if depth >= 96 {
            return Err("excessively nested JNBT object".into());
        }
        let value = self.reference(h, "value");
        let n = || self.number(h, "value").ok_or("missing JNBT number");
        Ok(
            match self.class_name(h).and_then(|c| c.strip_prefix("org.jnbt.")) {
                Some("ByteTag") => Value::Byte(n()? as i8),
                Some("ShortTag") => Value::Short(n()? as i16),
                Some("IntTag") => Value::Int(n()? as i32),
                Some("LongTag") => Value::Long(n()?),
                Some("FloatTag") => Value::Float(self.real(h, "value", 0.) as f32),
                Some("DoubleTag") => Value::Double(self.real(h, "value", 0.)),
                Some("StringTag") => {
                    Value::String(self.text(value).ok_or("missing JNBT text")?.into())
                }
                Some("ListTag") => {
                    let items = self.list(value)?;
                    if items.is_empty() {
                        let class = self.reference(h, "type");
                        let kind = match self.class_name(class).or_else(|| self.text(class)) {
                            Some("org.jnbt.ByteTag") => Tag::Byte,
                            Some("org.jnbt.ShortTag") => Tag::Short,
                            Some("org.jnbt.IntTag") => Tag::Int,
                            Some("org.jnbt.LongTag") => Tag::Long,
                            Some("org.jnbt.FloatTag") => Tag::Float,
                            Some("org.jnbt.DoubleTag") => Tag::Double,
                            Some("org.jnbt.ByteArrayTag") => Tag::ByteArray,
                            Some("org.jnbt.StringTag") => Tag::String,
                            Some("org.jnbt.ListTag") => Tag::List,
                            Some("org.jnbt.CompoundTag") => Tag::Compound,
                            Some("org.jnbt.IntArrayTag") => Tag::IntArray,
                            Some("org.jnbt.LongArrayTag") => Tag::LongArray,
                            _ => Tag::End,
                        };
                        if kind != Tag::End {
                            types.push(EmptyList {
                                path: path.clone(),
                                kind: kind as i8,
                            });
                        }
                    }
                    let mut list = Vec::with_capacity(items.len());
                    for (i, item) in items.into_iter().enumerate() {
                        path.push(i.to_string());
                        list.push(self.tag(item, path, types)?);
                        path.pop();
                    }
                    Value::List(list)
                }
                Some("CompoundTag") => {
                    let mut fields = std::collections::HashMap::new();
                    for (k, v) in self.entries(value)? {
                        path.push(self.text(k).ok_or("invalid JNBT key")?.to_owned());
                        let field = self.tag(v, path, types)?;
                        fields.insert(path.pop().unwrap(), field);
                    }
                    Value::Compound(fields)
                }
                Some("ByteArrayTag" | "IntArrayTag" | "LongArrayTag") => match self.node(value) {
                    Node::PrimitiveArray(b'B', buf, _) => {
                        Value::ByteArray(ByteArray::new(buf.iter().map(|&b| b as i8).collect()))
                    }
                    Node::PrimitiveArray(b'I', buf, _) => Value::IntArray(IntArray::new(
                        buf.chunks_exact(4)
                            .map(|b| i32::from_be_bytes(b.try_into().unwrap()))
                            .collect(),
                    )),
                    Node::PrimitiveArray(b'J', buf, _) => Value::LongArray(LongArray::new(
                        buf.chunks_exact(8)
                            .map(|b| i64::from_be_bytes(b.try_into().unwrap()))
                            .collect(),
                    )),
                    _ => return Err("invalid JNBT array".into()),
                },
                other => return Err(format!("unrecognised JNBT class {other:?}").into()),
            },
        )
    }
}

// Write only the containers along a typed list's path ourselves. All
// primitive payloads, arrays and unaffected branches use fastnbt as usual.
impl TypedTag {
    pub(crate) fn write_payload(&self, out: &mut Vec<u8>) -> Result<()> {
        if !matches!(self.value, Value::Compound(_)) {
            return Err("expected NBT compound".into());
        }
        self.container(out, &self.value, &mut Vec::new())
    }

    fn first_below(&self, path: &[String]) -> Option<&EmptyList> {
        let i = self
            .empty_lists
            .partition_point(|v| v.path.as_slice() < path);
        self.empty_lists.get(i).filter(|v| v.path.starts_with(path))
    }

    fn container(&self, out: &mut Vec<u8>, value: &Value, path: &mut Vec<String>) -> Result<()> {
        match value {
            Value::Compound(fields) => {
                if self.first_below(path).is_none() {
                    return compound_payload(out, fields);
                }
                let mut ordinary = std::collections::HashMap::new();
                for (key, field) in fields {
                    path.push(key.clone());
                    if self.first_below(path).is_some() {
                        let kind = match field {
                            Value::Compound(_) => Tag::Compound,
                            Value::List(_) => Tag::List,
                            _ => return Err("invalid JNBT list path".into()),
                        };
                        out.push(kind as u8);
                        let name = cesu8::to_java_cesu8(key);
                        out.extend_from_slice(&u16::try_from(name.len())?.to_be_bytes());
                        out.extend_from_slice(&name);
                        self.container(out, field, path)?;
                    } else {
                        ordinary.insert(key, field);
                    }
                    path.pop();
                }
                compound_payload(out, &ordinary)?;
            }
            Value::List(items) => {
                let kind = match items.first() {
                    None => self
                        .first_below(path)
                        .filter(|v| v.path == *path)
                        .map_or(Tag::End as u8, |v| v.kind as u8),
                    Some(Value::Compound(_)) => Tag::Compound as u8,
                    Some(Value::List(_)) => Tag::List as u8,
                    // A list of lists may have a non-empty primitive sibling.
                    Some(_) => {
                        let single = std::collections::HashMap::from([("", value)]);
                        let bytes = fastnbt::to_bytes(&single)?;
                        // Skip root and field headers and the root end tag.
                        out.extend_from_slice(&bytes[6..bytes.len() - 1]);
                        return Ok(());
                    }
                };
                out.push(kind);
                out.extend_from_slice(&i32::try_from(items.len())?.to_be_bytes());
                for (i, child) in items.iter().enumerate() {
                    path.push(i.to_string());
                    self.container(out, child, path)?;
                    path.pop();
                }
            }
            _ => return Err("expected compound or nested list".into()),
        }
        Ok(())
    }
}

// fastnbt emits an unnamed root compound. Remove its tag and zero-length
// name when writing an embedded payload, retaining the compound's TAG_End.
fn compound_payload(out: &mut Vec<u8>, fields: &impl Serialize) -> Result<()> {
    let start = out.len();
    fastnbt::to_writer(&mut *out, fields)?;
    out.drain(start..start + 3);
    Ok(())
}
