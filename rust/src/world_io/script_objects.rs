// SPDX-License-Identifier: GPL-3.0-or-later
//! Bo2Layer and its script-visible object graph. Preserve the original
//! WPObject class, entity tags and unknown attributes when copying models.
use super::{script_combined::CustomSettings, scripted::GenericObject, *};
use crate::{
    materials::NamedPalette,
    object_stream::Field::{Number, Ref},
    objects::Object,
};
use serde::{Deserialize, Serialize};

pub const CLASS: &str = "org.pepsoft.worldpainter.layers.Bo2Layer";
const TUBE: &str = "org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube";
const PAINT: &str = "org.pepsoft.worldpainter.layers.CustomLayer#colour";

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
        let (grid_x, grid_y) = match self.int(h, "gridX", 1) {
            0 => (1, 1),
            x => (x, self.int(h, "gridY", 1)),
        };
        ObjectLayer {
            id: self.string_field(h, "id").map(str::to_owned),
            custom,
            density: match self.int(h, "density", 20) {
                0 => 20,
                n => n,
            },
            grid_x,
            grid_y,
            random_displacement: self.int(h, "randomDisplacement", 0),
        }
    }
    pub fn object_tube(&self, h: Handle) -> Result<(String, Vec<Handle>)> {
        let p = self.reference(h, "objectProvider");
        let items = if self.class_name(p) == Some(TUBE) {
            self.list(self.reference(p, "objects"))?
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
    pub fn set_object_tube(&mut self, key: Layer, name: &str, entries: Vec<Handle>) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        if s.class_name(h) != Some(CLASS) {
            return Err("expected Bo2Layer".into());
        }
        let objects = s.append_node(Node::Objects(entries, Handle::default()));
        let name = s.text_node(name);
        let p = s.object(TUBE, &[("name", Ref(name)), ("objects", Ref(objects))]);
        let files = s.append_node(Node::Objects(vec![], Handle::default()));
        s.set_field(h, "files", Ref(files))?;
        s.set_field(h, "objectProvider", Ref(p))
    }
}

/// Each model owns its source graph until attached to a destination. An
/// object listed repeatedly by a provider gets one handle per destination.
pub struct ScriptModel {
    source: Stream,
    root: Handle,
    bound: HashMap<usize, Handle>,
    decoded: Option<(Object, NamedPalette)>,
}
#[derive(Serialize)]
pub struct Info {
    name: String,
    size: [i32; 3],
    offset: [i32; 3],
    attributes: HashMap<String, i32>,
    file: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edit {
    Name(String),
    File(Option<String>),
    Offset(Option<[i32; 3]>),
    Attribute(String, Option<i32>),
}
impl Edit {
    fn apply(&self, s: &mut Stream, h: Handle) -> Result<()> {
        let (key, value) = match self {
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
            Self::Attribute(k, v) => (
                k.as_str(),
                v.map(|n| match k.as_str() {
                    "frequency" | "collisionMode" | "undergroundMode" | "leafDecay"
                    | "heightMode" | "verticalOffset" | "yVariation" => s.boxed_int(n),
                    _ => s.object("java.lang.Boolean", &[("value", Number((n != 0).into()))]),
                }),
            ),
        };
        let key = format!("WPObject.{key}");
        let mut entries = s.entries(s.reference(h, "attributes"))?;
        entries.retain(|&(k, _)| s.text(k) != Some(&key));
        if let Some(v) = value {
            entries.push((s.text_node(&key), v));
        }
        let attrs = s.map_node(entries);
        s.set_field(h, "attributes", Ref(attrs))
    }
}
impl ScriptModel {
    pub fn from_file(obj: GenericObject, path: String) -> Result<(Self, Info)> {
        let mut source = Stream::empty();
        let root = source.generic_object(&obj)?;
        Edit::File(Some(path.clone())).apply(&mut source, root)?;
        let info = Info {
            name: obj.name,
            size: obj.size,
            offset: obj.offset,
            attributes: obj.attributes.into_iter().collect(),
            file: Some(path),
        };
        Ok((
            Self {
                source,
                root,
                bound: HashMap::new(),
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
        let name = s
            .string_field(self.root, "name")
            .unwrap_or_default()
            .to_owned();
        let file = s
            .entries(s.reference(self.root, "attributes"))?
            .into_iter()
            .find_map(|(k, v)| {
                (s.text(k) == Some("WPObject.file"))
                    .then(|| s.string_field(v, "path").map(str::to_owned))
                    .flatten()
            });
        let (o, _) = self.decoded()?;
        Ok(Info {
            name,
            size: o.size,
            offset: o.offset,
            attributes: o.attributes.clone(),
            file,
        })
    }
    pub fn material(&mut self, pos: [i32; 3], mask: bool) -> Result<Option<String>> {
        let (o, p) = self.decoded()?;
        Ok(o.blocks
            .binary_search_by_key(&pos, |v| v.pos)
            .ok()
            .map(|i| {
                if mask {
                    String::new()
                } else {
                    p.state(o.blocks[i].sample()).to_owned()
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
        edit.apply(&mut self.source, self.root)?;
        self.decoded = None;
        for (&wi, &h) in &self.bound {
            edit.apply(&mut worlds[wi].stream, h)?;
        }
        Ok(())
    }
}
