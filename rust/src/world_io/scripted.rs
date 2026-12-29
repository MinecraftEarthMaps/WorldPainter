// SPDX-License-Identifier: GPL-3.0-or-later
//! Constructors for script-created materials and custom layers. Use the same
//! arena and exporter paths as objects loaded from a WorldPainter project.
use super::*;
use crate::object_stream::Field::{Float, Number, Ref};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Material {
    pub name: String,
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
}
impl Material {
    pub(crate) fn state(&self) -> String {
        crate::materials::named_state(
            &self.name,
            self.properties
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect(),
        )
    }

    /// Use the export palette's Material.findSpec discriminator rules for
    /// script queries, even for block states without an explicit property.
    pub fn details(
        &self,
        palette: &mut crate::materials::NamedPalette,
    ) -> Result<serde_json::Value> {
        let id = palette.by_identity(&self.state())?;
        let state = palette.state(id);
        let (name, fields) = state.split_once('[').unwrap_or((state, ""));
        let spec = crate::block_properties::specification(name, fields.trim_end_matches(']'));
        let flags = palette.properties(id);
        let category = if spec.is_none() {
            6
        } else if flags.air {
            0
        } else if flags.water || flags.lava {
            1
        } else if flags.very_insubstantial {
            2
        } else if !flags.natural {
            3
        } else if flags.resource {
            4
        } else {
            5
        };
        Ok(serde_json::json!({
            "air":flags.air, "empty":flags.empty, "opacity":flags.opacity,
            "transparent":flags.opacity==0,"translucent":flags.opacity<15,"opaque":flags.opacity==15,
            "receivesLight":flags.receives_light,"terrain":flags.terrain,"insubstantial":flags.insubstantial,
            "veryInsubstantial":flags.very_insubstantial,"solid":!flags.very_insubstantial,"resource":flags.resource,
            "tileEntity":flags.tile_entity,"tileEntityId":spec.and_then(|row|row.tile_entity_id),
            "treeRelated":flags.tree_related,"vegetation":flags.vegetation,"blockLight":flags.block_light,
            "lightSource":flags.block_light>0,"natural":flags.natural,"watery":flags.watery,
            "leafBlock":flags.leaf,"sustainsLeaves":flags.sustains_leaves,"connectingBlock":flags.connecting,
            "hasPropertySnowy":flags.snowy.is_some(),"canSupportSnow":crate::frost::supports_snow(palette,id),
            "category":category,"colour":spec.and_then(|row|row.colour).unwrap_or(0xff00ff),
            "descriptors":spec.map(|row|row.descriptors).unwrap_or(""),
            "index":crate::numbered::identity_number(state).map(i32::from).unwrap_or(-1)
        }))
    }

    pub fn horizontal_scheme(
        &self,
        palette: &mut crate::materials::NamedPalette,
    ) -> crate::anvil::Result<Option<String>> {
        let id = palette.by_identity(&self.state())?;
        Ok(palette.properties(id).horizontal.map(str::to_owned))
    }

    pub fn invert(
        &self,
        palette: &mut crate::materials::NamedPalette,
        platform: &str,
    ) -> crate::anvil::Result<String> {
        Ok(self
            .inversion_target(palette, platform)?
            .unwrap_or_else(|| self.state()))
    }

    /// None means Material.invert returns the original object. Resolving the
    /// state by name would collapse distinct numeric IDs with the same state.
    pub fn inversion_target(
        &self,
        palette: &mut crate::materials::NamedPalette,
        platform: &str,
    ) -> crate::anvil::Result<Option<String>> {
        super::platform::Platform::get(platform)?;
        let state = self.state();
        let id = palette.by_identity(&state)?;
        let numbered = matches!(platform, "org.pepsoft.mcregion" | "org.pepsoft.anvil");
        Ok(crate::ceiling::inversion(
            &state,
            numbered,
            palette.properties(id).vertical,
        ))
    }

    pub fn minecraft(name: &str) -> Self {
        Self {
            name: format!("minecraft:{name}"),
            properties: BTreeMap::new(),
        }
    }
}
#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantSettings {
    pub occurrence: i16,
    pub growth_from: i32,
    pub growth_to: i32,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plants {
    pub id: Option<String>,
    #[serde(flatten)]
    pub custom: super::script_combined::CustomSettings,
    pub only_on_valid_blocks: bool,
    pub generate_farmland: bool,
    pub settings: Vec<Option<PlantSettings>>,
}

