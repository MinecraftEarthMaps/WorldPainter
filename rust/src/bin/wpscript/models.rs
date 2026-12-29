// SPDX-License-Identifier: GPL-3.0-or-later
//! CustomObjectManager file formats: Structure, Alpha Schematic and Sponge Schem v1-v3.
// Convert Minecraft XYZ to WP horizontal XY and vertical Z on input.
use fastnbt::Value as V;
use flate2::read::GzDecoder;

use std::{
    collections::{BTreeMap, HashMap},
    io::BufRead,
    path::Path,
    sync::Arc,
};
use wp_slope::{
    anvil::Result,
    world_io::scripted::{GenericObject, Material},
};
type Tag = HashMap<String, V>;
type Block = Option<Arc<Material>>;

fn compound(v: &V) -> Result<&Tag> {
    match v {
        V::Compound(t) => Ok(t),
        _ => Err("expected compound tag".into()),
    }
}
fn tag<'a>(c: &'a Tag, key: &str) -> Result<&'a V> {
    c.get(key).ok_or_else(|| format!("missing {key}").into())
}
fn list<'a>(c: &'a Tag, key: &str) -> Result<&'a [V]> {
    match c.get(key) {
        Some(V::List(items)) => Ok(items),
        None => Ok(&[]),
        _ => Err(format!("invalid {key} list").into()),
    }
}
fn number(v: &V) -> Result<i32> {
    match v {
        V::Int(n) => Ok(*n),
        V::Short(n) => Ok((*n).into()),
        _ => Err("expected integer".into()),
    }
}
fn string(v: &V) -> Result<&str> {
    match v {
        V::String(s) => Ok(s),
        _ => Err("expected string".into()),
    }
}
fn point(c: &Tag, key: &str) -> Result<[i32; 3]> {
    match tag(c, key)? {
        V::IntArray(a) if a.len() == 3 => Ok([a[0], a[1], a[2]]),
        V::List(a) if a.len() == 3 => Ok([number(&a[0])?, number(&a[1])?, number(&a[2])?]),
        _ => Err(format!("invalid {key} coordinates").into()),
    }
}
fn position(c: &Tag, key: &str) -> Result<[f64; 3]> {
    match list(c, key)? {
        [V::Double(x), V::Double(y), V::Double(z)] => Ok([*x, *y, *z]),
        [] => Ok([0.; 3]),
        _ => Err("invalid entity position".into()),
    }
}
fn tile(mut c: Tag, [x, y, z]: [i32; 3]) -> V {
    for (key, n) in [("x", x), ("y", y), ("z", z)] {
        c.insert(key.into(), V::Int(n));
    }
    V::Compound(c)
}
fn volume([w, l, h]: [i32; 3]) -> Result<usize> {
    if w <= 0 || l <= 0 || h <= 0 {
        return Err("nonpositive model dimensions".into());
    }
    Ok(w.checked_mul(l)
        .and_then(|v| v.checked_mul(h))
        .ok_or("model too large")? as usize)
}
fn block(m: Material) -> Block {
    if m.name == "minecraft:air" && m.properties.is_empty() {
        None
    } else {
        Some(Arc::new(m))
    }
}
fn structure(c: &Tag) -> Result<GenericObject> {
    let [w, h, l] = point(c, "size")?;
    let size = [w, l, h];
    let palette = list(c, "palette")?
        .iter()
        .map(|entry| -> Result<Block> {
            let entry = compound(entry)?;
            let name = string(tag(entry, "Name")?)?.into();
            let mut properties = BTreeMap::new();
            if let Some(t) = entry.get("Properties") {
                for (k, v) in compound(t)? {
                    properties.insert(k.clone(), string(v)?.into());
                }
            }
            Ok(block(Material { name, properties }))
        })
        .collect::<Result<Vec<_>>>()?;
    tag(c, "palette")?;
    tag(c, "blocks")?;
    let mut obj = GenericObject {
        size,
        blocks: vec![None; volume(size)?],
        ..Default::default()
    };
    for v in list(c, "blocks")? {
        let entry = compound(v)?;
        let pos = point(entry, "pos")?;
        let [x, y, z] = pos;
        if !(0..w).contains(&x) || !(0..l).contains(&z) || !(0..h).contains(&y) {
            continue;
        }
        let state = number(tag(entry, "state")?)? as usize;
        obj.blocks[(x + w * (z + l * y)) as usize] =
            palette.get(state).ok_or("invalid palette index")?.clone();
        if let Some(nbt) = entry.get("nbt") {
            obj.tile_entities.push(tile(compound(nbt)?.clone(), pos));
        }
    }
    for v in list(c, "entities")? {
        let entry = compound(v)?;
        obj.entities.push((
            position(entry, "pos")?,
            entry.get("nbt").unwrap_or(v).clone(),
        ));
    }
    Ok(obj)
}
fn decode_material(text: &str) -> Result<Block> {
    let mut properties = BTreeMap::new();
    let name = if let Some((name, fields)) = text.split_once('[') {
        for pair in fields
            .strip_suffix(']')
            .ok_or("missing closing bracket")?
            .split(',')
        {
            let (key, value) = pair.split_once('=').ok_or("invalid block property")?;
            properties.insert(key.trim().into(), value.trim().into());
        }
        name
    } else {
        text
    };
    let name = if name.contains(':') {
        name.into()
    } else {
        format!("minecraft:{name}")
    };
    Ok(block(Material { name, properties }))
}
fn varint(bytes: &mut std::slice::Iter<i8>) -> Result<i32> {
    let mut result = 0;
    for shift in (0..35).step_by(7) {
        let n = *bytes.next().ok_or("truncated schematic data")? as u8;
        result |= i32::from(n & 127) << shift;
        if n & 128 == 0 {
            return Ok(result);
        }
    }
    Err("VarInt too big".into())
}
fn schem(root: &Tag) -> Result<(GenericObject, Option<[i32; 3]>)> {
    let c = match root.get("Schematic") {
        Some(V::Compound(t)) if root.len() == 1 => t,
        _ => root,
    };
    let version = number(tag(c, "Version")?)?;
    let size = [
        number(tag(c, "Width")?)?,
        number(tag(c, "Length")?)?,
        number(tag(c, "Height")?)?,
    ];
    let n = volume(size)?;
    let (data, key, tiles) = match version {
        1 => (c, "BlockData", "TileEntities"),
        2 => (c, "BlockData", "BlockEntities"),
        3 => (compound(tag(c, "Blocks")?)?, "Data", "BlockEntities"),
        _ => return Err(format!("Schem version {version} not supported").into()),
    };
    let mut palette = HashMap::new();
    for (state, v) in compound(tag(data, "Palette")?)? {
        palette.insert(number(v)?, decode_material(state)?);
    }
    let max = *palette.keys().max().ok_or("empty schematic palette")?;
    let lookup = |i| -> Result<Block> {
        if !(0..=max).contains(&i) {
            return Err("invalid schematic palette index".into());
        }
        Ok(palette.get(&i).cloned().flatten())
    };
    let blocks = match tag(data, key)? {
        V::IntArray(ids) if ids.len() >= n => ids
            .iter()
            .take(n)
            .map(|&i| lookup(i))
            .collect::<Result<Vec<_>>>()?,
        V::ByteArray(bytes) if bytes.len() >= n => {
            let mut iter = bytes.iter();
            (0..n)
                .map(|_| lookup(varint(&mut iter)?))
                .collect::<Result<Vec<_>>>()?
        }
        _ => return Err("invalid schematic block data".into()),
    };
    let mut obj = GenericObject {
        size,
        blocks,
        ..Default::default()
    };
    if let Some(V::Compound(metadata)) = c.get("Metadata") {
        if let Some(V::String(name)) = metadata.get("Name") {
            obj.name = name.clone();
        }
    }
    for v in list(data, tiles)? {
        let mut t = compound(v)?.clone();
        let pos = point(&t, "Pos")?;
        t.remove("Pos");
        if let Some(id) = t.remove("Id") {
            t.insert("id".into(), id);
        }
        obj.tile_entities.push(tile(t, pos));
    }
    if version >= 2 {
        for v in list(c, "Entities")? {
            let entry = compound(v)?;
            let pos = position(entry, "Pos")?;
            let mut data = if version == 3 {
                compound(tag(entry, "Data")?)?.clone()
            } else {
                let mut fields = entry.clone();
                fields.remove("Pos");
                fields.remove("Id");
                fields
            };
            if let Some(id) = entry.get("Id") {
                data.insert("id".into(), id.clone());
            }
            obj.entities.push((pos, V::Compound(data)));
        }
    }
    if obj
        .blocks
        .iter()
        .flatten()
        .any(|m| m.properties.get("waterlogged").is_some_and(|v| v == "true"))
    {
        obj.attributes.insert("manageWaterlogged".into(), 0);
    }
    let offset = if c.contains_key("Offset") {
        let [x, y, z] = point(c, "Offset")?;
        let pos = [x, z, y];
        pos.into_iter()
            .zip(size)
            .all(|(v, d)| v > -d && v <= 0)
            .then_some(pos)
    } else {
        None
    };
    Ok((obj, offset))
}
fn guess(obj: &GenericObject) -> [i32; 3] {
    let [w, l, _] = obj.size;
    for (z, plane) in obj.blocks.chunks_exact((w * l) as usize).enumerate() {
        let (mut x0, mut y0, mut x1, mut y1) = (w, l, -1, -1);
        for (i, _) in plane.iter().enumerate().filter(|(_, b)| b.is_some()) {
            let (x, y) = (i as i32 % w, i as i32 / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        if x1 >= 0 {
            return [-(x0 + x1) / 2, -(y0 + y1) / 2, -(z as i32)];
        }
    }
    [0; 3]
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
    if extension == "schematic" {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut stream = super::host::reader(file)?;
        let nbt = if stream.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
            fastnbt::from_reader(GzDecoder::new(stream))?
        } else {
            fastnbt::from_reader(stream)?
        };
        return ScriptModel::schematic(file, &name, nbt);
    }
    ScriptModel::from_file(load_generic(file)?, file.to_owned())
}
fn load_generic(file: &str) -> Result<GenericObject> {
    let path = Path::new(file);
    let root: Tag = fastnbt::from_reader(GzDecoder::new(super::host::reader(file)?))?;
    let (mut obj, offset) = match path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "nbt" => (structure(&root)?, None),
        "schem" => schem(&root)?,
        _ => return Err(format!("unsupported object format {}", file).into()),
    };
    if obj.name.is_empty() {
        obj.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    obj.offset = offset.unwrap_or_else(|| guess(&obj));

    Ok(obj)
}

use std::{cell::RefCell, rc::Rc};
use wp_slope::{
    object_stream::{Handle, Stream},
    tile::Layer,
    world_io::{script_objects::ScriptModel, World2},
};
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
