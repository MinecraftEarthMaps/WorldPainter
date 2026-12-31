// SPDX-License-Identifier: GPL-3.0-or-later
//! Data-only Java Object Serialization for WorldIO. Handles are arena
//! indices, so cyclic World2/Dimension references never require recursive copies.
pub(crate) mod attributes;
mod collections;
mod garden;
pub(crate) mod schema;
mod writer;
use crate::anvil::Result;
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    sync::{Arc, Mutex},
};
pub(crate) use writer::ArrayView;

/// Default Java HashMap and HashSet tables grow at a load factor of 0.75.
pub(crate) fn map_mask(size: usize) -> u32 {
    ((size * 4).div_ceil(3).max(16).next_power_of_two() - 1) as u32
}

/// String.hashCode processes Java UTF-16 code units, including surrogate pairs.
pub(crate) fn string_hash(text: &str) -> u32 {
    text.encode_utf16()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Handle(usize);
#[derive(Clone, Debug)]
pub enum Field {
    Number(i64),
    Float(f64),
    Ref(Handle),
}
#[derive(Clone, Debug)]
pub struct Descriptor {
    pub name: String,
    pub version: i64,
    flags: u8,
    fields: Vec<(u8, Arc<str>, Handle)>,
    annotations: Vec<Handle>,
    synthetic: bool,
    parent: Handle,
}
#[derive(Clone, Debug)]
pub enum Node {
    Null,
    Descriptor(Descriptor),
    Class(Handle),
    Text(String),
    Enum(Handle, Handle),
    PrimitiveArray(u8, Vec<u8>, Handle),
    Objects(Vec<Handle>, Handle),
    Block(Vec<u8>),
    Object {
        class: Handle,
        fields: BTreeMap<Arc<str>, Field>,
        annotations: Vec<Handle>,
        annotation_ends: Box<[usize]>,
    },
}
impl Node {
    // Visit every arena edge, including class descriptors and the
    // custom writeObject data used by Java collections.
    fn visit_handles(&mut self, mut visit: impl FnMut(&mut Handle)) {
        match self {
            Self::Descriptor(desc) => {
                visit(&mut desc.parent);
                for (_, _, signature) in &mut desc.fields {
                    visit(signature);
                }
                desc.annotations.iter_mut().for_each(visit);
            }
            Self::Class(class) => visit(class),
            Self::Enum(class, name) => {
                visit(class);
                visit(name);
            }
            Self::PrimitiveArray(_, _, class) => visit(class),
            Self::Objects(items, class) => {
                visit(class);
                items.iter_mut().for_each(visit)
            }
            Self::Object {
                class,
                fields,
                annotations,
                ..
            } => {
                visit(class);
                for field in fields.values_mut() {
                    if let Field::Ref(h) = field {
                        visit(h);
                    }
                }
                annotations.iter_mut().for_each(visit);
            }
            Self::Null | Self::Text(_) | Self::Block(_) => {}
        }
    }
}

#[derive(Clone)]
pub(crate) struct TubeSelection {
    pub objects: Handle,
    pub weights: Arc<[i32]>,
}

pub struct Stream {
    nodes: Vec<Node>,
    pub roots: Vec<Handle>,
    materials: Vec<Handle>,
    material_ids: HashMap<(i64, i64), usize>,
    pub(crate) migrated_ids: Mutex<HashMap<Handle, uuid::Uuid>>,
    pub(crate) raster_factories: HashMap<Handle, Arc<crate::Heights>>,
    // Bo2ObjectTube.initWeightedObjects captures references and weights.
    // Only the live list in the provider's objects field is serialized.
    pub(crate) tube_selections: HashMap<Handle, TubeSelection>,
    pub(crate) material_noise: Mutex<HashMap<Handle, Arc<Mutex<crate::random::Random>>>>,
}
impl Stream {
    pub(crate) fn export_snapshot(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            roots: self.roots.clone(),
            materials: self.materials.clone(),
            material_ids: self.material_ids.clone(),
            migrated_ids: Mutex::new(
                self.migrated_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            ),
            raster_factories: self.raster_factories.clone(),
            tube_selections: self.tube_selections.clone(),
            material_noise: Mutex::new(
                self.material_noise
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            ),
        }
    }

    pub(crate) fn empty() -> Self {
        Self {
            nodes: vec![Node::Null],
            roots: vec![],
            materials: Vec::new(),
            material_ids: HashMap::new(),
            migrated_ids: Mutex::default(),
            raster_factories: HashMap::new(),
            tube_selections: HashMap::new(),
            material_noise: Mutex::default(),
        }
    }

    pub(crate) fn append_node(&mut self, node: Node) -> Handle {
        let h = Handle(self.nodes.len());
        self.nodes.push(node);
        h
    }

    /// Script-created objects use the same arena as imported settings and layers.
    pub(crate) fn object(&mut self, name: &str, fields: &[(&str, Field)]) -> Handle {
        let class = self.append_node(Node::Descriptor(Descriptor {
            name: name.into(),
            version: 1,
            flags: 2,
            fields: Vec::new(),
            annotations: Vec::new(),
            synthetic: true,
            parent: Handle::default(),
        }));
        self.append_node(Node::Object {
            class,
            fields: fields
                .iter()
                .map(|(k, v)| (Arc::from(*k), v.clone()))
                .collect(),
            annotations: Vec::new(),
            annotation_ends: Box::default(),
        })
    }

    pub(crate) fn copy_object(&mut self, h: Handle) -> Result<Handle> {
        let Node::Object {
            class,
            fields,
            annotations,
            annotation_ends,
        } = self.node(h)
        else {
            return Err("expected object".into());
        };
        Ok(self.append_node(Node::Object {
            class: *class,
            fields: fields.clone(),
            annotations: annotations.clone(),
            annotation_ends: annotation_ends.clone(),
        }))
    }
    pub(crate) fn set_field(&mut self, h: Handle, key: &str, value: Field) -> Result<()> {
        let Node::Object { fields, .. } = &mut self.nodes[h.0] else {
            return Err("expected object for field assignment".into());
        };
        fields.insert(Arc::from(key), value);
        Ok(())
    }

    pub fn read(input: impl Read) -> Result<Self> {
        let mut stream = Self::empty();
        stream.roots = stream.read_part(input)?;
        Ok(stream)
    }
    /// Layer and terrain files use a single ObjectInputStream.readObject().
    pub fn read_one(input: impl Read) -> Result<Self> {
        let mut stream = Self::empty();
        let root = stream.append_one(input)?;
        stream.roots.push(root);
        Ok(stream)
    }
    pub(crate) fn append_one(&mut self, input: impl Read) -> Result<Handle> {
        self.read_until(input, |_, _| Ok(true))?
            .pop()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into())
    }
    // Each ObjectOutputStream has its own wire handles. Keep the decoded
    // objects in one arena so layer and material references remain valid.
    pub(crate) fn read_part(&mut self, input: impl Read) -> Result<Vec<Handle>> {
        self.read_until(input, |_, _| Ok(false))
    }

    /// Inspect complete roots without losing the handle table between reads.
    /// Returning true is equivalent to closing the stream after readObject().
    pub(crate) fn read_until(
        &mut self,
        mut input: impl Read,
        mut done: impl FnMut(&Self, Handle) -> Result<bool>,
    ) -> Result<Vec<Handle>> {
        let mut header = [0; 4];
        input.read_exact(&mut header)?;
        if header != [0xac, 0xed, 0, 5] {
            return Err("invalid Java serialization header".into());
        }
        let start = self.nodes.len();
        let mut parser = Parser {
            input,
            nodes: std::mem::take(&mut self.nodes),
            handles: Vec::new(),
            depth: 0,
        };
        let mut roots = Vec::new();
        let mut token = [0];
        let parsed = (|| -> Result<()> {
            while parser.input.read(&mut token)? != 0 {
                if token[0] == 0x79 {
                    parser.handles.clear();
                    continue;
                }
                let root = parser.content(token[0])?;
                roots.push(root);
                std::mem::swap(&mut self.nodes, &mut parser.nodes);
                let stop = done(self, root);
                std::mem::swap(&mut self.nodes, &mut parser.nodes);
                if stop? {
                    break;
                }
            }
            Ok(())
        })();
        // A script can catch an invalid layer or terrain and continue using
        // the open world. Restore its arena on both success and failure.
        self.nodes = parser.nodes;
        if let Err(e) = parsed {
            self.nodes.truncate(start);
            return Err(e);
        }
        self.resolve_materials(start, &mut roots)?;
        Ok(roots)
    }
    // MixedMaterial.readResolve registers the first instance of each UUID.
    // Separate ZIP streams have independent wire handles but one registry.
    fn resolve_materials(&mut self, start: usize, roots: &mut [Handle]) -> Result<()> {
        let mut aliases = HashMap::new();
        for h in (start..self.nodes.len()).map(Handle) {
            if !matches!(self.node(h), Node::Object { .. })
                || self.class_name(h) != Some("org.pepsoft.worldpainter.MixedMaterial")
            {
                continue;
            }
            let id = self.reference(h, "id");
            let uuid = self
                .number(id, "mostSigBits")
                .zip(self.number(id, "leastSigBits"));
            let existing = if let Some(key) = uuid {
                self.material_ids.get(&key).map(|&i| self.materials[i])
            } else {
                let mut found = None;
                for &other in &self.materials {
                    if self.same_material_settings(h, other)? {
                        found = Some(other);
                        break;
                    }
                }
                found
            };
            if let Some(original) = existing {
                aliases.insert(h, original);
            } else {
                if let Some(key) = uuid {
                    self.material_ids.insert(key, self.materials.len());
                }
                self.materials.push(h);
            }
        }
        if !aliases.is_empty() {
            let resolve = |h: &mut Handle| {
                if let Some(&original) = aliases.get(h) {
                    *h = original;
                }
            };
            for node in &mut self.nodes[start..] {
                node.visit_handles(resolve);
            }
            roots.iter_mut().for_each(resolve);
        }
        Ok(())
    }
    /// Transfer a script asset without copying the world's unrelated tiles.
    /// Reserve handles before following edges to preserve cycles and aliases.
    pub(crate) fn import_graph(&mut self, source: &Stream, root: Handle) -> Result<Handle> {
        self.import_graph_with(source, root, &mut HashMap::new())
    }

    /// Pre-existing handles preserve layer identity when a child of a
    /// combined layer has already been bound to the destination project.
    pub(crate) fn import_graph_with(
        &mut self,
        source: &Stream,
        root: Handle,
        copied: &mut HashMap<Handle, Handle>,
    ) -> Result<Handle> {
        if root == Handle::default() {
            return Ok(root);
        }
        if let Some(&local) = copied.get(&root) {
            return Ok(local);
        }
        let start = self.checkpoint();
        let mut roots = [self.append_node(Node::Null)];
        copied.insert(root, roots[0]);
        let mut pending = vec![root];
        while let Some(old) = pending.pop() {
            let mut node = source.node(old).clone();
            let mut import = |h: &mut Handle| {
                if *h == Handle::default() {
                    return;
                }
                *h = *copied.entry(*h).or_insert_with(|| {
                    pending.push(*h);
                    self.append_node(Node::Null)
                });
            };
            node.visit_handles(&mut import);
            if let Some(mut selection) = source.tube_selections.get(&old).cloned() {
                // A removed member can still be picked by the running script.
                import(&mut selection.objects);
                self.tube_selections.insert(copied[&old], selection);
            }
            self.nodes[copied[&old].0] = node;
        }
        self.resolve_materials(start, &mut roots)?;
        Ok(roots[0])
    }
    pub(crate) fn added_since(&self, h: Handle, start: usize) -> bool {
        h.0 >= start && h.0 < self.nodes.len()
    }
    pub(crate) fn trim_arena(&mut self) {
        self.nodes.shrink_to_fit();
    }
    pub(crate) fn checkpoint(&self) -> usize {
        self.nodes.len()
    }

    /// A ZIP entry is a separate ObjectOutputStream. Earlier entries
    /// cannot refer to it, so newly registered layers and mixed materials escape
    /// after the region's tile buffers have been decoded.
    pub(crate) fn retain_part<'a>(
        &'a mut self,
        start: usize,
        roots: impl Iterator<Item = &'a mut Handle>,
    ) {
        let roots: Vec<_> = roots
            .chain(self.materials.iter_mut())
            .filter(|h| h.0 >= start)
            .collect();
        if roots.is_empty() {
            self.nodes.truncate(start);
            return;
        }
        // Trace iteratively. Material graphs can share subtrees and contain
        // back references, and a wire handle can point in either direction.
        let mut mapping = vec![0; self.nodes.len() - start];
        let mut pending: Vec<_> = roots.iter().map(|h| h.0).collect();
        while let Some(i) = pending.pop() {
            if mapping[i - start] != 0 {
                continue;
            }
            mapping[i - start] = 1;
            self.nodes[i].visit_handles(|h| {
                if h.0 >= start {
                    pending.push(h.0);
                }
            });
        }
        let mut end = start;
        for target in &mut mapping {
            if *target != 0 {
                *target = end;
                end += 1;
            }
        }
        let relocate = |h: &mut Handle| {
            if h.0 >= start {
                *h = Handle(mapping[h.0 - start]);
            }
        };
        for (offset, &target) in mapping.iter().enumerate() {
            if target != 0 {
                self.nodes.swap(start + offset, target);
                self.nodes[target].visit_handles(relocate);
            }
        }
        self.nodes.truncate(end);
        roots.into_iter().for_each(relocate);
    }

    pub fn node(&self, h: Handle) -> &Node {
        &self.nodes[h.0]
    }
    pub fn class_name(&self, h: Handle) -> Option<&str> {
        let class = match self.node(h) {
            Node::Object { class, .. } | Node::Enum(class, _) | Node::Class(class) => *class,
            _ => return None,
        };
        match self.node(class) {
            Node::Descriptor(d) => Some(&d.name),
            _ => None,
        }
    }
    /// Follow the serialized superclass chain, validated by Parser::object.
    pub fn instance_of(&self, h: Handle, name: &str) -> bool {
        let Node::Object { class, .. } = self.node(h) else {
            return false;
        };
        let mut current = *class;
        while let Node::Descriptor(desc) = self.node(current) {
            if desc.name == name {
                return true;
            }
            current = desc.parent;
        }
        false
    }
    pub fn text(&self, h: Handle) -> Option<&str> {
        let h = match self.node(h) {
            Node::Enum(_, v) => *v,
            _ => h,
        };
        match self.node(h) {
            Node::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn field(&self, h: Handle, name: &str) -> Option<&Field> {
        match self.node(h) {
            Node::Object { fields, .. } => fields.get(name),
            _ => None,
        }
    }
    pub fn reference(&self, h: Handle, name: &str) -> Handle {
        match self.field(h, name) {
            Some(Field::Ref(v)) => *v,
            _ => Handle::default(),
        }
    }
    pub fn number(&self, h: Handle, name: &str) -> Option<i64> {
        match self.field(h, name) {
            Some(Field::Number(v)) => Some(*v),
            _ => None,
        }
    }
    pub(crate) fn set_list_items(&mut self, h: Handle, items: Vec<Handle>) -> Result<()> {
        match &mut self.nodes[h.0] {
            Node::Objects(data, class) if *class == Handle::default() => {
                *data = items;
                Ok(())
            }
            _ => Err("expected a synthetic list".into()),
        }
    }
    pub(crate) fn replace_elements(&mut self, h: Handle, values: Vec<Handle>) -> Result<()> {
        let Node::Objects(data, _) = &mut self.nodes[h.0] else {
            return Err("expected an object array".into());
        };
        if data.len() != values.len() {
            return Err("object array length changed".into());
        }
        *data = values;
        Ok(())
    }
    pub fn elements(&self, h: Handle) -> impl Iterator<Item = Handle> + '_ {
        let values: &[Handle] = match self.node(h) {
            Node::Object { annotations, .. } => annotations,
            Node::Objects(items, _) => items,
            _ => &[],
        };
        values
            .iter()
            .copied()
            .filter(|&v| !matches!(self.node(v), Node::Block(_)))
    }
}

