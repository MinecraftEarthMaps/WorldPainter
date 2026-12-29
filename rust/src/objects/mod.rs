// SPDX-License-Identifier: GPL-3.0-or-later
//! Native WPObject representations decoded from the saved project.
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
    materials::NamedPalette,
    object_stream::{Handle, Node, Stream},
};
use fastnbt::Value;
use std::collections::HashMap;

pub type Point = [i32; 3];
pub struct Block {
    pub pos: Point,
    pub material: MaterialId,
    pub choices: Vec<(MaterialId, i32)>,
}
impl Block {
    /// Bo3BlockSpec.getMaterial draws on every access, including the initial
    /// room check and its deferred recheck. The stream is independent of
    /// the chunk RNG used for object selection.
    pub(crate) fn sample(&self) -> MaterialId {
        use std::sync::{LazyLock, Mutex};
        static RANDOM: LazyLock<Mutex<crate::random::Random>> =
            LazyLock::new(|| Mutex::new(crate::random::Random::unseeded()));
        if self.choices.is_empty() {
            return self.material;
        }
        let mut random = RANDOM.lock().unwrap_or_else(|err| err.into_inner());
        for &(material, chance) in &self.choices {
            if chance >= 100 || random.bounded(100) < chance {
                return material;
            }
        }
        // The loader stores the last alternative as the fallback.
        self.material
    }
}
pub struct Object {
    pub size: Point,
    pub offset: Point,
    pub blocks: Vec<Block>,
    pub entities: Vec<([f64; 3], crate::jnbt::TypedTag)>,
    pub tile_entities: Vec<(Point, crate::jnbt::TypedTag)>,
    pub attributes: HashMap<String, i32>,
    pub replace: Option<MaterialId>,
}
impl Stream {
    pub(crate) fn bo2_attributes(&self, h: Handle) -> Result<Vec<(&'static str, i32)>> {
        let mut attributes = Vec::new();
        for (k, v) in self.entries(self.reference(h, "properties"))? {
            let enabled = self.text(v).is_some_and(|v| v.eq_ignore_ascii_case("true"));
            let attr = match (self.text(k), enabled) {
                (Some("randomRotation"), false) => "randomRotation",
                (Some("needsFoundation"), false) => "needsFoundation",
                (Some("spawnWater"), true) => "spawnInWater",
                (Some("spawnLava"), true) => "spawnInLava",
                _ => continue,
            };
            attributes.push((attr, i32::from(enabled)));
        }
        Ok(attributes)
    }
    fn point(&self, h: Handle) -> Point {
        ["x", "y", "z"].map(|k| self.int(h, k, 0))
    }
    fn object_material(&self, p: &mut NamedPalette, h: Handle) -> Result<MaterialId> {
        let (state, number) = self.material_key(h)?;
        match number {
            Some(n) => p.exact_number(n),
            None => p.by_identity(&state),
        }
    }
    fn object_size(&self, h: Handle, class: &str) -> Result<Point> {
        let size = match class {
            "GenericObject" => ["dimX", "dimY", "dimZ"].map(|k| self.int(h, k, 0)),
            "Schematic" | "Schem" => ["width", "length", "height"].map(|k| self.int(h, k, 0)),
            "Structure" => {
                let root = self.reference(h, "root");
                let (_, size) = self
                    .entries(self.reference(root, "value"))?
                    .into_iter()
                    .find(|&(k, _)| self.text(k) == Some("size"))
                    .ok_or("structure size missing")?;
                let xyz = self.list(self.reference(size, "value"))?;
                if xyz.len() != 3 {
                    return Err("invalid structure size".into());
                }
                [0, 2, 1].map(|i| self.int(xyz[i], "value", 0))
            }
            "Bo2Object" | "Bo3Object" | "MinecraftWorldObject" => {
                self.point(self.reference(h, "dimensions"))
            }
            _ => return Err(format!("unsupported WPObject class {class}").into()),
        };
        if size.iter().any(|&n| n <= 0) {
            return Err("invalid object size".into());
        }
        Ok(size)
    }
}
// Legacy schematics and the original replaceWithAir attribute use
// Material.get(blockType, data), even on a name-based export platform.
fn legacy_object_material(p: &mut NamedPalette, block: i64, data: i64) -> Result<MaterialId> {
    if (0..256).contains(&block) && (0..16).contains(&data) {
        p.exact_number((block * 16 + data) as u16)
    } else {
        p.legacy_material(block, data)
    }
}

