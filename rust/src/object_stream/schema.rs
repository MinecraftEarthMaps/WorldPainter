// SPDX-License-Identifier: GPL-3.0-or-later
//! Bind native project objects to the serialized classes of the pinned SDK.
//! tools/WorldSchemas.java extracts the schema at development time only.
use super::{Field::*, *};
use flate2::read::GzDecoder;
use std::collections::HashSet;

pub(crate) struct Graph {
    pub s: Stream,
    constants: HashMap<String, Handle>,
}
const BUILTINS: &str = "org.pepsoft.worldpainter.layers.";
impl Graph {
    /// Copy only retained project metadata. Tile arrays are rebuilt directly
    /// from editable buffers, so the old copies need not be duplicated.
    pub fn new(source: &Stream, mut roots: Vec<Handle>, dims: &HashSet<Handle>) -> Result<Self> {
        let mut s = Stream::empty();
        s.nodes.resize_with(source.nodes.len(), || Node::Null);
        while let Some(h) = roots.pop() {
            if h.0 == 0 || !matches!(s.node(h), Node::Null) {
                continue;
            }
            let mut node = source.node(h).clone();
            if dims.contains(&h) {
                if let Node::Object { fields, .. } = &mut node {
                    fields.insert("tiles".into(), Ref(Handle::default()));
                }
            }
            node.visit_handles(|r| roots.push(*r));
            s.nodes[h.0] = node;
        }
        let sdk = s.read_part(GzDecoder::new(
            &include_bytes!("../world_io/schemas.gz")[..],
        ))?;
        let mut constants = HashMap::new();
        for pair in sdk.chunks_exact(2) {
            constants.insert(
                s.text(pair[0]).ok_or("invalid schema key")?.to_owned(),
                pair[1],
            );
        }
        let mut graph = Self { s, constants };
        if crate::world_io::platform::mcem() {
            graph.mcem_defaults()?;
        }
        Ok(graph)
    }