impl Stream {
    pub(super) fn new_id(&mut self) -> Handle {
        let (a, b) = uuid::Uuid::new_v4().as_u64_pair();
        self.object(
            "java.util.UUID",
            &[
                ("mostSigBits", Number(a as i64)),
                ("leastSigBits", Number(b as i64)),
            ],
        )
    }
    pub(super) fn text_node(&mut self, v: &str) -> Handle {
        self.append_node(Node::Text(v.to_owned()))
    }
    pub(super) fn map_node(&mut self, items: Vec<(Handle, Handle)>) -> Handle {
        let (keys, values) = items.into_iter().unzip();
        let keys = self.append_node(Node::Objects(keys, Handle::default()));
        let values = self.append_node(Node::Objects(values, Handle::default()));
        self.object(
            "com.google.common.collect.ImmutableMap$SerializedForm",
            &[("keys", Ref(keys)), ("values", Ref(values))],
        )
    }
    pub(super) fn material_node(&mut self, material: &Material) -> Handle {
        let name = self.text_node(&material.name);
        let entries = material
            .properties
            .iter()
            .map(|(k, v)| (self.text_node(k), self.text_node(v)))
            .collect();
        let properties = if material.properties.is_empty() {
            Handle::default()
        } else {
            self.map_node(entries)
        };
        let identity = self.object(
            "org.pepsoft.minecraft.Material$Identity",
            &[("name", Ref(name)), ("properties", Ref(properties))],
        );
        self.object(
            "org.pepsoft.minecraft.Material",
            &[("identity", Ref(identity))],
        )
    }
    fn simple_mixed(&mut self, name: &str, material: &Material) -> Handle {
        let material = self.material_node(material);
        let row = self.object(
            "org.pepsoft.worldpainter.MixedMaterial$Row",
            &[
                ("material", Ref(material)),
                ("occurrence", Number(3)),
                ("scale", Float(1.)),
            ],
        );
        let rows = self.append_node(Node::Objects(vec![row], Handle::default()));
        let name = self.text_node(name);
        let mode = self.text_node("SIMPLE");
        let id = self.new_id();
        self.object(
            "org.pepsoft.worldpainter.MixedMaterial",
            &[
                ("name", Ref(name)),
                ("id", Ref(id)),
                ("rows", Ref(rows)),
                ("mode", Ref(mode)),
                ("scale", Float(1.)),
                ("biome", Number(-1)),
            ],
        )
    }
    pub(super) fn boxed_int(&mut self, n: i32) -> Handle {
        self.object("java.lang.Integer", &[("value", Number(n.into()))])
    }
}
// CustomLayer.createId appends the hexadecimal representation of a Java long.
pub fn custom_layer_id(name: &str) -> String {
    use crate::random::Random;
    use std::sync::{LazyLock, Mutex};
    // CustomLayer.ID_GENERATOR is shared by layers created through scripts
    // and by layers created internally by the compositor.
    static IDS: LazyLock<Mutex<Random>> = LazyLock::new(|| Mutex::new(Random::unseeded()));
    let id = IDS.lock().unwrap().next_long();
    format!("{name}.{id:x}")
}