impl Object {
    pub fn attr(&self, key: &str, default: i32) -> i32 {
        self.attributes.get(key).copied().unwrap_or(default)
    }
    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.attr(key, i32::from(default)) != 0
    }
    fn read_attributes(&mut self, s: &Stream, h: Handle, p: &mut NamedPalette) -> Result<bool> {
        let mut ignore_air = true;
        for (k, v) in s.entries(s.reference(h, "attributes"))? {
            let key = s.text(k).ok_or("invalid WPObject attribute")?;
            match key {
                "WPObject.offset" => self.offset = s.point(v),
                "WPObject.replaceWithAirMaterial" => self.replace = Some(s.object_material(p, v)?),
                "WPObject.replaceWithAir" if self.replace.is_none() => {
                    if let Node::PrimitiveArray(b'I', ids, _) = s.node(v) {
                        if ids.len() == 8 {
                            self.replace = Some(legacy_object_material(
                                p,
                                i32::from_be_bytes(ids[..4].try_into()?) as i64,
                                i32::from_be_bytes(ids[4..].try_into()?) as i64,
                            )?);
                        }
                    }
                }
                "Structure.ignoreAir" => ignore_air = s.int(v, "value", 1) != 0,
                _ => {
                    // A plugin attribute such as "frequency" is unrelated to
                    // the placement setting "WPObject.frequency".
                    if let (Some(name), Some(n)) =
                        (key.strip_prefix("WPObject."), s.number(v, "value"))
                    {
                        self.attributes.insert(name.into(), n as i32);
                    }
                }
            }
        }
        Ok(ignore_air)
    }

    pub fn load(s: &Stream, mut h: Handle, p: &mut NamedPalette) -> Result<Self> {
        let mut wrappers = Vec::new();
        while matches!(
            s.class_name(h),
            Some(
                "org.pepsoft.worldpainter.objects.RotatedObject"
                    | "org.pepsoft.worldpainter.objects.MirroredObject"
                    | "org.pepsoft.worldpainter.objects.SkewedObject"
            )
        ) {
            if wrappers.contains(&h) {
                return Err("cyclic WPObject wrapper".into());
            }
            wrappers.push(h);
            h = s.reference(h, "object");
        }
        let mut object = Self::load_base(s, h, p)?;
        for wrapper in wrappers.into_iter().rev() {
            object.apply_wrapper(s, wrapper, p)?;
            // Wrappers store a new attribute map, including the adjusted
            // offset. A zero offset is represented by an absent key.
            object.attributes.clear();
            object.offset = [0; 3];
            object.replace = None;
            object.read_attributes(s, wrapper, p)?;
        }
        // WPObjectExporter only queries the mask inside the final dimensions.
        // Sparse maps can contain other entries. Entities are exported separately.
        let size = object.size;
        object
            .blocks
            .retain(|b| (0..3).all(|i| (0..size[i]).contains(&b.pos[i])));
        object.blocks.sort_unstable_by_key(|b| b.pos);
        Ok(object)
    }

    fn load_base(s: &Stream, h: Handle, p: &mut NamedPalette) -> Result<Self> {
        let class = s
            .class_name(h)
            .and_then(|c| c.rsplit('.').next())
            .ok_or("missing object class")?;
        let size = s.object_size(h, class)?;
        let [width, length, height] = size.map(|v| v as usize);
        let volume = width
            .checked_mul(length)
            .and_then(|n| n.checked_mul(height))
            .ok_or("object volume overflow")?;
        let mut object = Self {
            size,
            offset: [0; 3],
            blocks: Vec::new(),
            attributes: HashMap::new(),
            entities: Vec::new(),
            tile_entities: Vec::new(),
            replace: None,
        };
        // Schem and Structure compare with the canonical Material.AIR
        // instance. Other air states can be part of the placement mask.
        let air = p.materials().air;
        let ignore_air = object.read_attributes(s, h, p)?;
        // Scripts can modify Bo3Object's transient tile entity clones.
        let has_tile_clones =
            class == "Bo3Object" && s.reference(h, "tileEntities") != Handle::default();
        let version = s.int(h, "version", 0);
        if class == "Bo2Object" {
            object.migrate_bo2(s, h, version)?;
        } else if class == "Schematic" {
            let origin = s.reference(h, "origin");
            if origin != Handle::default() {
                object.offset = s.point(origin).map(i32::wrapping_neg);
            }
            if version < 1 {
                object.attributes.entry("leafDecay".into()).or_insert(2);
            }
        }
        let dense = |i: usize, material| Block {
            pos: [
                (i % width) as i32,
                (i / width % length) as i32,
                (i / width / length) as i32,
            ],
            material,
            choices: Vec::new(),
        };
        match class {
            "Schem" => {
                let mut palette = Vec::new();
                for entry in s.elements(s.reference(h, "palette")) {
                    palette.push(if entry == Handle::default() {
                        None
                    } else {
                        Some(s.object_material(p, entry)?)
                    });
                }
                let data = s.array(h, "blocks", b'I')?;
                if data.len() / 4 != volume {
                    return Err("invalid Schem volume".into());
                }
                for (i, bytes) in data.chunks_exact(4).enumerate() {
                    let index = u32::from_be_bytes(bytes.try_into()?) as usize;
                    if let Some(&Some(id)) = palette.get(index) {
                        if id != air {
                            object.blocks.push(dense(i, id));
                        }
                    } else if index >= palette.len() {
                        return Err("invalid Schem palette index".into());
                    }
                }
            }
            "Schematic" => {
                let blocks = s.array(h, "blocks", b'B')?;
                let data = s.array(h, "data", b'B')?;
                let add = if s.reference(h, "addBlocks") == Handle::default() {
                    &[][..]
                } else {
                    s.array(h, "addBlocks", b'B')?
                };
                if blocks.len() != volume || data.len() != volume {
                    return Err("invalid Schematic volume".into());
                }
                for (i, &low) in blocks.iter().enumerate() {
                    if low == 0 {
                        continue;
                    }
                    let high = (add.get(i / 2).copied().unwrap_or(0) >> (4 * (i & 1))) & 15;
                    let id = legacy_object_material(
                        p,
                        low as i64 + ((high as i64) << 8),
                        (data[i] & 15) as i64,
                    )?;
                    object.blocks.push(dense(i, id));
                }
            }
            "MinecraftWorldObject" => {
                // Blocks are nested [x][y][z]. Explicit air is part of the
                // mask, only null entries exclude a block from placement.
                object.offset = s.point(s.reference(h, "offset"));
                let axis = |handle, length| match s.node(handle) {
                    Node::Objects(values, _) if values.len() == length => Ok(values.as_slice()),
                    _ => Err("invalid MinecraftWorldObject dimensions"),
                };
                for (x, &slice) in axis(s.reference(h, "blocks"), width)?.iter().enumerate() {
                    for (y, &column) in axis(slice, length)?.iter().enumerate() {
                        for (z, &entry) in axis(column, height)?.iter().enumerate() {
                            if entry != Handle::default() {
                                object.blocks.push(Block {
                                    pos: [x as i32, y as i32, z as i32],
                                    material: s.object_material(p, entry)?,
                                    choices: Vec::new(),
                                });
                            }
                        }
                    }
                }
            }
            "GenericObject" => {
                for (i, item) in s.elements(s.reference(h, "data")).take(volume).enumerate() {
                    if item != Handle::default() {
                        object.blocks.push(dense(i, s.object_material(p, item)?));
                    }
                }
            }
            "Structure" | "Bo2Object" | "Bo3Object" => {
                let origin = s.point(s.reference(h, "origin"));
                for (coord, spec) in s.entries(s.reference(h, "blocks"))? {
                    let mut pos = s.point(coord);
                    for i in 0..3 {
                        pos[i] = pos[i]
                            .checked_add(origin[i])
                            .ok_or("object position overflow")?;
                    }
                    let mut choices = Vec::new();
                    let material = if class == "Structure" {
                        if ignore_air && spec == Handle::default() {
                            continue;
                        }
                        let id = s.object_material(p, spec)?;
                        if ignore_air && id == air {
                            continue;
                        }
                        id
                    } else {
                        let alternatives = s.reference(spec, "randomBlocks");
                        // Bo3BlockSpec.getTileEntities collects a Set per block.
                        // Different entities at the same position remain distinct.
                        let mut seen = std::collections::HashSet::new();
                        for alt in s.elements(alternatives) {
                            choices.push((
                                s.object_material(p, s.reference(alt, "material"))?,
                                s.int(alt, "chance", 0),
                            ));
                            let tile = s.reference(alt, "tileEntity");
                            if !has_tile_clones && tile != Handle::default() && seen.insert(tile) {
                                object.tile_entity(s, tile, origin)?;
                            }
                        }
                        if !has_tile_clones && alternatives == Handle::default() {
                            object.tile_entity(s, s.reference(spec, "tileEntity"), origin)?;
                        }
                        let m = s.reference(spec, "material");
                        if let Some(&(id, _)) = choices.last() {
                            id
                        } else if m != Handle::default() {
                            s.object_material(p, m)?
                        } else {
                            legacy_object_material(
                                p,
                                s.number(spec, "blockId").ok_or("missing BO2 material")?,
                                s.number(spec, "data").unwrap_or(0),
                            )?
                        }
                    };
                    object.blocks.push(Block {
                        pos,
                        material,
                        choices,
                    });
                }
            }
            _ => unreachable!(),
        }
        for item in s.list(s.reference(h, "tileEntities"))? {
            object.tile_entity(s, item, [0; 3])?;
        }
        for item in s.list(s.reference(h, "entities"))? {
            let tag = s.typed_tag(s.reference(item, "tag"))?;
            let xyz = if class == "Schematic" && version < 2 {
                // Schematic.readObject copies Entity.getPos into relPos.
                let Value::Compound(fields) = &tag.value else {
                    return Err("invalid schematic entity".into());
                };
                match fields.get("Pos") {
                    Some(Value::List(pos)) => match pos.as_slice() {
                        [Value::Double(x), Value::Double(y), Value::Double(z)] => [*x, *y, *z],
                        _ => return Err("invalid schematic entity Pos".into()),
                    },
                    None => [0.; 3],
                    _ => return Err("invalid schematic entity Pos".into()),
                }
            } else if s.reference(item, "relPos") == Handle::default() {
                [0.; 3]
            } else {
                let data = s.array(item, "relPos", b'D')?;
                if data.len() != 24 {
                    return Err("invalid relative entity position".into());
                }
                [0, 1, 2].map(|i| f64::from_be_bytes(data[i * 8..i * 8 + 8].try_into().unwrap()))
            };
            let [x, y, z] = xyz;
            object.entities.push(([x, z, y], tag));
        }
        if (matches!(class, "Bo2Object" | "Schematic") && version < 3)
            || (class == "Bo3Object" && version < 2)
        {
            object.guess_connect_blocks(p);
        }
        Ok(object)
    }
    // WPObject.guessConnectBlocks visits the saved object before placement.
    // A single explicit connection vetoes the guess for the entire object.
    pub(crate) fn guess_connect_blocks(&mut self, p: &NamedPalette) {
        let mut by_pos = None;
        let mut inferred = false;
        for block in &self.blocks {
            let id = block.sample();
            if !p.properties(id).connecting {
                continue;
            }
            if p.state(id).split(['[', ',', ']']).any(|field| {
                matches!(
                    field,
                    "west=true" | "north=true" | "east=true" | "south=true"
                )
            }) {
                return;
            }
            let blocks = by_pos.get_or_insert_with(|| {
                self.blocks
                    .iter()
                    .map(|b| (b.pos, b))
                    .collect::<HashMap<_, _>>()
            });
            let [x, y, z] = block.pos;
            if [(-1, 0), (0, -1), (1, 0), (0, 1)]
                .into_iter()
                .any(|(dx, dy)| {
                    let (u, v) = (x.wrapping_add(dx), y.wrapping_add(dy));
                    (0..self.size[0]).contains(&u)
                        && (0..self.size[1]).contains(&v)
                        && blocks
                            .get(&[u, v, z])
                            .is_some_and(|b| render::connects(p, id, b.sample()))
                })
            {
                inferred = true;
            }
        }
        if inferred {
            self.attributes.insert("connectBlocks".into(), 1);
        }
    }

    // Bo2Object.readObject moves the old text properties to typed attributes.
    fn migrate_bo2(&mut self, s: &Stream, h: Handle, version: i32) -> Result<()> {
        if version < 1 {
            let origin = s.point(s.reference(h, "origin"));
            if origin != [0; 3] {
                self.offset = origin.map(i32::wrapping_neg);
            }
            for (key, value) in s.bo2_attributes(h)? {
                self.attributes.insert(key.into(), value);
            }
        }
        if version < 2 {
            self.attributes.entry("leafDecay".into()).or_insert(2);
        }
        Ok(())
    }

    fn tile_entity(&mut self, s: &Stream, h: Handle, origin: Point) -> Result<()> {
        if h == Handle::default() {
            return Ok(());
        }
        let tag = s.typed_tag(s.reference(h, "tag"))?;
        let Value::Compound(fields) = &tag.value else {
            return Err("invalid tile entity".into());
        };
        let mut pos = origin;
        for (i, key) in ["x", "z", "y"].iter().enumerate() {
            if let Some(Value::Int(n)) = fields.get(*key) {
                pos[i] = pos[i]
                    .checked_add(*n)
                    .ok_or("tile entity coordinate overflow")?;
            }
        }
        self.tile_entities.push((pos, tag));
        Ok(())
    }
}
pub mod layer;
pub mod render;
pub mod transform;

impl Object {
    /// WPObject.guestimateOffset uses the bounds of the lowest occupied
    /// horizontal slice, ignoring all blocks above it.
    pub fn guestimate_offset(&self) -> Option<Point> {
        let z = self.blocks.iter().map(|b| b.pos[2]).min()?;
        let mut min = self.size;
        let mut max = [0; 3];
        for b in self.blocks.iter().filter(|b| b.pos[2] == z) {
            for i in 0..2 {
                min[i] = min[i].min(b.pos[i]);
                max[i] = max[i].max(b.pos[i]);
            }
        }
        Some([-(min[0] + max[0]) / 2, -(min[1] + max[1]) / 2, -z])
    }
}
