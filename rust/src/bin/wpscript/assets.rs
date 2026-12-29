// SPDX-License-Identifier: GPL-3.0-or-later
use super::mapping;
use flate2::read::GzDecoder;
use serde_json::{json, Value};
use std::{collections::HashMap, fs};
use wp_slope::world_io::{
    script_custom::{Kind, LayerEdit},
    script_material::CoverChanges,
};
use wp_slope::{anvil::Result, object_stream::Stream, tile::Layer, world_io::World2};

use super::models::Tube;
use wp_slope::world_io::scripted::ObjectLayer;
use wp_slope::world_io::scripted::Plants;
enum Source {
    Objects,
    Plants(Plants),
    Cover {
        id: String,
        name: String,
        material: String,
        colour: i32,
    },
    Combined(String, String),
    Custom(Kind, String, String),
    Builtin(Layer),
    Project(usize, Layer),
    File(Vec<u8>),
}
pub struct LayerAsset {
    source: Source,
    bound: HashMap<usize, Layer>,
    object_override: Option<Box<ObjectLayer>>,
    tube: Option<Tube>,
    plant_override: Option<Box<Plants>>,
    edits: std::collections::BTreeMap<String, LayerEdit>,
}
impl LayerAsset {
    pub fn objects(config: ObjectLayer, tube: Tube) -> Self {
        Self {
            source: Source::Objects,
            bound: HashMap::new(),
            plant_override: None,
            edits: Default::default(),
            object_override: Some(Box::new(config)),
            tube: Some(tube),
        }
    }
    pub fn stored_image(&self, worlds: &[World2], field: &str) -> Result<Option<image::RgbaImage>> {
        match self.source {
            Source::File(_) => {
                let s = self.file_stream()?;
                super::preview::stored_image(&s, *s.roots.first().ok_or("empty layer")?, field)
            }
            Source::Project(id, key) => {
                let w = &worlds[id];
                super::preview::stored_image(&w.stream, w.script_layer_handle(key), field)
            }
            _ => Ok(None),
        }
    }
    pub fn provider(&mut self, worlds: &mut [World2]) -> Result<&Tube> {
        if self.tube.is_none() {
            let tube = match &self.source {
                Source::Project(id, key) => {
                    let w = &worlds[*id];
                    Tube::read(&w.stream, w.script_layer_handle(*key))?
                }
                Source::File(_) => {
                    let s = self.file_stream()?;
                    Tube::read(&s, *s.roots.first().ok_or("empty object layer")?)?
                }
                _ => return Err("missing object provider".into()),
            };
            for (&id, &key) in &self.bound {
                tube.attach(id, &mut worlds[id], key)?;
            }
            self.tube = Some(tube);
        }
        Ok(self.tube.as_ref().unwrap())
    }
    pub fn update_objects(
        &mut self,
        worlds: &mut [World2],
        config: ObjectLayer,
        tube: Option<Tube>,
    ) -> Result<()> {
        for (&id, &key) in &self.bound {
            worlds[id].configure_objects(key, &config)?;
            if let Some(t) = &tube {
                t.install(id, &mut worlds[id], key)?;
            }
        }
        if tube.is_some() {
            self.tube = tube;
        }
        self.object_override = Some(Box::new(config));
        Ok(())
    }
    pub fn plants(config: Plants) -> Self {
        Self {
            source: Source::Plants(config),
            bound: HashMap::new(),
            plant_override: None,
            object_override: None,
            tube: None,
            edits: Default::default(),
        }
    }
    pub fn update_plants(&mut self, worlds: &mut [World2], config: Plants) -> Result<()> {
        if !matches!(
            self.source,
            Source::Plants(_) | Source::Project(..) | Source::File(_)
        ) {
            return Err("expected a plant layer".into());
        }
        for (&i, &key) in &self.bound {
            worlds[i].plant_layer(&config, Some(key))?;
        }
        match &mut self.source {
            Source::Plants(v) => *v = config,
            Source::File(_) => self.plant_override = Some(Box::new(config)),
            _ => {}
        }
        Ok(())
    }
    pub fn new_combined(id: String, name: String) -> Self {
        Self::unbound(Source::Combined(id, name))
    }
    pub fn new_custom(kind: Kind, id: String, name: String) -> Self {
        Self::unbound(Source::Custom(kind, id, name))
    }
    fn unbound(source: Source) -> Self {
        Self {
            source,
            bound: HashMap::new(),
            plant_override: None,
            object_override: None,
            tube: None,
            edits: Default::default(),
        }
    }
    pub fn is_bound(&self, wi: usize) -> bool {
        self.bound.contains_key(&wi)
    }
    pub fn file_stream(&self) -> Result<Stream> {
        let Source::File(data) = &self.source else {
            return Err("expected layer file".into());
        };
        Stream::read_one(GzDecoder::new(data.as_slice()))
    }
    pub fn embedded(
        s: &Stream,
        h: wp_slope::object_stream::Handle,
        terrains: &mut Vec<Vec<u8>>,
    ) -> Result<(Self, Value)> {
        let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        s.write_part(&mut writer, &[h])?;
        let data = writer.finish()?;
        let info = Self::file_info(&data, terrains)?;
        Ok((
            Self {
                source: Source::File(data),
                bound: HashMap::new(),
                plant_override: None,
                object_override: None,
                tube: None,
                edits: Default::default(),
            },
            info,
        ))
    }
    fn file_info(bytes: &[u8], terrains: &mut Vec<Vec<u8>>) -> Result<Value> {
        let s = Stream::read_one(GzDecoder::new(bytes))?;
        let &h = s.roots.first().ok_or("empty layer")?;
        if !s.instance_of(h, "org.pepsoft.worldpainter.layers.Layer") {
            return Err("not a layer".into());
        }
        let size = s.text(s.reference(h, "dataSize")).ok_or("not a layer")?;
        let mut info = json!({"name":s.text(s.reference(h,"name")),"size":size,
                "id":s.text(s.reference(h,"id")),"priority":s.number(h,"priority"),
                "description":s.text(s.reference(h,"description"))});
        let mixed = s.reference(h, "mixedMaterial");
        let material = if mixed != Default::default() {
            // A layer can be inspected and its material installed in another
            // world before the layer itself has been painted.
            let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            s.write_part(&mut writer, &[mixed])?;
            let mut material = super::host::material_info(&s, mixed);
            material["index"] = json!(terrains.len());
            terrains.push(writer.finish()?);
            material
        } else {
            Value::Null
        };
        super::host::custom_layer_info(&mut info, &s, h, material);
        if s.class_name(h) == Some(wp_slope::world_io::script_objects::CLASS) {
            info["objectLayer"] = json!(s.object_settings(h));
        }
        if s.class_name(h) == Some(wp_slope::plants::CLASS) {
            info["plants"] = json!(s.plant_settings(h));
        }
        if s.class_name(h) == Some(wp_slope::world_io::script_combined::CLASS) {
            info["combined"] = json!(s.combined_settings(h));
        }
        Ok(info)
    }
    pub fn load(
        worlds: &[World2],
        terrains: &mut Vec<Vec<u8>>,
        world: Option<usize>,
        name: Option<&str>,
        file: Option<&str>,
    ) -> Result<(Self, Value)> {
        let (source, info) = if let Some(file) = file {
            let bytes = fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let info = Self::file_info(&bytes, terrains)?;
            (Source::File(bytes), info)
        } else {
            let name = name.ok_or("name not set")?;
            let (source, l) = if let Some(id) = world {
                let w = worlds.get(id).ok_or("unknown world")?;
                let layer = w
                    .layer_by_name(name)
                    .or_else(|| {
                        mapping::builtin(name).filter(|l| {
                            w.dimensions
                                .values()
                                .any(|p| p.dimension.tiles().any(|t| t.layers().any(|x| x == *l)))
                        })
                    })
                    .ok_or_else(|| format!("World contains no layer named \"{name}\""))?;
                (Source::Project(id, layer), layer)
            } else {
                let layer = mapping::builtin(name).ok_or_else(|| {
                    format!("No default layer named \"{name}\" exists and no world specified")
                })?;
                (Source::Builtin(layer), layer)
            };
            (source, json!({"name":name,"size":mapping::size(l)}))
        };
        Ok((
            Self {
                source,
                bound: HashMap::new(),
                plant_override: None,
                object_override: None,
                tube: None,
                edits: Default::default(),
            },
            info,
        ))
    }
    pub fn bind(
        assets: &mut Vec<Self>,
        index: usize,
        id: usize,
        worlds: &mut [World2],
    ) -> Result<Layer> {
        let asset = assets.get_mut(index).ok_or("unknown layer")?;
        if let Some(&key) = asset.bound.get(&id) {
            return Ok(key);
        }
        let world = worlds.get_mut(id).ok_or("unknown layer world")?;
        let layer = match &asset.source {
            Source::Objects => world.new_object_layer(
                asset
                    .object_override
                    .as_ref()
                    .ok_or("missing layer settings")?,
            )?,
            Source::Cover {
                id,
                name,
                material,
                colour,
            } => world.new_cover(id, name, material, *colour)?,
            Source::Custom(kind, id, name) => world.new_scalar_layer(*kind, id, name)?,
            Source::Combined(id, name) => world.new_combined(id, name)?,
            Source::Plants(config) => world.plant_layer(config, None)?,
            Source::Builtin(l) => *l,
            Source::Project(source, key) => {
                let (local, children) = if *source == id {
                    (*key, vec![])
                } else {
                    let [origin, destination] = worlds
                        .get_disjoint_mut([*source, id])
                        .map_err(|_| "missing layer world")?;
                    destination.import_project_layer(origin, *key)?
                };
                let source = *source;
                if let Some(t) = &asset.tube {
                    t.attach(id, &mut worlds[id], local)?;
                }
                asset.bound.insert(id, local);
                for (child, dest) in children {
                    let i = Self::reference(assets, source, child);
                    if let Some(t) = &assets[i].tube {
                        t.attach(id, &mut worlds[id], dest)?;
                    }
                    assets[i].bound.insert(id, dest);
                }
                return Ok(local);
            }
            Source::File(data) => world.import_layer(data)?,
        };
        if matches!(asset.source, Source::File(_)) {
            if let Some(c) = &asset.object_override {
                world.configure_objects(layer, c)?;
            }
        }
        if let Some(t) = &asset.tube {
            t.install(id, world, layer)?;
        }
        if let Some(config) = &asset.plant_override {
            world.plant_layer(config, Some(layer))?;
        }
        for edit in asset.edits.values() {
            world.edit_script_layer(layer, edit)?;
        }
        asset.bound.insert(id, layer);
        Ok(layer)
    }
    pub fn cover(id: String, name: String, material: String, colour: i32, bytes: Vec<u8>) -> Self {
        let edit = CoverChanges {
            material: Some(bytes),
            ..Default::default()
        };
        Self {
            source: Source::Cover {
                id,
                name,
                material,
                colour,
            },
            bound: HashMap::new(),
            plant_override: None,
            object_override: None,
            tube: None,
            edits: std::collections::BTreeMap::from([("material".into(), LayerEdit::Cover(edit))]),
        }
    }
    pub fn set(&mut self, worlds: &mut [World2], key: &str, edit: LayerEdit) -> Result<()> {
        for (&i, &layer) in &self.bound {
            worlds[i].edit_script_layer(layer, &edit)?;
        }
        self.edits.insert(key.into(), edit);
        Ok(())
    }
    pub fn project_key(&self) -> Option<(usize, Layer)> {
        if let Source::Project(wi, key) = self.source {
            Some((wi, key))
        } else {
            None
        }
    }
    pub fn builtin_key(&self) -> Option<Layer> {
        if let Source::Builtin(key) = self.source {
            Some(key)
        } else {
            None
        }
    }
    pub fn builtin_reference(assets: &mut Vec<Self>, key: Layer) -> usize {
        if let Some(i) = assets.iter().position(|a| a.builtin_key() == Some(key)) {
            return i;
        }
        assets.push(Self {
            source: Source::Builtin(key),
            bound: HashMap::new(),
            plant_override: None,
            object_override: None,
            tube: None,
            edits: Default::default(),
        });
        assets.len() - 1
    }
    pub fn reference(assets: &mut Vec<Self>, wi: usize, key: Layer) -> usize {
        if matches!(key.id, wp_slope::tile::LayerId::Builtin(_)) {
            return Self::builtin_reference(assets, key);
        }

        if let Some(i) = assets
            .iter()
            .position(|asset| asset.bound.get(&wi) == Some(&key))
        {
            return i;
        }
        assets.push(Self {
            source: Source::Project(wi, key),
            bound: HashMap::from([(wi, key)]),
            plant_override: None,
            object_override: None,
            tube: None,
            edits: Default::default(),
        });
        assets.len() - 1
    }
}