impl World2 {
    pub fn install_simple_terrain(
        &mut self,
        name: &str,
        material: &Material,
        slot: i32,
    ) -> Result<i32> {
        let h = self.stream.simple_mixed(name, material);
        self.install_material(h, slot)
    }
    pub(super) fn script_layer(
        &mut self,
        class: &str,
        name: &str,
        size: &str,
    ) -> Result<(Layer, Handle)> {
        let id = custom_layer_id(name);
        self.script_layer_with_id(class, name, size, &id)
    }
    pub(super) fn script_layer_with_id(
        &mut self,
        class: &str,
        name: &str,
        size: &str,
        id: &str,
    ) -> Result<(Layer, Handle)> {
        let s = &mut self.stream;
        let priority = match class.rsplit('.').next() {
            Some("PlantLayer") => 35,
            Some("Bo2Layer") => 50,
            _ => 30,
        };
        let id = s.text_node(id);
        let name = s.text_node(name);
        let size = s.text_node(size);
        let h = s.object(
            class,
            &[
                ("id", Ref(id)),
                ("name", Ref(name)),
                ("dataSize", Ref(size)),
                ("priority", Number(priority)),
            ],
        );
        Ok((layer(s, h, &mut self.layers)?, h))
    }
    pub fn surface_cover(&mut self, name: &str, material: &Material, colour: i32) -> Result<Layer> {
        let material_name = material
            .name
            .strip_prefix("minecraft:")
            .unwrap_or(&material.name);
        let key = self.new_cover(&custom_layer_id(name), name, material_name, colour)?;
        let h = self.script_layer_handle(key);
        let mixed = self.stream.simple_mixed(material_name, material);
        self.stream.set_field(h, "mixedMaterial", Ref(mixed))?;
        self.update_cover(
            key,
            &super::script_material::CoverChanges {
                thickness: Some(-1),
                noise: Some(None),
                ..Default::default()
            },
        )?;
        Ok(key)
    }
    pub fn plant_layer(&mut self, plants: &Plants, existing: Option<Layer>) -> Result<Layer> {
        let (key, h) = if let Some(l) = existing {
            self.layers
                .values()
                .copied()
                .find(|(k, _)| *k == l)
                .ok_or("unknown plant layer")?
        } else if let Some(id) = &plants.id {
            self.script_layer_with_id(crate::plants::CLASS, &plants.custom.name, "BIT", id)?
        } else {
            self.script_layer(crate::plants::CLASS, &plants.custom.name, "BIT")?
        };
        let s = &mut self.stream;
        if s.class_name(h) != Some(crate::plants::CLASS) {
            return Err("expected PlantLayer".into());
        }
        s.write_custom_settings(h, &plants.custom)?;
        let settings = plants
            .settings
            .iter()
            .map(|setting| match setting {
                None => Handle::default(),
                Some(v) => s.object(
                    "org.pepsoft.worldpainter.layers.plants.PlantLayer$PlantSettings",
                    &[
                        ("occurrence", Number(v.occurrence.into())),
                        ("dataValueFrom", Number(-1)),
                        ("dataValueTo", Number(-1)),
                        ("growthFrom", Number(v.growth_from.into())),
                        ("growthTo", Number(v.growth_to.into())),
                    ],
                ),
            })
            .collect();
        let settings = s.append_node(Node::Objects(settings, Handle::default()));
        s.set_field(
            h,
            "org.pepsoft.worldpainter.layers.plants.PlantLayer#version",
            Number(2),
        )?;
        s.set_field(h, "version", Number(2))?;
        s.set_field(h, "settings", Ref(settings))?;
        s.set_field(
            h,
            "onlyOnValidBlocks",
            Number(plants.only_on_valid_blocks.into()),
        )?;
        s.set_field(
            h,
            "generateTilledDirt",
            Number(plants.generate_farmland.into()),
        )?;
        Ok(key)
    }
}

#[derive(Default)]
pub struct GenericObject {
    pub entities: Vec<([f64; 3], fastnbt::Value)>,
    pub tile_entities: Vec<fastnbt::Value>,
    pub name: String,
    pub size: [i32; 3],
    pub offset: [i32; 3],
    pub blocks: Vec<Option<std::sync::Arc<Material>>>,
    pub attributes: BTreeMap<String, i32>,
}
pub use super::script_objects::ObjectLayer;
impl Stream {
    pub(super) fn generic_object(&mut self, obj: &GenericObject) -> Result<Handle> {
        self.generic_data(obj, false)
    }

    pub(super) fn generic_cells(&mut self, obj: &GenericObject) -> Vec<Handle> {
        let mut unique = BTreeMap::new();
        obj.blocks
            .iter()
            .map(|v| {
                v.as_ref()
                    .map(|m| *unique.entry(m).or_insert_with(|| self.material_node(m)))
                    .unwrap_or_default()
            })
            .collect()
    }

