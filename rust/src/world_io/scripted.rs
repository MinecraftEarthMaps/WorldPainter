// SPDX-License-Identifier: GPL-3.0-or-later
//! Constructors for script-created materials and custom layers. Use the same
//! arena and exporter paths as objects loaded from a WorldPainter project.
use super::*;
use crate::object_stream::Field::{Number, Ref};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Material {
    pub name: String,
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
}
impl Material {
    pub fn minecraft(name: &str) -> Self {
        Self {
            name: format!("minecraft:{name}"),
            properties: BTreeMap::new(),
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantSettings {
    pub occurrence: i16,
    pub growth_from: i32,
    pub growth_to: i32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plants {
    pub name: String,
    pub only_on_valid_blocks: bool,
    pub generate_farmland: bool,
    pub export_index: Option<i32>,
    pub settings: Vec<Option<PlantSettings>>,
}

impl Stream {
    fn text_node(&mut self, v: &str) -> Handle {
        self.append_node(Node::Text(v.to_owned()))
    }
    fn map_node(&mut self, items: Vec<(Handle, Handle)>) -> Handle {
        let (keys, values) = items.into_iter().unzip();
        let keys = self.append_node(Node::Objects(keys));
        let values = self.append_node(Node::Objects(values));
        self.object(
            "com.google.common.collect.ImmutableMap$SerializedForm",
            &[("keys", Ref(keys)), ("values", Ref(values))],
        )
    }
    fn material_node(&mut self, material: &Material) -> Handle {
        let name = self.text_node(&material.name);
        let entries = material
            .properties
            .iter()
            .map(|(k, v)| (self.text_node(k), self.text_node(v)))
            .collect();
        let properties = self.map_node(entries);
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
            &[("material", Ref(material)), ("occurrence", Number(3))],
        );
        let rows = self.append_node(Node::Objects(vec![row]));
        let name = self.text_node(name);
        let mode = self.text_node("SIMPLE");
        self.object(
            "org.pepsoft.worldpainter.MixedMaterial",
            &[
                ("name", Ref(name)),
                ("rows", Ref(rows)),
                ("mode", Ref(mode)),
                ("biome", Number(-1)),
            ],
        )
    }
    fn boxed_int(&mut self, n: i32) -> Handle {
        self.object("java.lang.Integer", &[("value", Number(n.into()))])
    }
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
    fn script_layer(&mut self, class: &str, name: &str, size: &str) -> Result<(Layer, Handle)> {
        let s = &mut self.stream;
        let id = s.text_node(&format!("script:{}:{name}", self.layers.len()));
        let name = s.text_node(name);
        let size = s.text_node(size);
        let h = s.object(
            class,
            &[
                ("id", Ref(id)),
                ("name", Ref(name)),
                ("dataSize", Ref(size)),
            ],
        );
        Ok((layer(s, h, &mut self.layers)?, h))
    }
    pub fn surface_cover(&mut self, name: &str, material: &Material) -> Result<Layer> {
        let (key, h) = self.script_layer(
            "org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer",
            name,
            "BIT",
        )?;
        let s = &mut self.stream;
        let mixed = s.simple_mixed(name, material);
        let edge = s.text_node("SHEER");
        s.set_field(h, "mixedMaterial", Ref(mixed))?;
        s.set_field(h, "edgeShape", Ref(edge))?;
        s.set_field(h, "thickness", Number(-1))?;
        Ok(key)
    }
    pub fn plant_layer(&mut self, plants: &Plants, existing: Option<Layer>) -> Result<Layer> {
        let (key, h) = if let Some(l) = existing {
            self.layers
                .values()
                .copied()
                .find(|(k, _)| *k == l)
                .ok_or("unknown plant layer")?
        } else {
            self.script_layer(
                "org.pepsoft.worldpainter.layers.plants.PlantLayer",
                &plants.name,
                "BIT",
            )?
        };
        let s = &mut self.stream;
        let settings = plants
            .settings
            .iter()
            .map(|setting| match setting {
                None => Handle::default(),
                Some(v) => s.object(
                    "org.pepsoft.worldpainter.layers.plants.PlantLayer$PlantSettings",
                    &[
                        ("occurrence", Number(v.occurrence.into())),
                        ("growthFrom", Number(v.growth_from.into())),
                        ("growthTo", Number(v.growth_to.into())),
                    ],
                ),
            })
            .collect();
        let settings = s.append_node(Node::Objects(settings));
        let index = plants
            .export_index
            .map(|i| s.boxed_int(i))
            .unwrap_or_default();
        s.set_field(
            h,
            "org.pepsoft.worldpainter.layers.plants.PlantLayer#version",
            Number(2),
        )?;
        s.set_field(h, "settings", Ref(settings))?;
        s.set_field(h, "index", Ref(index))?;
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

pub struct GenericObject {
    pub name: String,
    pub size: [i32; 3],
    pub offset: [i32; 3],
    pub blocks: Vec<Option<Material>>,
    pub attributes: BTreeMap<String, i32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectLayer {
    pub name: String,
    pub density: i32,
    pub grid_x: i32,
    pub grid_y: i32,
    pub random_displacement: i32,
    pub export_index: Option<i32>,
}
impl Stream {
    fn generic_object(&mut self, obj: &GenericObject) -> Result<Handle> {
        let [x, y, z] = obj.size;
        if x <= 0
            || y <= 0
            || z <= 0
            || x.checked_mul(y)
                .and_then(|n| n.checked_mul(z))
                .map(|n| n as usize)
                != Some(obj.blocks.len())
        {
            return Err("invalid GenericObject dimensions".into());
        }
        let mut unique = BTreeMap::new();
        let data = obj
            .blocks
            .iter()
            .map(|v| {
                v.as_ref()
                    .map(|m| *unique.entry(m).or_insert_with(|| self.material_node(m)))
                    .unwrap_or_default()
            })
            .collect();
        let data = self.append_node(Node::Objects(data));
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
            attrs.push((
                self.text_node(&format!("WPObject.{key}")),
                self.boxed_int(value),
            ));
        }
        let attributes = self.map_node(attrs);
        let name = self.text_node(&obj.name);
        Ok(self.object(
            "org.pepsoft.worldpainter.objects.GenericObject",
            &[
                ("name", Ref(name)),
                ("dimX", Number(x.into())),
                ("dimY", Number(y.into())),
                ("dimZ", Number(z.into())),
                ("attributes", Ref(attributes)),
                ("data", Ref(data)),
            ],
        ))
    }
}
impl World2 {
    pub fn object_layer(
        &mut self,
        config: &ObjectLayer,
        objects: &[GenericObject],
    ) -> Result<Layer> {
        if objects.is_empty() {
            return Err("empty Bo2ObjectTube".into());
        }
        let (key, h) = self.script_layer(
            "org.pepsoft.worldpainter.layers.Bo2Layer",
            &config.name,
            "NIBBLE",
        )?;
        let s = &mut self.stream;
        let entries = objects
            .iter()
            .map(|obj| s.generic_object(obj))
            .collect::<Result<Vec<_>>>()?;
        let objects = s.append_node(Node::Objects(entries));
        let name = s.text_node(&config.name);
        let provider = s.object(
            "org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube",
            &[("name", Ref(name)), ("objects", Ref(objects))],
        );
        s.set_field(h, "objectProvider", Ref(provider))?;
        self.configure_objects(key, config)?;
        Ok(key)
    }
    pub fn configure_objects(&mut self, key: Layer, config: &ObjectLayer) -> Result<()> {
        let &(_, h) = self
            .layers
            .values()
            .find(|(k, _)| *k == key)
            .ok_or("unknown object layer")?;
        let s = &mut self.stream;
        let index = config
            .export_index
            .map(|i| s.boxed_int(i))
            .unwrap_or_default();
        s.set_field(h, "index", Ref(index))?;
        for (k, v) in [
            ("density", config.density),
            ("gridX", config.grid_x),
            ("gridY", config.grid_y),
            ("randomDisplacement", config.random_displacement),
        ] {
            s.set_field(h, k, Number(v.into()))?;
        }
        Ok(())
    }
}
