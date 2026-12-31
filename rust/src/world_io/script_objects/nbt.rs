// SPDX-License-Identifier: GPL-3.0-or-later
//! Native readers for Structure.load and Sponge Schem v1-v3. Preserve the
//! sparse map or palette so explicit air and absent cells remain distinct.
use super::super::scripted::Material;
use super::*;
use fastnbt::Value as V;
use std::collections::BTreeMap;

pub(super) const STRUCTURE: &str = "org.pepsoft.worldpainter.layers.bo2.Structure";
pub(super) const SCHEM: &str = "org.pepsoft.worldpainter.layers.bo2.Schem";
type Tag = HashMap<String, V>;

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

impl ScriptModel {
    fn finish_nbt(
        mut s: Stream,
        root: Handle,
        path: Option<&str>,
        offset: Option<[i32; 3]>,
    ) -> Result<(Self, Info)> {
        let mut palette = NamedPalette::new(0);
        let mut object = Object::load(&s, root, &mut palette)?;
        let anchor = offset
            .or_else(|| object.guestimate_offset())
            .unwrap_or_default();
        if anchor != [0; 3] {
            Edit::Offset(Some(anchor)).apply(&mut s, root)?;
            object.offset = anchor;
        }
        if let Some(file) = path {
            Edit::File(Some(file.to_owned())).apply(&mut s, root)?;
        }
        let mut model = Self {
            source: s,
            root,
            bound: HashMap::new(),
            decoded: Some((object, palette)),
            structure_cells: None,
        };
        let info = model.info()?;
        Ok((model, info))
    }
    pub fn structure<'a>(
        path: impl Into<Option<&'a str>>,
        name: &str,
        mut root: Tag,
    ) -> Result<(Self, Info)> {
        let c = &root;
        let mut s = Stream::empty();
        let [w, h, l] = point(c, "size")?;
        volume([w, l, h])?;
        let palette = list(c, "palette")?
            .iter()
            .map(|entry| -> Result<Handle> {
                let entry = compound(entry)?;
                let name = string(tag(entry, "Name")?)?.into();
                let mut properties = BTreeMap::new();
                if let Some(t) = entry.get("Properties") {
                    for (k, v) in compound(t)? {
                        properties.insert(k.clone(), string(v)?.into());
                    }
                }
                Ok(s.material_node(&Material { name, properties }))
            })
            .collect::<Result<Vec<_>>>()?;
        tag(c, "palette")?;
        tag(c, "blocks")?;

        let mut obj = GenericObject::default();
        let mut blocks = BTreeMap::new();
        for v in list(c, "blocks")? {
            let entry = compound(v)?;
            let pos = point(entry, "pos")?;
            let [x, y, z] = pos;
            let state = number(tag(entry, "state")?)? as usize;
            blocks.insert(
                [x, z, y],
                *palette.get(state).ok_or("invalid palette index")?,
            );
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

        let blocks = blocks
            .into_iter()
            .map(|(pos, m)| (bo::point(&mut s, pos), m))
            .collect();
        let blocks = s.map_node(blocks);
        for key in ["palette", "blocks", "entities"] {
            root.remove(key);
        }
        let tag = s.jnbt_node("", &V::Compound(root));
        let name = s.text_node(name);
        let (entities, tiles) = s.object_entities(&obj);
        let h = s.object(
            STRUCTURE,
            &[
                ("root", Ref(tag)),
                ("blocks", Ref(blocks)),
                ("name", Ref(name)),
                (
                    "entities",
                    Ref(if obj.entities.is_empty() {
                        Handle::default()
                    } else {
                        entities
                    }),
                ),
                (
                    "tileEntities",
                    Ref(if obj.tile_entities.is_empty() {
                        Handle::default()
                    } else {
                        tiles
                    }),
                ),
            ],
        );
        Self::finish_nbt(s, h, path.into(), None)
    }
}
fn decode_material(text: &str) -> Result<Material> {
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
    Ok(Material { name, properties })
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

impl ScriptModel {
    pub fn schem<'a>(
        path: impl Into<Option<&'a str>>,
        fallback: &str,
        mut root: Tag,
    ) -> Result<(Self, Info)> {
        let nested = root.len() == 1 && matches!(root.get("Schematic"), Some(V::Compound(_)));
        if nested {
            let Some(V::Compound(inner)) = root.remove("Schematic") else {
                unreachable!()
            };
            root = inner;
        }
        let c = &root;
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

        let mut palette = BTreeMap::new();
        for (state, v) in compound(tag(data, "Palette")?)? {
            let index = usize::try_from(number(v)?)?;
            palette.insert(index, decode_material(state)?);
        }
        let max = *palette
            .keys()
            .next_back()
            .ok_or("empty schematic palette")?;
        // Sponge block indices are nonnegative. Bound sparse palette allocation
        // before materialising DynamicList's null holes.
        if max >= 1 << 24 {
            return Err("schematic palette too large".into());
        }
        let indices = match tag(data, key)? {
            V::IntArray(ids) if ids.len() >= n => ids.iter().take(n).copied().collect(),
            V::ByteArray(bytes) if bytes.len() >= n => {
                let mut iter = bytes.iter();
                (0..n)
                    .map(|_| varint(&mut iter))
                    .collect::<Result<Vec<_>>>()?
            }
            _ => return Err("invalid schematic block data".into()),
        };
        let mut waterlogged = false;
        for &id in &indices {
            if id as usize > max {
                return Err("invalid schematic palette index".into());
            }
            if let Some(m) = palette.get(&(id as usize)) {
                waterlogged |= m.properties.get("waterlogged").is_some_and(|v| v == "true");
            }
        }
        let mut obj = GenericObject {
            name: fallback.to_owned(),
            ..Default::default()
        };
        if let Some(V::Compound(metadata)) = c.get("Metadata") {
            if let Some(V::String(name)) = metadata.get("Name") {
                obj.name = name.clone();
            }
        }
        for v in list(data, tiles)? {
            let mut t = compound(v)?.clone();
            let pos = if t.contains_key("Pos") {
                point(&t, "Pos")?
            } else {
                [0; 3]
            };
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

        let mut s = Stream::empty();
        let mut materials = vec![Handle::default(); max + 1];
        for (index, m) in palette {
            materials[index] = s.material_node(&m);
        }
        let palette = s.append_node(Node::Objects(materials, Handle::default()));
        let blocks = s.append_node(Node::PrimitiveArray(
            b'I',
            indices.into_iter().flat_map(i32::to_be_bytes).collect(),
            Handle::default(),
        ));
        let name = s.text_node(&obj.name);
        let (entities, tile_entities) = s.object_entities(&obj);
        let entities = if version >= 2 && c.contains_key("Entities") {
            entities
        } else {
            Handle::default()
        };
        let tiles_handle = if data.contains_key(tiles) {
            tile_entities
        } else {
            Handle::default()
        };
        if version == 3 {
            root.remove("Blocks");
        } else {
            for k in ["Palette", key, tiles] {
                root.remove(k);
            }
        }
        if version >= 2 {
            root.remove("Entities");
        }
        let tag = s.jnbt_node(if nested { "Schematic" } else { "" }, &V::Compound(root));
        let [w, l, h] = size;
        let handle = s.object(
            SCHEM,
            &[
                ("name", Ref(name)),
                ("tag", Ref(tag)),
                ("blocks", Ref(blocks)),
                ("palette", Ref(palette)),
                ("width", Number(w.into())),
                ("length", Number(l.into())),
                ("height", Number(h.into())),
                ("entities", Ref(entities)),
                ("tileEntities", Ref(tiles_handle)),
            ],
        );
        if waterlogged {
            Edit::Attribute("manageWaterlogged".into(), Some(0)).apply(&mut s, handle)?;
        }
        Self::finish_nbt(s, handle, path.into(), offset)
    }
}
