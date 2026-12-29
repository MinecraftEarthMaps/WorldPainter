// SPDX-License-Identifier: GPL-3.0-or-later
//! Convert org.jnbt tags embedded in WorldPainter object streams into Anvil NBT.
use crate::{
    anvil::Result,
    object_stream::{Handle, Node, Stream},
};
use fastnbt::{ByteArray, IntArray, LongArray, Value};
impl Stream {
    pub fn list(&self, mut h: Handle) -> Result<Vec<Handle>> {
        for _ in 0..32 {
            match self.class_name(h) {
                Some(
                    "java.util.Collections$UnmodifiableList"
                    | "java.util.Collections$UnmodifiableRandomAccessList"
                    | "java.util.Collections$SynchronizedList",
                ) => h = self.reference(h, "list"),
                Some("java.util.Arrays$ArrayList") => h = self.reference(h, "a"),
                Some("java.util.Collections$SingletonList") => {
                    return Ok(vec![self.reference(h, "element")])
                }
                Some("com.google.common.collect.ImmutableList$SerializedForm") => {
                    h = self.reference(h, "elements")
                }
                _ => return Ok(self.elements(h).collect()),
            }
        }
        Err("cyclic or excessively nested list wrapper".into())
    }
    pub fn nbt(&self, h: Handle) -> Result<Value> {
        self.tag(h, 0)
    }
    fn tag(&self, h: Handle, depth: u8) -> Result<Value> {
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
                Some("ListTag") => Value::List(
                    self.list(value)?
                        .into_iter()
                        .map(|v| self.tag(v, depth + 1))
                        .collect::<Result<_>>()?,
                ),
                Some("CompoundTag") => Value::Compound(
                    self.entries(value)?
                        .into_iter()
                        .map(|(k, v)| {
                            Ok((
                                self.text(k).ok_or("invalid JNBT key")?.into(),
                                self.tag(v, depth + 1)?,
                            ))
                        })
                        .collect::<Result<_>>()?,
                ),
                Some("ByteArrayTag" | "IntArrayTag" | "LongArrayTag") => match self.node(value) {
                    Node::PrimitiveArray(b'B', buf) => {
                        Value::ByteArray(ByteArray::new(buf.iter().map(|&b| b as i8).collect()))
                    }
                    Node::PrimitiveArray(b'I', buf) => Value::IntArray(IntArray::new(
                        buf.chunks_exact(4)
                            .map(|b| i32::from_be_bytes(b.try_into().unwrap()))
                            .collect(),
                    )),
                    Node::PrimitiveArray(b'J', buf) => Value::LongArray(LongArray::new(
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
