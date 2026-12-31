// SPDX-License-Identifier: GPL-3.0-or-later
//! CustomObjectManager file loading and shared provider handles.
use flate2::read::GzDecoder;
use std::{cell::RefCell, collections::HashMap, io::BufRead, path::Path, rc::Rc};
use worldpainter::{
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
    palette: Vec<worldpainter::world_io::scripted::Material>,
    data: &[serde_json::Value],
    copy: bool,
) -> Result<(ScriptModel, worldpainter::world_io::script_objects::Info)> {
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
        worldpainter::world_io::scripted::GenericObject {
            name: name.to_owned(),
            size,
            blocks,
            ..Default::default()
        },
        None,
        copy,
    )
}

pub type Loaded = (ScriptModel, worldpainter::world_io::script_objects::Info);

/// CustomObjectManager dispatches on the suffix. A class-specific static
/// load method instead selects its own decoder, regardless of filename.
pub fn load(file: &str, format: Option<&str>, name: Option<&str>) -> Result<Loaded> {
    let base = Path::new(file)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let (stem, suffix) = base.rsplit_once('.').unwrap_or((base, base));
    let suffix = suffix.trim().to_ascii_lowercase();
    let format = format.unwrap_or(&suffix);
    let fallback = match format {
        "nbt" if base.to_ascii_lowercase().ends_with(".nbt") => stem.trim(),
        "nbt" => base,
        "schem" if !base.contains('.') => return Err("StringIndexOutOfBoundsException".into()),
        "bo2" | "bo3" | "schematic" | "schem" => stem,
        _ => return Err(format!("Extension {format} not supported").into()),
    };
    decode(
        super::host::reader(file)?,
        Some(file),
        format,
        name.unwrap_or(fallback),
    )
}

pub fn decode(
    mut input: impl BufRead,
    path: Option<&str>,
    format: &str,
    name: &str,
) -> Result<Loaded> {
    match format {
        "bo2" | "bo3" => ScriptModel::load_bo_named(path, name, input, format == "bo3"),
        "schematic" => {
            let nbt = if input.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
                fastnbt::from_reader(GzDecoder::new(input))?
            } else {
                fastnbt::from_reader(input)?
            };
            ScriptModel::schematic(path, name, nbt)
        }
        "nbt" | "schem" => {
            let root = fastnbt::from_reader(GzDecoder::new(input))?;
            if format == "nbt" {
                ScriptModel::structure(path, name, root)
            } else {
                ScriptModel::schem(path, name, root)
            }
        }
        _ => Err(format!("Unknown object format {format}").into()),
    }
}

pub type SharedModel = Rc<RefCell<ScriptModel>>;

pub struct Tube {
    pub name: String,
    pub models: Vec<SharedModel>,
    pub frequencies: Option<Vec<i32>>,
}
impl Tube {
    pub fn read(source: &Stream, root: Handle) -> Result<Self> {
        let (name, items) = source.object_tube(root)?;
        let frequencies = source.object_frequencies(root, &items)?;
        let mut unique = HashMap::new();
        let mut models = vec![];
        for h in items {
            if let std::collections::hash_map::Entry::Vacant(e) = unique.entry(h) {
                e.insert(Rc::new(RefCell::new(ScriptModel::copy(source, h)?)));
            }
            models.push(unique[&h].clone());
        }
        Ok(Self {
            name,
            models,
            frequencies,
        })
    }
    pub fn attach(&self, id: usize, w: &mut World2, key: Layer) -> Result<()> {
        let (_, items) = w.stream.object_tube(w.script_layer_handle(key))?;
        if items.len() != self.models.len() {
            return Err("object count mismatch".into());
        }
        if let Some(weights) = &self.frequencies {
            w.remember_object_frequencies(key, weights);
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
        match &self.frequencies {
            Some(weights) if weights.len() == entries.len() => {
                w.set_object_tube(key, &self.name, entries)?;
                w.remember_object_frequencies(key, weights);
                Ok(())
            }
            None if entries.len() == 1 => w.set_object_provider(key, entries[0]),
            _ => Err("invalid object provider membership".into()),
        }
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
        Ok(serde_json::json!([
            self.name,
            models,
            order,
            self.frequencies
        ]))
    }
}
