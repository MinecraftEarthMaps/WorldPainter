// SPDX-License-Identifier: GPL-3.0-or-later
//! Bo2Layer and its script-visible object graph. Preserve the original
//! WPObject class, entity tags and unknown attributes when copying models.
mod bo;
mod entities;
mod nbt;
mod wrappers;
use super::{script_combined::CustomSettings, scripted::GenericObject, *};
use crate::{
    materials::NamedPalette,
    object_stream::Field::{Number, Ref},
    objects::Object,
};
use serde::{Deserialize, Serialize};
pub use wrappers::Wrapper;

pub const CLASS: &str = "org.pepsoft.worldpainter.layers.Bo2Layer";
const GENERIC: &str = "org.pepsoft.worldpainter.objects.GenericObject";
const TUBE: &str = "org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube";
const PAINT: &str = "org.pepsoft.worldpainter.layers.CustomLayer#colour";

/// Bo2Layer.readObject repairs legacy fields only on deserialization.
/// A later script setter can deliberately assign zero to either field.
pub(crate) fn restore_layer(
    fields: &mut std::collections::BTreeMap<std::sync::Arc<str>, crate::object_stream::Field>,
) {
    if matches!(fields.get("density"), None | Some(Number(0))) {
        fields.insert("density".into(), Number(20));
    }
    if matches!(fields.get("gridX"), None | Some(Number(0))) {
        fields.insert("gridX".into(), Number(1));
        fields.insert("gridY".into(), Number(1));
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectLayer {
    pub id: Option<String>,
    #[serde(flatten)]
    pub custom: CustomSettings,
    pub density: i32,
    pub grid_x: i32,
    pub grid_y: i32,
    pub random_displacement: i32,
    #[serde(skip_deserializing)]
    pub files: Vec<String>,
}
impl Stream {
    pub fn object_settings(&self, h: Handle) -> ObjectLayer {
        let mut custom = self.custom_settings(h);
        // Bo2Layer shadows CustomLayer.colour with a deprecated field.
        let legacy = self.int(h, "colour", 0);
        custom.colour = if legacy == 0 {
            self.int(h, PAINT, -1)
        } else {
            legacy | 0xff000000u32 as i32
        };
        let files = self
            .list(self.reference(h, "files"))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| self.string_field(f, "path").map(str::to_owned))
            .collect();
        ObjectLayer {
            files,
            id: self.string_field(h, "id").map(str::to_owned),
            custom,
            density: self.int(h, "density", 20),
            grid_x: self.int(h, "gridX", 1),
            grid_y: self.int(h, "gridY", 1),
            random_displacement: self.int(h, "randomDisplacement", 0),
        }
    }
    /// A direct Bo2ObjectProvider and a one-element Bo2ObjectTube have
    /// different script types and only the tube consults object frequencies.
    pub fn object_frequencies(&self, layer: Handle, items: &[Handle]) -> Result<Option<Vec<i32>>> {
        let provider = self.reference(layer, "objectProvider");
        if self.class_name(provider) != Some(TUBE) {
            return Ok(None);
        }
        if let Some(saved) = self.tube_selections.get(&provider) {
            return Ok(Some(saved.weights.to_vec()));
        }
        let mut weights = Vec::with_capacity(items.len());
        for &h in items {
            let attrs = self.entries(self.reference(h, "attributes"))?;
            weights.push(
                attrs
                    .into_iter()
                    .find_map(|(k, v)| {
                        (self.text(k) == Some("WPObject.frequency"))
                            .then(|| self.int(v, "value", 100))
                    })
                    .unwrap_or(100),
            );
        }
        Ok(Some(weights))
    }
    pub(crate) fn selection_members(&self, provider: Handle) -> Handle {
        self.tube_selections.get(&provider).map_or_else(
            || self.reference(provider, "objects"),
            |selection| selection.objects,
        )
    }

    pub fn object_tube(&self, h: Handle) -> Result<(String, Vec<Handle>)> {
        let p = self.reference(h, "objectProvider");
        let items = if self.class_name(p) == Some(TUBE) {
            self.list(self.selection_members(p))?
        } else if p != Handle::default() {
            vec![p]
        } else {
            return Err("missing object provider".into());
        };
        Ok((
            self.string_field(p, "name").unwrap_or_default().to_owned(),
            items,
        ))
    }
}
impl World2 {
    pub fn new_object_layer(&mut self, c: &ObjectLayer) -> Result<Layer> {
        let (key, _) = match &c.id {
            Some(id) => self.script_layer_with_id(CLASS, &c.custom.name, "NIBBLE", id)?,
            None => self.script_layer(CLASS, &c.custom.name, "NIBBLE")?,
        };
        self.configure_objects(key, c)?;
        Ok(key)
    }
    pub fn configure_objects(&mut self, key: Layer, c: &ObjectLayer) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        if s.class_name(h) != Some(CLASS) {
            return Err("expected Bo2Layer".into());
        }
        s.write_custom_settings(h, &c.custom)?;
        for (k, n) in [
            ("colour", 0),
            (PAINT, c.custom.colour),
            ("version", 4),
            ("density", c.density),
            ("gridX", c.grid_x),
            ("gridY", c.grid_y),
            ("randomDisplacement", c.random_displacement),
        ] {
            s.set_field(h, k, Number(n.into()))?;
        }
        Ok(())
    }
    pub fn remember_object_frequencies(&mut self, key: Layer, weights: &[i32]) {
        let provider = self
            .stream
            .reference(self.script_layer_handle(key), "objectProvider");
        let objects = self.stream.selection_members(provider);
        self.stream.tube_selections.insert(
            provider,
            crate::object_stream::TubeSelection {
                objects,
                weights: weights.into(),
            },
        );
    }

    /// The list passed to Collections.unmodifiableList is still mutable
    /// through its original owner. Keep the selector's old backing list.
    pub fn update_object_members(&mut self, key: Layer, members: Vec<Handle>) -> Result<()> {
        let layer = self.script_layer_handle(key);
        let s = &mut self.stream;
        let provider = s.reference(layer, "objectProvider");
        let original = s
            .tube_selections
            .get(&provider)
            .ok_or("missing object selector")?
            .objects;
        let current = s.reference(provider, "objects");
        if current == original {
            let list = s.append_node(Node::Objects(members, Handle::default()));
            s.set_field(provider, "objects", Ref(list))?;
        } else {
            s.set_list_items(current, members)?;
        }
        Ok(())
    }
    pub fn set_object_provider(&mut self, key: Layer, provider: Handle) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        if s.class_name(h) != Some(CLASS) {
            return Err("expected Bo2Layer".into());
        }
        let files = s.append_node(Node::Objects(vec![], Handle::default()));
        s.set_field(h, "files", Ref(files))?;
        s.set_field(h, "objectProvider", Ref(provider))
    }
    pub fn set_object_tube(&mut self, key: Layer, name: &str, entries: Vec<Handle>) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        if s.class_name(h) != Some(CLASS) {
            return Err("expected Bo2Layer".into());
        }
        let objects = s.append_node(Node::Objects(entries, Handle::default()));
        let name = s.text_node(name);
        let p = s.object(TUBE, &[("name", Ref(name)), ("objects", Ref(objects))]);
        self.set_object_provider(key, p)
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum BlockState {
    Named(String),
    Numbered(i32, i32),
}
/// Each model owns its source graph until attached to a destination. An
/// object listed repeatedly by a provider gets one handle per destination.
pub struct ScriptModel {
    source: Stream,
    root: Handle,
    bound: HashMap<usize, Handle>,
    decoded: Option<(Object, NamedPalette)>,
    // Separate from the placement mask, which may omit explicit air.
    structure_cells: Option<HashMap<[i32; 3], Handle>>,
}
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    class_name: String,
    wrapper: Option<Wrapper>,
    ignore_air: Option<bool>,
    replace_with_air: Option<[i32; 2]>,
    replace_with_air_material: Option<String>,
    name: String,
    size: [i32; 3],
    offset: Option<[i32; 3]>,
    attributes: HashMap<String, i32>,
    extra: Vec<(String, serde_json::Value)>,
    file: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    #[serde(skip)]
    Volume(Box<GenericObject>),
    Name(String),
    Entities {
        tile: bool,
        items: Vec<entities::Entity>,
    },
    File(Option<String>),
    Offset(Option<[i32; 3]>),
    Attribute(String, Option<i32>),
    Extra(String, Option<serde_json::Value>),
    IgnoreAir(Option<bool>),
    ReplaceWithAir(Option<[i32; 2]>),
    ReplaceWithAirMaterial(Option<super::scripted::Material>),
}
impl Edit {
    fn apply(&self, s: &mut Stream, h: Handle) -> Result<()> {
        let (key, value) = match self {
            Self::Volume(obj) => {
                if s.class_name(h) != Some(GENERIC) {
                    return Err("expected a volume-backed GenericObject".into());
                }
                let data = s.generic_cells(obj);
                s.replace_elements(s.reference(h, "data"), data)?;
                return Self::Offset((obj.offset != [0; 3]).then_some(obj.offset)).apply(s, h);
            }
            Self::Entities { tile, items } => return entities::replace(s, h, *tile, items),
            Self::Name(name) => {
                let name = s.text_node(name);
                return s.set_field(h, "name", Ref(name));
            }
            Self::File(v) => (
                "file",
                v.as_ref().map(|path| {
                    let path = s.text_node(path);
                    s.object("java.io.File", &[("path", Ref(path))])
                }),
            ),
            Self::Offset(v) => (
                "offset",
                v.map(|[x, y, z]| {
                    s.object(
                        "javax.vecmath.Point3i",
                        &[
                            ("x", Number(x.into())),
                            ("y", Number(y.into())),
                            ("z", Number(z.into())),
                        ],
                    )
                }),
            ),
            Self::IgnoreAir(v) => (
                "ignoreAir",
                v.map(|flag| s.object("java.lang.Boolean", &[("value", Number(flag.into()))])),
            ),
            Self::ReplaceWithAir(v) => (
                "replaceWithAir",
                v.map(|ids| {
                    s.append_node(Node::PrimitiveArray(
                        b'I',
                        ids.into_iter().flat_map(i32::to_be_bytes).collect(),
                        Handle::default(),
                    ))
                }),
            ),
            Self::ReplaceWithAirMaterial(v) => (
                "replaceWithAirMaterial",
                v.as_ref().map(|m| s.material_node(m)),
            ),
            Self::Extra(key, items) => (
                key.as_str(),
                items
                    .as_ref()
                    .map(|data| s.import_attribute(serde_json::from_value(data.clone())?))
                    .transpose()?,
            ),
            Self::Attribute(k, v) => (
                k.as_str(),
                v.map(|n| match k.as_str() {
                    "frequency" | "collisionMode" | "undergroundMode" | "leafDecay"
                    | "heightMode" | "verticalOffset" | "yVariation" => s.boxed_int(n),
                    _ => s.object("java.lang.Boolean", &[("value", Number((n != 0).into()))]),
                }),
            ),
        };
        let key = if matches!(self, Self::Extra(..)) {
            key.to_owned()
        } else if matches!(self, Self::IgnoreAir(_)) {
            "Structure.ignoreAir".to_owned()
        } else {
            format!("WPObject.{key}")
        };
        let mut entries = s.entries(s.reference(h, "attributes"))?;
        entries.retain(|&(k, _)| s.text(k) != Some(&key));
        if let Some(v) = value {
            entries.push((s.text_node(&key), v));
        }
        let attrs = if entries.is_empty() && s.class_name(h) == Some(GENERIC) {
            Handle::default()
        } else {
            s.map_node(entries)
        };
        s.set_field(h, "attributes", Ref(attrs))
    }
}
impl ScriptModel {
    pub fn from_file(obj: GenericObject, path: String) -> Result<(Self, Info)> {
        Self::generic(obj, Some(path), false)
    }