    fn mcem_defaults(&mut self) -> Result<()> {
        use crate::world_io::platform::{MCEM_BUILD, MCEM_NAME, MCEM_PLATFORM, MCEM_VERSION};
        for (key, value) in [("version", MCEM_VERSION), ("build", MCEM_BUILD)] {
            let h = self.text(value);
            self.constants.insert(key.into(), h);
        }
        // DefaultPlugin has no upper data version on the last platform.
        let h = self.get(MCEM_PLATFORM)?;
        let name = self.text(MCEM_NAME);
        self.s.set_field(h, "displayName", Ref(name))?;
        let attrs = self.s.reference(h, "attributes");
        let mut entries = self.s.entries(attrs)?;
        entries.retain(|&(k, _)| self.s.text(k) != Some("org.pepsoft.latestDataVersion"));
        let attrs = self.map(entries)?;
        self.s.set_field(h, "attributes", Ref(attrs))
    }
    pub fn get(&self, key: &str) -> Result<Handle> {
        self.constants
            .get(key)
            .copied()
            .ok_or_else(|| format!("missing serialization schema for {key}").into())
    }
    fn descriptor(&self, name: &str) -> Result<Handle> {
        // The SDK schema includes Direction as the NORTH instance rather
        // than a separate Class root. Its descriptor covers all four values.
        if name == "org.pepsoft.minecraft.Direction" {
            if let Node::Enum(desc, _) = self.s.node(self.get("north")?) {
                return Ok(*desc);
            }
        }
        match self.s.node(self.get(name)?) {
            Node::Class(d) => Ok(*d),
            _ => Err(format!("not a class: {name}").into()),
        }
    }
    pub fn text(&mut self, v: &str) -> Handle {
        self.s.append_node(Node::Text(v.into()))
    }
    pub fn array(&mut self, kind: u8, bytes: Vec<u8>) -> Result<Handle> {
        let class = self.descriptor(&format!("[{}", kind as char))?;
        Ok(self.s.append_node(Node::PrimitiveArray(kind, bytes, class)))
    }
    pub fn objects(&mut self, class: &str, values: Vec<Handle>) -> Result<Handle> {
        let class = self.descriptor(class)?;
        Ok(self.s.append_node(Node::Objects(values, class)))
    }
    pub fn object(&mut self, name: &str, fields: &[(&str, Field)]) -> Result<Handle> {
        let class = self.descriptor(name)?;
        let mut values = BTreeMap::new();
        let mut current = class;
        let mut n = 0;
        while let Node::Descriptor(d) = self.s.node(current) {
            if d.flags & 9 != 0 {
                n += 1;
            }
            for (kind, key, _) in &d.fields {
                let key = if values.contains_key(key) {
                    Arc::from(format!("{}#{key}", d.name))
                } else {
                    key.clone()
                };
                values.insert(
                    key,
                    match kind {
                        b'F' | b'D' => Float(0.),
                        b'L' | b'[' => Ref(Handle::default()),
                        _ => Number(0),
                    },
                );
            }
            current = d.parent;
        }
        for (key, value) in fields {
            values.insert(Arc::from(*key), value.clone());
        }
        Ok(self.s.append_node(Node::Object {
            class,
            fields: values,
            annotations: vec![],
            annotation_ends: vec![0; n].into_boxed_slice(),
        }))
    }
    fn custom(
        &mut self,
        h: Handle,
        bytes: Vec<u8>,
        values: impl Iterator<Item = Handle>,
    ) -> Result<Handle> {
        let block = self.s.append_node(Node::Block(bytes));
        let Node::Object {
            annotations,
            annotation_ends,
            ..
        } = &mut self.s.nodes[h.0]
        else {
            return Err("missing object".into());
        };
        if annotation_ends.len() != 1 {
            return Err("invalid custom serialization schema".into());
        }
        annotations.push(block);
        annotations.extend(values);
        annotation_ends[0] = annotations.len();
        Ok(h)
    }
    pub fn map(&mut self, entries: Vec<(Handle, Handle)>) -> Result<Handle> {
        self.hash_map("java.util.HashMap", entries)
    }
    fn hash_map(&mut self, class: &str, entries: Vec<(Handle, Handle)>) -> Result<Handle> {
        let n = i32::try_from(entries.len())?;
        let capacity = (entries.len() * 4 / 3 + 1)
            .next_power_of_two()
            .max(16)
            .min(1 << 30) as i32;
        let h = self.object(
            class,
            &[
                ("loadFactor", Float(0.75)),
                ("threshold", Number(i64::from(capacity) * 3 / 4)),
            ],
        )?;
        self.custom(
            h,
            [capacity.to_be_bytes(), n.to_be_bytes()].concat(),
            entries.into_iter().flat_map(|(k, v)| [k, v]),
        )
    }
    pub fn tree_map(&mut self, entries: Vec<(Handle, Handle)>) -> Result<Handle> {
        let h = self.object("java.util.TreeMap", &[])?;
        self.custom(
            h,
            i32::try_from(entries.len())?.to_be_bytes().to_vec(),
            entries.into_iter().flat_map(|(k, v)| [k, v]),
        )
    }
    /// LinkedHashSet inherits HashSet.writeObject. Preserve the actual
    /// traversal order of script selections in the serialized project.
    pub fn ordered_set(&mut self, items: Vec<Handle>) -> Result<Handle> {
        self.hash_set("java.util.LinkedHashSet", items)
    }
    fn hash_set(&mut self, class: &str, items: Vec<Handle>) -> Result<Handle> {
        let n = i32::try_from(items.len())?;
        let capacity = (items.len() * 4 / 3 + 1)
            .next_power_of_two()
            .clamp(16, 1 << 30) as i32;
        let set = self.object(class, &[])?;
        self.custom(
            set,
            [
                capacity.to_be_bytes(),
                0.75f32.to_be_bytes(),
                n.to_be_bytes(),
            ]
            .concat(),
            items.into_iter(),
        )
    }
    pub fn list(&mut self, items: Vec<Handle>) -> Result<Handle> {
        let n = i32::try_from(items.len())?;
        let h = self.object("java.util.ArrayList", &[("size", Number(n.into()))])?;
        self.custom(h, n.to_be_bytes().to_vec(), items.into_iter())
    }
    // Archive region lists are entry-local. Drop their nodes immediately
    // after writing so sparse dimensions need no persistent empty lists.
    pub fn write_list(
        &mut self,
        out: impl std::io::Write,
        entries: Vec<Handle>,
        arrays: &HashMap<Handle, ArrayView<'_>>,
    ) -> Result<()> {
        let start = self.s.nodes.len();
        let result = self
            .list(entries)
            .and_then(|list| self.s.write_with_arrays(out, &[list], arrays));
        self.s.nodes.truncate(start);
        result
    }
    pub fn date(&mut self) -> Result<Handle> {
        let h = self.object("java.util.Date", &[])?;
        self.custom(
            h,
            chrono::Utc::now().timestamp_millis().to_be_bytes().to_vec(),
            std::iter::empty(),
        )
    }
    pub fn file(&mut self, path: Handle) -> Result<Handle> {
        let h = self.object("java.io.File", &[("path", Ref(path))])?;
        self.custom(
            h,
            (std::path::MAIN_SEPARATOR as u16).to_be_bytes().to_vec(),
            std::iter::empty(),
        )
    }
    pub fn synthetic(&self, h: Handle) -> bool {
        matches!(self.s.node(h),Node::Object{class,..} if matches!(self.s.node(*class),Node::Descriptor(d) if d.synthetic))
    }
    // Resolve a synthetic object in place. Keep its handle stable for all
    // owners, including world/dimension cycles and shared object providers.
    fn bind(&mut self, h: Handle) -> Result<()> {
        let name = self.s.class_name(h).ok_or("missing class")?.to_owned();
        // Check only reachable objects. Removing the layer before saving
        // must not reject a world just because the arena retains a model.
        if name == "org.pepsoft.worldpainter.objects.GenericObject"
            && self.s.number(h, "scriptWorldVolume") == Some(1)
        {
            return Err("java.io.NotSerializableException: org.pepsoft.util.Box".into());
        }
        if name == "org.pepsoft.worldpainter.Platform" {
            let id = self
                .s
                .string_field(h, "id")
                .ok_or("missing wrapper platform")?;
            let platform = self.get(id)?;
            self.s.nodes[h.0] = self.s.node(platform).clone();
            return Ok(());
        }
        if name == "java.util.HashSet" {
            let set = self.hash_set(&name, self.s.set_elements(h)?)?;
            self.s.nodes.swap(h.0, set.0);
            return Ok(());
        }
        if name == "java.io.File" {
            let file = self.file(self.s.reference(h, "path"))?;
            self.s.nodes.swap(h.0, file.0);
            return Ok(());
        }
        if name == "com.google.common.collect.ImmutableMap$SerializedForm" {
            let map = self.hash_map("java.util.LinkedHashMap", self.s.entries(h)?)?;
            self.s.nodes.swap(h.0, map.0);
            return Ok(());
        }
        if let Some(layer) = name
            .strip_prefix(BUILTINS)
            .and_then(|k| self.constants.get(&format!("layer.{k}")))
        {
            self.s.nodes[h.0] = self.s.node(*layer).clone();
            return Ok(());
        }
        // Descriptor binding fills in Java's zero values, so distinguish a
        // missing synthetic scale from an explicit one before binding.
        let default_scale = self.s.field(h, "scale").is_none();
        let new = self.object(&name, &[])?;
        let Node::Object { fields, .. } = std::mem::replace(&mut self.s.nodes[h.0], Node::Null)
        else {
            unreachable!()
        };
        self.s.nodes.swap(new.0, h.0);
        for (key, value) in fields {
            let k = key.strip_prefix(&format!("{name}#")).unwrap_or(&key);
            self.s.set_field(h, k, value)?;
        }
        if name == "org.jnbt.ListTag" {
            let ty = self.s.reference(h, "type");
            if let Some(class) = self.s.text(ty) {
                self.s.set_field(h, "type", Ref(self.get(class)?))?;
            } else if ty == Handle::default() {
                let item = self.s.elements(self.s.reference(h, "value")).next();
                let ty = item
                    .and_then(|v| self.s.class_name(v))
                    .unwrap_or("org.jnbt.ByteTag");
                self.s.set_field(h, "type", Ref(self.get(ty)?))?;
            }
        }
        if name == "org.pepsoft.worldpainter.MixedMaterial" {
            if default_scale {
                self.s.set_field(h, "scale", Float(1.0))?;
            }
            if self.s.reference(h, "name") == Handle::default() {
                let text = self.text("Layer material");
                self.s.set_field(h, "name", Ref(text))?;
            }
        }
        if name == "org.pepsoft.worldpainter.MixedMaterial$Row" && default_scale {
            self.s.set_field(h, "scale", Float(1.0))?;
        }
        if self
            .s
            .instance_of(h, "org.pepsoft.worldpainter.layers.CustomLayer")
        {
            let priority = match name.rsplit('.').next() {
                Some("CombinedLayer") => 55,
                Some("Bo2Layer") => 50,
                Some("PlantLayer") => 35,
                _ => crate::world_io::script_custom::Kind::from_class(&name)
                    .map_or(30, |k| k.priority()),
            };
            self.s.set_field(h, "priority", Number(priority))?;
            if self.s.reference(h, "id") == Handle::default() {
                let id = self.text(&uuid::Uuid::new_v4().to_string());
                self.s.set_field(h, "id", Ref(id))?;
            }
        }
        Ok(())
    }
    fn adapt(&mut self, h: Handle, signature: Handle) -> Result<Handle> {
        if h == Handle::default() || signature == Handle::default() {
            return Ok(h);
        }
        match self.s.node(h) {
            Node::Objects(values, class) if class.0 == 0 => {
                let sig = self
                    .s
                    .text(signature)
                    .ok_or("missing array signature")?
                    .replace('/', ".");
                if sig == "Ljava.util.List;" {
                    return self.list(values.clone());
                }
                if sig == "Ljava.util.Set;" {
                    return self.ordered_set(values.clone());
                }
                let desc = self.descriptor(&sig)?;
                if let Node::Objects(_, c) = &mut self.s.nodes[h.0] {
                    *c = desc;
                }
            }
            Node::Text(_) => {
                let sig = self.s.text(signature).ok_or("missing Java field type")?;
                if sig.starts_with("Lorg/pepsoft/") {
                    let desc = self.descriptor(&sig[1..sig.len() - 1].replace('/', "."))?;
                    return Ok(self.s.append_node(Node::Enum(desc, h)));
                }
            }
            _ => {}
        }
        Ok(h)
    }
    // CombinedLayer.writeObject appends a material only for CUSTOM_n.
    pub fn combined_terrain(&mut self, h: Handle, material: Option<Handle>) -> Result<()> {
        self.s
            .set_field(h, "customTerrainPresent", Number(material.is_some().into()))?;
        let Node::Object {
            annotations,
            annotation_ends,
            ..
        } = &mut self.s.nodes[h.0]
        else {
            return Err("missing combined layer".into());
        };
        let Some((last, previous)) = annotation_ends.split_last_mut() else {
            return Err("missing CombinedLayer.writeObject".into());
        };
        annotations.truncate(previous.last().copied().unwrap_or(0));
        annotations.extend(material);
        *last = annotations.len();
        Ok(())
    }
    pub fn complete(&mut self, roots: &[Handle]) -> Result<()> {
        let mut pending = roots.to_vec();
        let mut seen = HashSet::new();
        while let Some(h) = pending.pop() {
            if h.0 == 0 || !seen.insert(h) {
                continue;
            }
            if self.synthetic(h) {
                self.bind(h)?;
            }
            match self.s.node(h) {
                // Primitive arrays also occur as untyped map values (e.g.
                // WPObject.replaceWithAir), without a field signature.
                Node::PrimitiveArray(kind, _, class) if class.0 == 0 => {
                    let desc = self.descriptor(&format!("[{}", *kind as char))?;
                    if let Node::PrimitiveArray(_, _, c) = &mut self.s.nodes[h.0] {
                        *c = desc;
                    }
                }
                Node::Objects(items, _) => pending.extend(items),
                Node::Object {
                    class, annotations, ..
                } => {
                    pending.extend(annotations);
                    let mut current = *class;
                    while let Node::Descriptor(d) = self.s.node(current) {
                        let count = d.fields.len();
                        let parent = d.parent;
                        for i in 0..count {
                            let Node::Descriptor(d) = self.s.node(current) else {
                                unreachable!()
                            };
                            let (_, key, signature) = &d.fields[i];
                            if signature.0 == 0 {
                                continue;
                            }
                            let key = key.clone();
                            let value = self.s.reference(h, &key);
                            let v = self.adapt(value, *signature)?;
                            if v != value {
                                self.s.set_field(h, &key, Ref(v))?;
                            }
                            pending.push(v);
                        }
                        current = parent;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