    pub(super) fn generic_data(&mut self, obj: &GenericObject, copy: bool) -> Result<Handle> {
        let [x, y, z] = obj.size;
        // GenericObject(WPObject) allocates an X by Y by Y array, even when
        // its reported dimensions are X by Y by Z. Preserve the saved shape.
        let depth = if copy { y } else { z };
        if x <= 0
            || y <= 0
            || z <= 0
            || x.checked_mul(y)
                .and_then(|n| n.checked_mul(depth))
                .map(|n| n as usize)
                != Some(obj.blocks.len())
        {
            return Err("invalid GenericObject dimensions".into());
        }
        let data = self.generic_cells(obj);
        let data = self.append_node(Node::Objects(data, Handle::default()));
        let [dx, dy, dz] = obj.offset;
        let point = self.object(
            "javax.vecmath.Point3i",
            &[
                ("x", Number(dx.into())),
                ("y", Number(dy.into())),
                ("z", Number(dz.into())),
            ],
        );
        let mut attrs = vec![(self.text_node("WPObject.offset"), point)];
        for (key, &value) in &obj.attributes {
            let attribute = match key.as_str() {
                "randomRotation" | "needsFoundation" | "extendFoundation" | "spawnInWater"
                | "spawnOnWater" | "manageWaterlogged" => self.object(
                    "java.lang.Boolean",
                    &[("value", Number((value != 0).into()))],
                ),
                _ => self.boxed_int(value),
            };
            attrs.push((self.text_node(&format!("WPObject.{key}")), attribute));
        }
        let attributes = self.map_node(attrs);
        let name = self.text_node(&obj.name);
        let (entities, tiles) = self.object_entities(obj);
        Ok(self.object(
            "org.pepsoft.worldpainter.objects.GenericObject",
            &[
                ("name", Ref(name)),
                ("dimX", Number(x.into())),
                ("dimY", Number(y.into())),
                ("dimZ", Number(z.into())),
                ("attributes", Ref(attributes)),
                ("entities", Ref(entities)),
                ("tileEntities", Ref(tiles)),
                ("data", Ref(data)),
            ],
        ))
    }
}
impl World2 {
    pub fn object_layer(
        &mut self,
        config: &ObjectLayer,
        objects: &[&GenericObject],
    ) -> Result<Layer> {
        if objects.is_empty() {
            return Err("empty Bo2ObjectTube".into());
        }
        let key = self.new_object_layer(config)?;
        let s = &mut self.stream;
        let mut seen = HashMap::new();
        let mut entries = Vec::new();
        for &obj in objects {
            let key = std::ptr::from_ref(obj);
            if let std::collections::hash_map::Entry::Vacant(e) = seen.entry(key) {
                e.insert(s.generic_object(obj)?);
            }
            entries.push(seen[&key]);
        }
        self.set_object_tube(key, &config.custom.name, entries)?;
        Ok(key)
    }
}

impl Stream {
    pub(super) fn object_entities(&mut self, obj: &GenericObject) -> (Handle, Handle) {
        // Entity.fromNBT recognises legacy mob IDs. TileEntity.fromNBT also
        // accepts the namespaced IDs and the older capitalised Id key.
        let id = |tag: &fastnbt::Value, tile: bool| {
            let fastnbt::Value::Compound(fields) = tag else {
                return None;
            };
            match fields
                .get("id")
                .or_else(|| if tile { fields.get("Id") } else { None })
            {
                Some(fastnbt::Value::String(id)) => Some(id.clone()),
                _ => None,
            }
        };
        let mut entities = Vec::new();
        for (pos, tag) in &obj.entities {
            let class = match id(tag, false).as_deref() {
                Some("Painting") => "org.pepsoft.minecraft.Painting",
                Some("Villager") => "org.pepsoft.minecraft.Villager",
                Some("Player") => "org.pepsoft.minecraft.Player",
                _ => "org.pepsoft.minecraft.Entity",
            };
            let tag = self.jnbt_node("", tag);
            let rel = self.append_node(Node::PrimitiveArray(
                b'D',
                pos.iter().flat_map(|v| v.to_be_bytes()).collect(),
                Handle::default(),
            ));
            entities.push(self.object(class, &[("tag", Ref(tag)), ("relPos", Ref(rel))]));
        }
        let entities = self.append_node(Node::Objects(entities, Handle::default()));
        let mut tiles = Vec::new();
        for tag in &obj.tile_entities {
            let class = match id(tag, true).as_deref() {
                Some("Chest" | "minecraft:chest") => "org.pepsoft.minecraft.Chest",
                Some("Sign" | "minecraft:sign") => "org.pepsoft.minecraft.Sign",
                _ => "org.pepsoft.minecraft.TileEntity",
            };
            let tag = self.jnbt_node("", tag);
            tiles.push(self.object(class, &[("tag", Ref(tag))]));
        }
        let tiles = self.append_node(Node::Objects(tiles, Handle::default()));
        (entities, tiles)
    }
    pub(super) fn jnbt_node(&mut self, name: &str, value: &fastnbt::Value) -> Handle {
        use fastnbt::Value::*;
        let (kind, field) = match value {
            Byte(n) => ("Byte", Number((*n).into())),
            Short(n) => ("Short", Number((*n).into())),
            Int(n) => ("Int", Number((*n).into())),
            Long(n) => ("Long", Number(*n)),
            Float(n) => ("Float", crate::object_stream::Field::Float((*n).into())),
            Double(n) => ("Double", crate::object_stream::Field::Float(*n)),
            String(v) => ("String", Ref(self.text_node(v))),
            ByteArray(a) => (
                "ByteArray",
                Ref(self.append_node(Node::PrimitiveArray(
                    b'B',
                    a.iter().map(|&b| b as u8).collect(),
                    Handle::default(),
                ))),
            ),
            IntArray(a) => (
                "IntArray",
                Ref(self.append_node(Node::PrimitiveArray(
                    b'I',
                    a.iter().flat_map(|n| n.to_be_bytes()).collect(),
                    Handle::default(),
                ))),
            ),
            LongArray(a) => (
                "LongArray",
                Ref(self.append_node(Node::PrimitiveArray(
                    b'J',
                    a.iter().flat_map(|n| n.to_be_bytes()).collect(),
                    Handle::default(),
                ))),
            ),
            Compound(c) => {
                let entries = c
                    .iter()
                    .map(|(k, v)| (self.text_node(k), self.jnbt_node(k, v)))
                    .collect();
                ("Compound", Ref(self.map_node(entries)))
            }
            List(l) => {
                let elems = l.iter().map(|v| self.jnbt_node("", v)).collect();
                (
                    "List",
                    Ref(self.append_node(Node::Objects(elems, Handle::default()))),
                )
            }
        };
        let label = self.text_node(name);
        self.object(
            &format!("org.jnbt.{kind}Tag"),
            &[("name", Ref(label)), ("value", field)],
        )
    }
}