    // A MinecraftWorldObject shares GenericObject's block representation
    // during generation. Its non-transient Box is not Serializable, though.
    pub fn volume(obj: GenericObject) -> Result<(Self, Info)> {
        let (mut model, info) = Self::generic(obj, None, false)?;
        model
            .source
            .set_field(model.root, "scriptWorldVolume", Number(1))?;
        Ok((model, info))
    }
    pub fn generic(obj: GenericObject, path: Option<String>, copy: bool) -> Result<(Self, Info)> {
        let mut source = Stream::empty();
        let root = source.generic_data(&obj, copy)?;
        if obj.offset == [0; 3] {
            Edit::Offset(None).apply(&mut source, root)?;
        }
        if let Some(file) = &path {
            Edit::File(Some(file.clone())).apply(&mut source, root)?;
        }
        if obj.entities.is_empty() {
            source.set_field(root, "entities", Ref(Handle::default()))?;
        }
        if obj.tile_entities.is_empty() {
            source.set_field(root, "tileEntities", Ref(Handle::default()))?;
        }
        let info = Info {
            name: obj.name,
            size: obj.size,
            offset: (obj.offset != [0; 3]).then_some(obj.offset),
            attributes: obj.attributes.into_iter().collect(),
            file: path,
            class_name: GENERIC.into(),
            ..Default::default()
        };
        Ok((
            Self {
                source,
                root,
                bound: HashMap::new(),
                structure_cells: None,
                decoded: None,
            },
            info,
        ))
    }
    pub fn copy(s: &Stream, h: Handle) -> Result<Self> {
        let mut source = Stream::empty();
        let root = source.import_graph(s, h)?;
        Ok(Self {
            source,
            root,
            bound: HashMap::new(),
            structure_cells: None,
            decoded: None,
        })
    }
    pub fn duplicate(&self) -> Result<Self> {
        Self::copy(&self.source, self.root)
    }
    fn decoded(&mut self) -> Result<&(Object, NamedPalette)> {
        if self.decoded.is_none() {
            let mut p = NamedPalette::new(0);
            let obj = Object::load(&self.source, self.root, &mut p)?;
            self.decoded = Some((obj, p));
        }
        Ok(self.decoded.as_ref().unwrap())
    }
    pub fn info(&mut self) -> Result<Info> {
        let s = &self.source;
        let wrapper = Wrapper::read(s, self.root);
        let mut base = self.root;
        let mut seen = std::collections::HashSet::new();
        while Wrapper::read(s, base).is_some() {
            if !seen.insert(base) {
                return Err("cyclic object wrapper".into());
            }
            base = s.reference(base, "object");
        }
        let name = s.string_field(base, "name").unwrap_or_default().to_owned();
        let attrs = s.entries(s.reference(self.root, "attributes"))?;
        let has_offset = attrs
            .iter()
            .any(|&(k, _)| s.text(k) == Some("WPObject.offset"));
        let class_name = s.class_name(self.root).unwrap_or_default().to_owned();
        let mut extra = Vec::new();
        let mut ignore_air = None;
        let mut replace_with_air = None;
        let mut replace_with_air_material = None;
        for &(k, v) in &attrs {
            match s.text(k) {
                Some("Structure.ignoreAir") => ignore_air = Some(s.int(v, "value", 1) != 0),
                Some("WPObject.replaceWithAirMaterial") => {
                    replace_with_air_material = Some(s.material_key(v)?.0)
                }
                Some("WPObject.replaceWithAir") => {
                    if let Node::PrimitiveArray(b'I', bytes, _) = s.node(v) {
                        if bytes.len() == 8 {
                            replace_with_air = Some([
                                i32::from_be_bytes(bytes[..4].try_into()?),
                                i32::from_be_bytes(bytes[4..].try_into()?),
                            ]);
                        }
                    }
                }
                Some(key) if !matches!(key, "WPObject.offset" | "WPObject.file") => {
                    // Preserve plugin entries in the arena even if their class
                    // has no representation in the scripting context.
                    if let Ok(items) = s.attribute_items(v) {
                        extra.push((key.to_owned(), serde_json::to_value(items)?));
                    }
                }
                _ => {}
            }
        }
        // Constructors permit wrappers whose entities cannot be exported
        // (notably SkewedObject). Inspect attributes without rendering them.
        let outer = wrapper.as_ref().map(|_| {
            let point = |h| ["x", "y", "z"].map(|key| s.int(h, key, 0));
            let size = point(s.reference(self.root, "dimensions"));
            let mut offset = [0; 3];
            let mut attributes = HashMap::new();
            for &(key, v) in &attrs {
                if let Some(key) = s.text(key).and_then(|k| k.strip_prefix("WPObject.")) {
                    if key == "offset" {
                        offset = point(v);
                    } else if let Some(n) = s.number(v, "value") {
                        attributes.insert(key.into(), n as i32);
                    }
                }
            }
            (size, offset, attributes)
        });
        let file = attrs.into_iter().find_map(|(k, v)| {
            (s.text(k) == Some("WPObject.file"))
                .then(|| s.string_field(v, "path").map(str::to_owned))
                .flatten()
        });
        let (size, offset, attributes) = match outer {
            Some(v) => v,
            None => {
                let (o, _) = self.decoded()?;
                (o.size, o.offset, o.attributes.clone())
            }
        };
        Ok(Info {
            wrapper,
            class_name,
            ignore_air,
            replace_with_air,
            replace_with_air_material,
            name,
            size,
            offset: (has_offset || offset != [0; 3]).then_some(offset),
            attributes,
            extra,
            file,
        })
    }
    pub fn guess_connections(&mut self) -> Result<bool> {
        self.decoded()?;
        let (o, p) = self.decoded.as_mut().unwrap();
        o.guess_connect_blocks(p);
        Ok(o.flag("connectBlocks", false))
    }
    pub fn guestimate_offset(&mut self) -> Result<Option<[i32; 3]>> {
        Ok(self.decoded()?.0.guestimate_offset())
    }
    pub fn schem_palette(&self) -> Result<Vec<Option<String>>> {
        let s = &self.source;
        s.elements(s.reference(self.root, "palette"))
            .map(|entry| {
                if entry == Handle::default() {
                    Ok(None)
                } else {
                    Ok(Some(s.material_key(entry)?.0))
                }
            })
            .collect()
    }
    pub fn material(&mut self, pos: [i32; 3], mask: bool) -> Result<Option<BlockState>> {
        let s = &self.source;
        let h = self.root;
        if s.class_name(h) == Some(GENERIC) {
            // GenericObject indexes the flat array directly, including for
            // masks. A null slot is transparent, an explicit AIR is painted.
            let [x, y, z] = pos;
            let w = s.int(h, "dimX", 0);
            let l = s.int(h, "dimY", 0);
            let index = x.wrapping_add(w.wrapping_mul(y.wrapping_add(l.wrapping_mul(z))));
            let Node::Objects(data, _) = s.node(s.reference(h, "data")) else {
                return Err("invalid GenericObject material array".into());
            };
            let m = *data
                .get(index as usize)
                .ok_or("ArrayIndexOutOfBoundsException")?;
            if m == Handle::default() {
                return Ok(None);
            }
            return Ok(Some(BlockState::Named(if mask {
                String::new()
            } else {
                s.material_key(m)?.0
            })));
        }
        if !mask && s.class_name(h) == Some(nbt::STRUCTURE) {
            if self.structure_cells.is_none() {
                let mut cells = HashMap::new();
                for (coord, mat) in s.entries(s.reference(h, "blocks"))? {
                    cells.insert(["x", "y", "z"].map(|k| s.int(coord, k, 0)), mat);
                }
                self.structure_cells = Some(cells);
            }
            return self
                .structure_cells
                .as_ref()
                .and_then(|c| c.get(&pos))
                .filter(|&&m| m != Handle::default())
                .map(|&m| Ok(BlockState::Named(s.material_key(m)?.0)))
                .transpose();
        }
        if s.class_name(h) == Some(nbt::SCHEM) {
            let [w, l, height] = ["width", "length", "height"].map(|k| s.int(h, k, 0));
            if !pos
                .into_iter()
                .zip([w, l, height])
                .all(|(v, n)| (0..n).contains(&v))
            {
                return Err("outside schematic".into());
            }
            if !mask {
                let [x, y, z] = pos.map(|v| v as usize);
                let i = 4 * (x + w as usize * (y + l as usize * z));
                let data = s.array(h, "blocks", b'I')?;
                let index = u32::from_be_bytes(
                    data.get(i..i + 4)
                        .ok_or("short Schem block array")?
                        .try_into()?,
                ) as usize;
                let Node::Objects(entries, _) = s.node(s.reference(h, "palette")) else {
                    return Err("invalid Schem palette".into());
                };
                let m = *entries.get(index).ok_or("invalid Schem palette index")?;
                return if m == Handle::default() {
                    Ok(None)
                } else {
                    Ok(Some(BlockState::Named(s.material_key(m)?.0)))
                };
            }
        }
        if !mask && s.class_name(h) == Some("org.pepsoft.worldpainter.layers.bo2.Schematic") {
            let [x, y, z] = pos;
            let w = s.int(h, "width", 0);
            let l = s.int(h, "length", 0);
            if !(0..w).contains(&x)
                || !(0..l).contains(&y)
                || !(0..s.int(h, "height", 0)).contains(&z)
            {
                return Err("outside schematic".into());
            }
            let i = x as usize + w as usize * (y as usize + l as usize * z as usize);
            let low = *s
                .array(h, "blocks", b'B')?
                .get(i)
                .ok_or("short Blocks array")?;
            let data = *s.array(h, "data", b'B')?.get(i).ok_or("short Data array")?;
            let high = if s.reference(h, "addBlocks") == Handle::default() {
                0
            } else {
                (*s.array(h, "addBlocks", b'B')?
                    .get(i / 2)
                    .ok_or("short AddBlocks array")?
                    >> (4 * (i & 1)))
                    & 15
            };
            return Ok(Some(BlockState::Numbered(
                i32::from(low) + (i32::from(high) << 8),
                i32::from(data & 15),
            )));
        }
        let (o, p) = self.decoded()?;
        Ok(o.blocks
            .binary_search_by_key(&pos, |v| v.pos)
            .ok()
            .map(|i| {
                if mask {
                    BlockState::Named(String::new())
                } else {
                    BlockState::Named(p.state(o.blocks[i].sample()).to_owned())
                }
            }))
    }
    pub fn attach(&mut self, wi: usize, h: Handle) {
        self.bound.insert(wi, h);
    }
    pub fn bind(&mut self, wi: usize, world: &mut World2) -> Result<Handle> {
        if let Some(h) = self.bound.get(&wi) {
            return Ok(*h);
        }
        let h = world.stream.import_graph(&self.source, self.root)?;
        self.attach(wi, h);
        Ok(h)
    }
    pub fn edit(&mut self, worlds: &mut [World2], edit: Edit) -> Result<()> {
        self.edit_child(worlds, 0, &edit)
    }
}

