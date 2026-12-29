// SPDX-License-Identifier: GPL-3.0-or-later
//! Java Object Serialization, stream protocol version 2. Wire handles are
//! assigned at the positions specified by ObjectOutputStream, so cyclic
//! dimension/world graphs and shared custom layers keep their identity.
use super::*;
use std::io::Write;

/// Primitive array data borrowed from live tiles while a project is saved.
/// The graph holds ordinary array handles so references and class descriptors
/// keep ObjectOutputStream order. Only the payload is supplied at write time.
#[derive(Clone, Copy)]
pub(crate) enum ArrayView<'a> {
    Bytes(&'a [u8]),
    Shorts(&'a [u16]),
    Ints(&'a [i32]),
    BitSet(&'a [u8]),
}
impl ArrayView<'_> {
    pub(crate) fn kind(self) -> u8 {
        match self {
            Self::Bytes(_) => b'B',
            Self::Shorts(_) => b'S',
            Self::Ints(_) => b'I',
            Self::BitSet(_) => b'J',
        }
    }
    fn write(self, out: &mut impl Write, scratch: &mut Vec<u8>) -> Result<()> {
        scratch.clear();
        match self {
            Self::Bytes(bytes) => return Ok(out.write_all(bytes)?),
            Self::Shorts(values) => scratch.extend(values.iter().flat_map(|n| n.to_be_bytes())),
            Self::Ints(values) => scratch.extend(values.iter().flat_map(|n| n.to_be_bytes())),
            Self::BitSet(bytes) => {
                scratch.extend_from_slice(bytes);
                for word in scratch.chunks_exact_mut(8) {
                    word.reverse();
                }
            }
        }
        out.write_all(scratch)?;
        Ok(())
    }
    fn len(self) -> Result<usize> {
        match self {
            Self::Bytes(v) => Ok(v.len()),
            Self::Shorts(v) => Ok(v.len()),
            Self::Ints(v) => Ok(v.len()),
            Self::BitSet(v) if v.len() % 8 == 0 => Ok(v.len() / 8),
            Self::BitSet(_) => Err("partial BitSet word".into()),
        }
    }
}

struct Writer<'a, W> {
    arrays: &'a HashMap<Handle, ArrayView<'a>>,
    scratch: Vec<u8>,
    arena: &'a Stream,
    out: W,
    handles: HashMap<Handle, u32>,
}
impl Stream {
    /// Write a Java stream from the supplied roots. The caller controls
    /// compression and must publish the destination only after success.
    pub fn write_part(&self, out: impl Write, roots: &[Handle]) -> Result<()> {
        self.write_with_arrays(out, roots, &HashMap::new())
    }

    pub(crate) fn write_with_arrays(
        &self,
        mut out: impl Write,
        roots: &[Handle],
        arrays: &HashMap<Handle, ArrayView<'_>>,
    ) -> Result<()> {
        out.write_all(&[0xac, 0xed, 0, 5])?;
        let mut writer = Writer {
            arena: self,
            arrays,
            scratch: Vec::new(),
            out,
            handles: HashMap::new(),
        };
        for &h in roots {
            writer.content(h, 0)?;
        }
        writer.out.flush()?;
        Ok(())
    }
}
impl<W: Write> Writer<'_, W> {
    fn register(&mut self, h: Handle) -> Result<()> {
        let id = 0x7e0000u32
            .checked_add(self.handles.len().try_into()?)
            .ok_or("too many Java handles")?;
        self.handles.insert(h, id);
        Ok(())
    }
    fn utf(&mut self, text: &str) -> Result<()> {
        let bytes = cesu8::to_java_cesu8(text);
        self.out
            .write_all(&u16::try_from(bytes.len())?.to_be_bytes())?;
        self.out.write_all(&bytes)?;
        Ok(())
    }
    fn annotated(&mut self, items: &[Handle], depth: usize) -> Result<()> {
        for &item in items {
            self.content(item, depth + 1)?;
        }
        self.out.write_all(&[0x78])?;
        Ok(())
    }
    fn content(&mut self, h: Handle, depth: usize) -> Result<()> {
        if depth >= 256 {
            return Err("Java object nesting exceeds 256".into());
        }
        if h == Handle::default() {
            self.out.write_all(&[0x70])?;
            return Ok(());
        }
        if let Some(id) = self.handles.get(&h) {
            self.out.write_all(&[0x71])?;
            self.out.write_all(&id.to_be_bytes())?;
            return Ok(());
        }
        let s = self.arena;
        let node = s.node(h);
        match node {
            Node::Null => return Err("unresolved Java handle".into()),
            Node::Block(data) => {
                if let Ok(n) = u8::try_from(data.len()) {
                    self.out.write_all(&[0x77, n])?;
                } else {
                    self.out.write_all(&[0x7a])?;
                    self.count(data.len())?;
                }
                self.out.write_all(data)?;
            }
            Node::Text(text) => {
                let bytes = cesu8::to_java_cesu8(text);
                if let Ok(n) = u16::try_from(bytes.len()) {
                    self.out.write_all(&[0x74])?;
                    self.out.write_all(&n.to_be_bytes())?;
                } else {
                    self.out.write_all(&[0x7c])?;
                    self.out.write_all(&(bytes.len() as u64).to_be_bytes())?;
                }
                self.register(h)?;
                self.out.write_all(&bytes)?;
            }
            Node::Descriptor(d) => {
                if d.synthetic {
                    return Err(format!("missing Java serialization schema for {}", d.name).into());
                }
                self.out.write_all(&[0x72])?;
                self.utf(&d.name)?;
                self.out.write_all(&d.version.to_be_bytes())?;
                self.register(h)?;
                self.out.write_all(&[d.flags])?;
                self.out
                    .write_all(&u16::try_from(d.fields.len())?.to_be_bytes())?;
                for (kind, name, signature) in &d.fields {
                    self.out.write_all(&[*kind])?;
                    self.utf(name)?;
                    if matches!(kind, b'L' | b'[') {
                        self.content(*signature, depth + 1)?;
                    }
                }
                self.annotated(&d.annotations, depth)?;
                self.content(d.parent, depth + 1)?;
            }
            Node::Class(class) => self.header(0x76, h, *class, depth)?,
            Node::Enum(class, name) => {
                self.header(0x7e, h, *class, depth)?;
                self.content(*name, depth + 1)?;
            }
            Node::PrimitiveArray(code, data, class) => {
                self.header(0x75, h, *class, depth)?;
                if let Some(&view) = self.arrays.get(&h) {
                    if view.kind() != *code || !data.is_empty() {
                        return Err("invalid borrowed primitive array".into());
                    }
                    self.count(view.len()?)?;
                    return view.write(&mut self.out, &mut self.scratch);
                }
                let unit = width(*code)?;
                if data.len() % unit != 0 {
                    return Err("partial primitive array element".into());
                }
                self.count(data.len() / unit)?;
                self.out.write_all(data)?;
            }
            Node::Objects(items, class) => {
                self.header(0x75, h, *class, depth)?;
                self.count(items.len())?;
                for &item in items {
                    self.content(item, depth + 1)?;
                }
            }
            Node::Object {
                class,
                fields,
                annotations,
                annotation_ends,
            } => {
                self.header(0x73, h, *class, depth)?;
                let mut hierarchy = vec![];
                let mut current = *class;
                while let Node::Descriptor(d) = s.node(current) {
                    hierarchy.push(d);
                    current = d.parent;
                }
                let mut ends = annotation_ends.iter();
                let mut start = 0;
                for (i, d) in hierarchy.iter().enumerate().rev() {
                    for (code, key, _) in &d.fields {
                        let shadowed = hierarchy[..i]
                            .iter()
                            .any(|child| child.fields.iter().any(|(_, name, _)| name == key));
                        let value = if shadowed {
                            fields.get(format!("{}#{key}", d.name).as_str())
                        } else {
                            fields.get(key)
                        };
                        self.field(
                            *code,
                            value.ok_or_else(|| format!("missing field {}.{key}", d.name))?,
                            depth,
                        )?;
                    }
                    if d.flags & 9 != 0 {
                        let &end = ends.next().ok_or("missing class data boundary")?;
                        self.annotated(
                            annotations
                                .get(start..end)
                                .ok_or("invalid class data boundary")?,
                            depth,
                        )?;
                        start = end;
                    }
                }
                if start != annotations.len() || ends.next().is_some() {
                    return Err("unconsumed class data".into());
                }
            }
        }
        Ok(())
    }
    fn count(&mut self, n: usize) -> Result<()> {
        self.out.write_all(&i32::try_from(n)?.to_be_bytes())?;
        Ok(())
    }
    fn header(&mut self, kind: u8, h: Handle, class: Handle, depth: usize) -> Result<()> {
        if !matches!(self.arena.node(class), Node::Descriptor(_)) {
            return Err("missing Java class descriptor".into());
        }
        self.out.write_all(&[kind])?;
        self.content(class, depth + 1)?;
        self.register(h)
    }
    fn field(&mut self, kind: u8, field: &Field, depth: usize) -> Result<()> {
        match (kind, field) {
            (b'L' | b'[', Field::Ref(h)) => self.content(*h, depth + 1)?,
            (b'F', Field::Float(v)) => self.out.write_all(&(*v as f32).to_be_bytes())?,
            (b'D', Field::Float(v)) => self.out.write_all(&v.to_be_bytes())?,
            (b'B' | b'Z' | b'S' | b'C' | b'I' | b'J', Field::Number(v)) => {
                self.out.write_all(&v.to_be_bytes()[8 - width(kind)?..])?
            }
            _ => return Err("Java field type mismatch".into()),
        }
        Ok(())
    }
}
