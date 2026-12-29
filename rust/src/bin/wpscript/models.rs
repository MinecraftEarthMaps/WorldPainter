// SPDX-License-Identifier: GPL-3.0-or-later
//! CustomObjectManager file loading and shared provider handles.
use flate2::read::GzDecoder;
use std::{cell::RefCell, collections::HashMap, io::BufRead, path::Path, rc::Rc};
use wp_slope::{
    anvil::Result,
    object_stream::{Handle, Stream},
    tile::Layer,
    world_io::{script_objects::ScriptModel, World2},
};

// The bridge sends each distinct Material once. Zero denotes an unmasked
// cell, positive indices refer to the one-based material palette.
pub fn generic(
    name: &str,
    size: [i32; 3],
    palette: Vec<wp_slope::world_io::scripted::Material>,
    data: &[serde_json::Value],
    copy: bool,
) -> Result<(ScriptModel, wp_slope::world_io::script_objects::Info)> {
    let palette: Vec<_> = palette.into_iter().map(std::sync::Arc::new).collect();
    let blocks = data
        .iter()
        .map(|n| {
            let id = n.as_u64().ok_or("invalid material index")?;
            if id == 0 {
                return Ok(None);
            }
            Ok(Some(
                palette
                    .get(usize::try_from(id - 1)?)
                    .ok_or("unknown material index")?
                    .clone(),
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    ScriptModel::generic(
        wp_slope::world_io::scripted::GenericObject {
            name: name.to_owned(),
            size,
            blocks,
            ..Default::default()
        },
        None,
        copy,
    )
}

pub fn load(file: &str) -> Result<(ScriptModel, wp_slope::world_io::script_objects::Info)> {
    let path = Path::new(file);
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(extension.as_str(), "bo2" | "bo3") {
        return ScriptModel::load_bo(file, super::host::reader(file)?, extension == "bo3");
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    if extension == "schematic" {
        let mut stream = super::host::reader(file)?;
        let nbt = if stream.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
            fastnbt::from_reader(GzDecoder::new(stream))?
        } else {
            fastnbt::from_reader(stream)?
        };
        return ScriptModel::schematic(file, &name, nbt);
    }

    match extension.as_str() {
        "nbt" | "schem" => {
            let root = fastnbt::from_reader(GzDecoder::new(super::host::reader(file)?))?;
            if extension == "nbt" {
                ScriptModel::structure(file, &name, root)
            } else {
                ScriptModel::schem(file, &name, root)
            }
        }
        _ => Err(format!("unsupported object format {file}").into()),
    }
}

pub type SharedModel = Rc<RefCell<ScriptModel>>;

pub struct Tube {
    pub name: String,
    pub models: Vec<SharedModel>,
}
impl Tube {
    pub fn read(source: &Stream, root: Handle) -> Result<Self> {
        let (name, items) = source.object_tube(root)?;
        let mut unique = HashMap::new();
        let mut models = vec![];
        for h in items {
            if let std::collections::hash_map::Entry::Vacant(e) = unique.entry(h) {
                e.insert(Rc::new(RefCell::new(ScriptModel::copy(source, h)?)));
            }
            models.push(unique[&h].clone());
        }
        Ok(Self { name, models })
    }
    pub fn attach(&self, id: usize, w: &World2, key: Layer) -> Result<()> {
        let (_, items) = w.stream.object_tube(w.script_layer_handle(key))?;
        if items.len() != self.models.len() {
            return Err("object count mismatch".into());
        }
        for (m, h) in self.models.iter().zip(items) {
            m.borrow_mut().attach(id, h);
        }
        Ok(())
    }
    pub fn install(&self, id: usize, w: &mut World2, key: Layer) -> Result<()> {
        let entries = self
            .models
            .iter()
            .map(|m| m.borrow_mut().bind(id, w))
            .collect::<Result<Vec<_>>>()?;
        w.set_object_tube(key, &self.name, entries)
    }
    pub fn describe(&self, registry: &mut Vec<SharedModel>) -> Result<serde_json::Value> {
        let mut order = vec![];
        let mut models = vec![];
        let mut indices = HashMap::new();
        for m in &self.models {
            let ptr = Rc::as_ptr(m);
            if let std::collections::hash_map::Entry::Vacant(e) = indices.entry(ptr) {
                e.insert(models.len());
                models.push((registry.len(), m.borrow_mut().info()?));
                registry.push(m.clone());
            }
            order.push(indices[&ptr]);
        }
        Ok(serde_json::json!([self.name, models, order]))
    }
}
