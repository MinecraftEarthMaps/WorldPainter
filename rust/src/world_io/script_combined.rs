// SPDX-License-Identifier: GPL-3.0-or-later
//! CombinedLayer structure shared by the live scripting API and WorldIO.
use super::*;
use crate::object_stream::{
    schema::Graph,
    Field::{Float, Number, Ref},
};
use serde::{Deserialize, Serialize};

pub const CLASS: &str = "org.pepsoft.worldpainter.layers.CombinedLayer";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSettings {
    pub name: String,
    pub description: Option<String>,
    pub colour: i32,
    pub biome: i32,
    pub palette: Option<String>,
    pub palette_index: Option<i32>,
    pub export_index: Option<i32>,
    pub export: bool,
    pub hide: bool,
    pub opacity: f32,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(flatten)]
    pub custom: CustomSettings,
    pub paint: bool,
    pub terrain: Option<String>,
}
impl Stream {
    pub fn custom_settings(&self, h: Handle) -> CustomSettings {
        let v = self.custom_layer_version(h);
        let text = |k| self.string_field(h, k).map(str::to_owned);
        let index = |k| self.number(self.reference(h, k), "value").map(|n| n as i32);
        CustomSettings {
            name: text("name").unwrap_or_default(),
            description: text("description"),
            colour: self.int(h, "colour", -1),
            biome: if v < 1 { -1 } else { self.int(h, "biome", -1) },
            palette: if v < 2 {
                Some("Custom Layers".into())
            } else {
                text("palette")
            },
            palette_index: index("paletteIndex"),
            export_index: index("index"),
            export: self.exports_custom_layer(h),
            hide: self.int(h, "hide", 0) != 0,
            opacity: if v < 4 {
                1.
            } else {
                self.real(h, "opacity", 1.) as f32
            },
        }
    }
    pub fn combined_settings(&self, h: Handle) -> Settings {
        Settings {
            custom: self.custom_settings(h),
            paint: self.int(h, "applyTerrainAndBiomeOnExport", 0) != 0,
            terrain: self.string_field(h, "terrain").map(str::to_owned),
        }
    }
}
impl World2 {
    pub fn new_combined(&mut self, id: &str, name: &str) -> Result<Layer> {
        let (key, h) = self.script_layer_with_id(CLASS, name, "NIBBLE", id)?;
        self.stream.set_field(h, "priority", Number(55))?;
        Ok(key)
    }
    // Builtins painted on new native tiles may have no stream representation
    // yet. Use the SDK singleton's actual layer id (not its display name).
    pub(super) fn member_handle(&mut self, key: Layer) -> Result<Handle> {
        let h = self.script_layer_handle(key);
        if h != Handle::default() {
            return Ok(h);
        }
        let LayerId::Builtin(name) = key.id else {
            return Err("missing child layer".into());
        };
        let class = match name {
            "Category" => "GardenCategory",
            "Pine" => "PineForest",
            "Deciduous" => "DeciduousForest",
            "Swamp" => "SwampLand",
            _ => name,
        };
        let sdk = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let h = self
            .stream
            .import_graph(&sdk.s, sdk.get(&format!("layer.{class}"))?)?;
        if layer(&self.stream, h, &mut self.layers)? != key {
            return Err("inconsistent child layer identity".into());
        }
        Ok(h)
    }
    pub fn combined_member(&self, h: Handle) -> Result<Layer> {
        Ok(self
            .layers
            .get(self.stream.layer_id(h)?)
            .ok_or("unknown combined layer member")?
            .0)
    }
    pub fn configure_combined(
        &mut self,
        key: Layer,
        c: Settings,
        children: Vec<Layer>,
        factors: Vec<(Layer, f32)>,
    ) -> Result<()> {
        let h = self.script_layer_handle(key);
        if self.stream.class_name(h) != Some(CLASS) {
            return Err("expected CombinedLayer".into());
        }
        let members = children
            .into_iter()
            .map(|l| self.member_handle(l))
            .collect::<Result<Vec<_>>>()?;
        let mut entries = vec![];
        for (l, f) in factors {
            let child = self.member_handle(l)?;
            let factor = self
                .stream
                .object("java.lang.Float", &[("value", Float(f.into()))]);
            entries.push((child, factor));
        }
        let s = &mut self.stream;
        let list = s.append_node(Node::Objects(members, Handle::default()));
        let map = s.map_node(entries);
        s.set_field(h, "layers", Ref(list))?;
        s.set_field(h, "factors", Ref(map))?;
        s.set_field(h, "applyTerrainAndBiomeOnExport", Number(c.paint.into()))?;
        s.set_field(h, "version", Number(4))?;
        let terrain = c.terrain.map(|v| s.text_node(&v)).unwrap_or_default();
        s.set_field(h, "terrain", Ref(terrain))?;
        s.write_custom_settings(h, &c.custom)
    }
}
impl Stream {
    pub(super) fn write_custom_settings(&mut self, h: Handle, c: &CustomSettings) -> Result<()> {
        let s = self;
        let previous = if s.class_name(h) == Some(super::script_objects::CLASS) {
            s.object_settings(h).custom.colour
        } else {
            s.int(h, "colour", -1)
        };
        if c.colour != previous {
            s.set_field(h, "storedPattern", Ref(Handle::default()))?;
            s.set_field(h, "storedIcon", Ref(Handle::default()))?;
        }
        for (name, value) in [
            ("colour", Number(c.colour.into())),
            ("opacity", Float(c.opacity.into())),
            ("export", Number(c.export.into())),
            ("biome", Number(c.biome.into())),
            ("hide", Number(c.hide.into())),
            (
                "org.pepsoft.worldpainter.layers.CustomLayer#version",
                Number(4),
            ),
        ] {
            s.set_field(h, name, value)?;
        }
        for (key, value) in [
            ("name", Some(c.name.as_str())),
            ("description", c.description.as_deref()),
            ("palette", c.palette.as_deref()),
        ] {
            let text = value.map(|v| s.text_node(v)).unwrap_or_default();
            s.set_field(h, key, Ref(text))?;
        }
        for (key, value) in [("index", c.export_index), ("paletteIndex", c.palette_index)] {
            let n = value.map(|v| s.boxed_int(v)).unwrap_or_default();
            s.set_field(h, key, Ref(n))?;
        }
        Ok(())
    }
}