impl ScriptModel {
    /// Schematic.load retains the raw block arrays so a numbered block
    /// keeps its original id and data across platform changes and saves.
    pub fn schematic<'a>(
        path: impl Into<Option<&'a str>>,
        name: &str,
        nbt: fastnbt::Value,
    ) -> Result<(Self, Info)> {
        use fastnbt::Value as V;
        let V::Compound(c) = &nbt else {
            return Err("expected a schematic compound".into());
        };
        let Some(V::String(materials)) = c.get("Materials") else {
            return Err("missing schematic Materials".into());
        };
        if !materials.eq_ignore_ascii_case("Alpha") {
            return Err(format!("unsupported schematic materials {materials}").into());
        }
        let mut s = Stream::empty();
        let tag = s.jnbt_node("Schematic", &nbt);
        let fields = s
            .entries(s.reference(tag, "value"))?
            .into_iter()
            .filter_map(|(k, v)| Some((s.text(k)?.to_owned(), s.reference(v, "value"))))
            .collect::<HashMap<_, _>>();
        let mut metadata = GenericObject::default();
        if let Some(V::List(items)) = c.get("Entities") {
            for entity in items {
                let V::Compound(e) = entity else {
                    return Err("invalid schematic entity".into());
                };
                let Some(V::List(pos)) = e.get("Pos") else {
                    return Err("missing schematic entity Pos".into());
                };
                let [V::Double(x), V::Double(y), V::Double(z)] = pos.as_slice() else {
                    return Err("invalid schematic entity Pos".into());
                };
                metadata.entities.push(([*x, *y, *z], entity.clone()));
            }
        }
        if let Some(V::List(tiles)) = c.get("TileEntities") {
            metadata.tile_entities = tiles.clone();
        }
        let (entities, tiles) = s.object_entities(&metadata);
        let entities = if metadata.entities.is_empty() {
            Handle::default()
        } else {
            entities
        };
        let tiles = if metadata.tile_entities.is_empty() {
            Handle::default()
        } else {
            tiles
        };
        let name = s.text_node(name);
        let [x, y, z] = ["Width", "Length", "Height"].map(|k| match c.get(k) {
            Some(V::Short(v)) => i32::from(*v),
            _ => 0,
        });
        if x <= 0 || y <= 0 || z <= 0 {
            return Err("invalid schematic dimensions".into());
        }
        let dims = s.object(
            "javax.vecmath.Point3i",
            &[
                ("x", Number(x.into())),
                ("y", Number(y.into())),
                ("z", Number(z.into())),
            ],
        );
        let root = s.object(
            "org.pepsoft.worldpainter.layers.bo2.Schematic",
            &[
                ("tag", Ref(tag)),
                ("name", Ref(name)),
                ("version", Number(3)),
                ("dimensions", Ref(dims)),
                ("width", Number(x.into())),
                ("length", Number(y.into())),
                ("height", Number(z.into())),
                ("entities", Ref(entities)),
                ("tileEntities", Ref(tiles)),
            ],
        );
        for (key, field) in [
            ("Materials", "materials"),
            ("Blocks", "blocks"),
            ("AddBlocks", "addBlocks"),
            ("Data", "data"),
        ] {
            if key != "Materials"
                && (key != "AddBlocks" || c.contains_key(key))
                && !matches!(c.get(key), Some(V::ByteArray(_)))
            {
                return Err(format!("missing or invalid schematic {key}").into());
            }
            s.set_field(
                root,
                field,
                Ref(fields.get(key).copied().unwrap_or_default()),
            )?;
        }
        let integer = |key: &str| match c.get(key) {
            Some(V::Int(n)) => *n,
            _ => 0,
        };
        for group in ["Offset", "Origin"] {
            if c.contains_key(&format!("WE{group}X")) {
                for axis in ['X', 'Y', 'Z'] {
                    s.set_field(
                        root,
                        &format!("we{group}{axis}"),
                        Number(integer(&format!("WE{group}{axis}")).into()),
                    )?;
                }
            }
        }
        let mut palette = NamedPalette::new(0);
        let mut object = Object::load(&s, root, &mut palette)?;
        let offset = [
            integer("WEOffsetX"),
            integer("WEOffsetZ"),
            integer("WEOffsetY"),
        ];
        let anchor = if c.contains_key("WEOffsetX")
            && offset
                .into_iter()
                .zip(object.size)
                .all(|(n, d)| n > -d && n <= 0)
        {
            offset
        } else {
            object.guestimate_offset().unwrap_or_default()
        };
        if anchor != [0; 3] {
            Edit::Offset(Some(anchor)).apply(&mut s, root)?;
        }
        object.offset = anchor;
        object.guess_connect_blocks(&palette);
        if object.flag("connectBlocks", false) {
            Edit::Attribute("connectBlocks".into(), Some(1)).apply(&mut s, root)?;
        }
        if let Some(file) = path.into() {
            Edit::File(Some(file.to_owned())).apply(&mut s, root)?;
        }
        let mut model = Self {
            source: s,
            root,
            bound: HashMap::new(),
            structure_cells: None,
            decoded: Some((object, palette)),
        };
        let info = model.info()?;
        Ok((model, info))
    }
}