struct Parser<R> {
    input: R,
    nodes: Vec<Node>,
    handles: Vec<Handle>,
    depth: usize,
}
fn width(code: u8) -> Result<usize> {
    match code {
        b'Z' | b'B' => Ok(1),
        b'C' | b'S' => Ok(2),
        b'I' | b'F' => Ok(4),
        b'J' | b'D' => Ok(8),
        _ => Err("unknown primitive type".into()),
    }
}
impl<R: Read> Parser<R> {
    fn uint(&mut self, n: usize) -> Result<u64> {
        let mut buf = [0; 8];
        self.input.read_exact(&mut buf[8 - n..])?;
        Ok(u64::from_be_bytes(buf))
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.uint(1)? as u8)
    }
    fn bytes(&mut self, len: usize) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.input
            .by_ref()
            .take(len as u64)
            .read_to_end(&mut data)?;
        if data.len() != len {
            return Err("truncated Java stream".into());
        }
        Ok(data)
    }
    fn utf(&mut self, size: usize) -> Result<String> {
        let n = self.uint(size)?.try_into()?;
        Ok(cesu8::from_java_cesu8(&self.bytes(n)?)?.into_owned())
    }
    fn reserve(&mut self) -> Handle {
        let h = Handle(self.nodes.len());
        self.handles.push(h);
        self.nodes.push(Node::Null);
        h
    }
    fn next(&mut self) -> Result<Handle> {
        let token = self.byte()?;
        self.content(token)
    }
    fn annotations(&mut self) -> Result<Vec<Handle>> {
        let mut out = Vec::new();
        loop {
            let t = self.byte()?;
            if t == 0x78 {
                return Ok(out);
            }
            out.push(self.content(t)?);
        }
    }
    fn descriptor(&self, h: Handle) -> Result<&Descriptor> {
        match &self.nodes[h.0] {
            Node::Descriptor(d) => Ok(d),
            _ => Err("invalid class descriptor".into()),
        }
    }
    fn field(&mut self, kind: u8) -> Result<Field> {
        if matches!(kind, b'L' | b'[') {
            return Ok(Field::Ref(self.next()?));
        }
        let n = width(kind)?;
        let v = self.uint(n)?;
        Ok(match kind {
            b'F' => Field::Float(f32::from_bits(v as u32) as f64),
            b'D' => Field::Float(f64::from_bits(v)),
            b'C' | b'Z' => Field::Number(v as i64),
            _ => {
                let shift = 64 - n * 8;
                Field::Number(((v << shift) as i64) >> shift)
            }
        })
    }
    fn object(&mut self, class: Handle) -> Result<Node> {
        let mut hierarchy = Vec::new();
        let mut current = class;
        while current.0 != 0 {
            if hierarchy.contains(&current) {
                return Err("cyclic class hierarchy".into());
            }
            hierarchy.push(current);
            current = self.descriptor(current)?.parent;
        }
        let mut fields = BTreeMap::new();
        let mut annotations = Vec::new();
        let mut ends = Vec::new();
        for (depth, &h) in hierarchy.iter().enumerate().rev() {
            let desc = self.descriptor(h)?;
            let flags = desc.flags;
            if flags & 4 != 0 && flags & 8 == 0 {
                return Err(format!("unframed Externalizable {}", desc.name).into());
            }
            for i in 0..desc.fields.len() {
                let (kind, name, _) = self.descriptor(h)?.fields[i].clone();
                let value = self.field(kind)?;
                // Java readObject sees fields declared by its own class. In
                // particular NoiseTileFactory hides its parent's beaches flag.
                let owner = &self.descriptor(h)?.name;
                let hidden = hierarchy[..depth].iter().any(|&child| {
                    self.descriptor(child)
                        .is_ok_and(|d| d.fields.iter().any(|(_, n, _)| *n == name))
                });
                if hidden
                    || name.as_ref() == "version"
                    || (name.as_ref() == "beaches"
                        && owner == "org.pepsoft.worldpainter.HeightMapTileFactory")
                {
                    fields.insert(Arc::from(format!("{owner}#{name}")), value.clone());
                }
                fields.insert(name, value);
            }
            if flags & 1 != 0 || flags & 8 != 0 {
                annotations.extend(self.annotations()?);
                ends.push(annotations.len());
            }
        }
        if self.descriptor(class)?.name == crate::world_io::script_objects::CLASS {
            crate::world_io::script_objects::restore_layer(&mut fields);
        }
        Ok(Node::Object {
            class,
            fields,
            annotations,
            annotation_ends: ends.into_boxed_slice(),
        })
    }
    fn content(&mut self, t: u8) -> Result<Handle> {
        if self.depth >= 256 {
            return Err("Java object nesting exceeds 256".into());
        }
        self.depth += 1;
        let value = self.decode(t);
        self.depth -= 1;
        value
    }
    fn decode(&mut self, t: u8) -> Result<Handle> {
        match t {
            0x70 => return Ok(Handle::default()),
            0x71 => {
                let i = (self.uint(4)? as usize)
                    .checked_sub(0x7e0000)
                    .ok_or("invalid wire handle")?;
                return self
                    .handles
                    .get(i)
                    .copied()
                    .ok_or_else(|| "unknown wire handle".into());
            }
            0x77 | 0x7a => {
                let n = self.uint(if t == 0x77 { 1 } else { 4 })? as usize;
                let h = Handle(self.nodes.len());
                let data = self.bytes(n)?;
                self.nodes.push(Node::Block(data));
                return Ok(h);
            }
            _ => (),
        }
        let class = if matches!(t, 0x73 | 0x75 | 0x76 | 0x7e) {
            self.next()?
        } else {
            Handle::default()
        };
        let h = self.reserve();
        let node = match t {
            0x72 => {
                let name = self.utf(2)?;
                let version = self.uint(8)? as i64;
                let flags = self.byte()?;
                let mut fields = Vec::new();
                for _ in 0..self.uint(2)? {
                    let code = self.byte()?;
                    let field = self.utf(2)?;
                    let signature = if matches!(code, b'L' | b'[') {
                        self.next()?
                    } else {
                        Handle::default()
                    };
                    fields.push((code, Arc::from(field), signature));
                }
                let annotations = self.annotations()?;
                let parent = self.next()?;
                Node::Descriptor(Descriptor {
                    name,
                    version,
                    flags,
                    fields,
                    parent,
                    annotations,
                    synthetic: false,
                })
            }
            0x73 => self.object(class)?,
            0x74 | 0x7c => Node::Text(self.utf(if t == 0x74 { 2 } else { 8 })?),
            0x75 => {
                let n = self.uint(4)? as usize;
                let code = *self
                    .descriptor(class)?
                    .name
                    .as_bytes()
                    .get(1)
                    .ok_or("invalid array class")?;
                if matches!(code, b'L' | b'[') {
                    let mut values = Vec::new();
                    for _ in 0..n {
                        values.push(self.next()?);
                    }
                    Node::Objects(values, class)
                } else {
                    Node::PrimitiveArray(
                        code,
                        self.bytes(n.checked_mul(width(code)?).ok_or("array overflow")?)?,
                        class,
                    )
                }
            }
            0x76 => Node::Class(class),
            0x7e => Node::Enum(class, self.next()?),
            _ => return Err(format!("unsupported Java stream token {t:#x}").into()),
        };
        self.nodes[h.0] = node;
        Ok(h)
    }
}