const MODES: [&str; 5] = [
    "waterMode",
    "lavaMode",
    "sandMode",
    "gravelMode",
    "cementMode",
];
const CHECKS: [&str; 8] = [
    "flowWater",
    "flowLava",
    "calculateSkyLight",
    "calculateBlockLight",
    "calculateLeafDistance",
    "removeFloatingLeaves",
    "makeAllLeavesPersistent",
    "leavePlants",
];
#[derive(serde::Serialize, Deserialize)]
pub struct JavaSettings {
    modes: [String; 5],
    flags: [bool; 8],
}
impl World2 {
    pub fn java_settings(&self, dimension: Handle) -> Option<JavaSettings> {
        let s = &self.stream;
        let h = s.reference(dimension, "exportSettings");
        if h == Handle::default() {
            return None;
        }
        let modes = MODES.map(|k| {
            s.string_field(h, k)
                .unwrap_or(if matches!(k, "waterMode" | "lavaMode") {
                    "DROP"
                } else {
                    "LEAVE_FLOATING"
                })
                .to_owned()
        });
        let mut flags = std::array::from_fn(|i| s.int(h, CHECKS[i], i32::from(i < 5)) != 0);
        if s.int(h, "version", 0) < 1 {
            flags[2..5].fill(true);
        }
        flags[7] = !flags[7];
        Some(JavaSettings { modes, flags })
    }
    pub fn set_java_settings(
        &mut self,
        dimension: Handle,
        settings: Option<JavaSettings>,
    ) -> Result<()> {
        let s = &mut self.stream;
        let Some(mut settings) = settings else {
            return s.set_field(dimension, "exportSettings", Ref(Handle::default()));
        };
        if settings.flags[5] && !settings.flags[4] {
            return Err("removeFloatingLeaves requires calculateLeafDistance".into());
        }
        let h = s.object(
            "org.pepsoft.worldpainter.platforms.JavaExportSettings",
            &[("version", Number(1))],
        );
        for (key, mode) in MODES.into_iter().zip(settings.modes) {
            if !matches!(mode.as_str(), "LEAVE_FLOATING" | "DROP" | "SUPPORT") {
                return Err("invalid float mode".into());
            }
            let value = s.text_node(&mode);
            s.set_field(h, key, Ref(value))?;
        }
        settings.flags[7] = !settings.flags[7];
        for (key, flag) in CHECKS.into_iter().zip(settings.flags) {
            s.set_field(h, key, Number(flag.into()))?;
        }
        s.set_field(dimension, "exportSettings", Ref(h))
    }
}
