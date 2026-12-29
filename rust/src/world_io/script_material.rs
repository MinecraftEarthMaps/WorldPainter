// SPDX-License-Identifier: GPL-3.0-or-later
//! MixedMaterial constructors, rows, noise and GroundCoverLayer settings.
use super::{scripted::Material, *};
use crate::object_stream::{
    schema::Graph,
    Field::{Float, Number, Ref},
};
use flate2::{write::GzEncoder, Compression};
use serde::Deserialize;

#[derive(Clone, Deserialize)]
pub struct Noise {
    seed: String,
    range: i32,
    roughness: i32,
    scale: f32,
}

impl Noise {
    pub(super) fn build(&self, s: &mut Stream) -> Result<Handle> {
        Ok(s.object(
            "org.pepsoft.worldpainter.NoiseSettings",
            &[
                ("seed", Number(self.seed.parse()?)),
                ("range", Number(self.range.into())),
                ("roughness", Number(self.roughness.into())),
                ("scale", Float(self.scale.into())),
            ],
        ))
    }
}

#[derive(Deserialize)]
struct Row {
    material: Material,
    occurrence: i32,
    scale: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    name: String,
    rows: Vec<Row>,
    biome: i32,
    colour: Option<i32>,
    mode: String,
    scale: f32,
    variation: Option<Noise>,
    repeat: bool,
    x_slope: f64,
    y_slope: f64,
}

impl Mix {
    /// Use the same material registry and readResolve identity as a .terrain
    /// file. Installing the same instance twice retains its UUID.
    pub fn encode(self) -> Result<Vec<u8>> {
        match self.mode.as_str() {
            "SIMPLE" if self.rows.len() == 1 => {}
            "BLOBS" | "NOISE" | "LAYERED" if self.rows.len() >= 2 => {}
            _ => return Err(format!("Invalid row count for {} mode", self.mode).into()),
        }
        if !self.repeat && (self.x_slope != 0. || self.y_slope != 0.) {
            return Err("Angle may not be non-zero if repeat is false".into());
        }
        let mut s = Stream::empty();
        let mut rows = Vec::with_capacity(self.rows.len());
        for row in self.rows {
            let m = s.material_node(&row.material);
            rows.push(s.object(
                "org.pepsoft.worldpainter.MixedMaterial$Row",
                &[
                    ("material", Ref(m)),
                    ("occurrence", Number(row.occurrence.into())),
                    ("scale", Float(row.scale.into())),
                ],
            ));
        }
        let rows = s.append_node(Node::Objects(rows, Handle::default()));
        let id = s.new_id();
        let name = s.text_node(&self.name);
        let mode = s.text_node(&self.mode);
        let colour = self.colour.map(|n| s.boxed_int(n)).unwrap_or_default();
        let variation = self
            .variation
            .map(|n| n.build(&mut s))
            .transpose()?
            .unwrap_or_default();
        let h = s.object(
            "org.pepsoft.worldpainter.MixedMaterial",
            &[
                ("id", Ref(id)),
                ("name", Ref(name)),
                ("mode", Ref(mode)),
                ("rows", Ref(rows)),
                ("biome", Number(self.biome.into())),
                ("colour", Ref(colour)),
                ("scale", Float(self.scale.into())),
                ("variation", Ref(variation)),
                ("repeat", Number(self.repeat.into())),
                ("layerXSlope", Float(self.x_slope)),
                ("layerYSlope", Float(self.y_slope)),
            ],
        );
        s.encode_mixed(h)
    }
}

impl Stream {
    pub(super) fn read_script_mixed(&mut self, data: &[u8]) -> Result<Handle> {
        let m = *self
            .read_part(GzDecoder::new(data))?
            .first()
            .ok_or("empty material")?;
        if self.class_name(m) != Some("org.pepsoft.worldpainter.MixedMaterial") {
            return Err("expected MixedMaterial".into());
        }
        Ok(m)
    }
    pub fn encode_mixed(&self, h: Handle) -> Result<Vec<u8>> {
        if self.class_name(h) != Some("org.pepsoft.worldpainter.MixedMaterial") {
            return Err("Expected MixedMaterial".into());
        }
        let mut graph = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let root = graph.s.import_graph(self, h)?;
        graph.complete(&[root])?;
        let mut out = GzEncoder::new(Vec::new(), Compression::fast());
        graph.s.write_part(&mut out, &[root])?;
        Ok(out.finish()?)
    }
}

// Absent fields retain the corresponding values on an imported custom layer.
// An explicitly cleared noise setting must stay distinct from an absent edit.
#[derive(Default)]
pub struct CoverChanges {
    pub material: Option<Vec<u8>>,
    pub noise: Option<Option<Noise>>,
    pub smooth: Option<bool>,
    pub anchor: Option<String>,
    pub shape: Option<String>,
    pub name: Option<String>,
    pub thickness: Option<i32>,
    pub width: Option<i32>,
    pub index: Option<Option<i32>>,
    pub export: Option<bool>,
    pub hide: Option<bool>,
    pub opacity: Option<f32>,
    pub biome: Option<i32>,
    pub palette: Option<Option<String>>,
    pub palette_index: Option<Option<i32>>,
    pub colour: Option<i32>,
}
const BASE_VERSION: &str = "org.pepsoft.worldpainter.layers.CustomLayer#version";
const BASE_COLOUR: &str = "org.pepsoft.worldpainter.layers.CustomLayer#colour";
impl Stream {
    // The deprecated colour on GroundCoverLayer shadows the field on
    // CustomLayer. Java's readObject moves any nonzero legacy paint first.
    pub fn script_colour(&self, h: Handle) -> i64 {
        match self.number(h, "colour") {
            Some(0) | None => self.number(h, BASE_COLOUR).unwrap_or(0),
            Some(n) => n,
        }
    }
    fn migrate_cover(&mut self, h: Handle) -> Result<()> {
        let version = self.custom_layer_version(h);
        if version < 1 {
            self.set_field(h, "biome", Number(-1))?;
        }
        if version < 2 {
            let palette = self.text_node("Custom Layers");
            self.set_field(h, "palette", Ref(palette))?;
        }
        if version < 3 {
            self.set_field(h, "export", Number(1))?;
        }
        if version < 4 {
            self.set_field(h, "opacity", Float(1.))?;
            self.set_field(h, "version", Number(4))?;
            self.set_field(h, BASE_VERSION, Number(4))?;
        }
        let colour = self.script_colour(h);
        self.set_field(h, BASE_COLOUR, Number(colour))?;
        self.set_field(h, "colour", Number(0))
    }
}
impl World2 {
    pub fn new_cover(
        &mut self,
        id: &str,
        name: &str,
        material_name: &str,
        colour: i32,
    ) -> Result<Layer> {
        let (layer, h) = self.script_layer_with_id(
            "org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer",
            name,
            "BIT",
            id,
        )?;
        let s = &mut self.stream;
        let desc = s.text_node(&format!("a layer of {material_name} on top of the terrain"));
        let edge = s.text_node("SHEER");
        let anchor = s.text_node("TERRAIN");
        for (k, v) in [
            ("colour", Number(colour.into())),
            ("description", Ref(desc)),
            ("edgeShape", Ref(edge)),
            ("layerAnchor", Ref(anchor)),
            ("thickness", Number(1)),
            ("edgeWidth", Number(1)),
        ] {
            s.set_field(h, k, v)?;
        }
        Ok(layer)
    }
    pub fn update_cover(&mut self, key: Layer, c: &CoverChanges) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        if !s.instance_of(
            h,
            "org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer",
        ) {
            return Err("expected a GroundCoverLayer".into());
        }
        s.migrate_cover(h)?;
        if let Some(n) = c.colour {
            s.set_field(h, BASE_COLOUR, Number(n.into()))?;
            s.set_field(h, "storedPattern", Ref(Handle::default()))?;
            s.set_field(h, "storedIcon", Ref(Handle::default()))?;
        }
        if let Some(n) = c.opacity {
            s.set_field(h, "opacity", Float(n.into()))?;
        }
        if let Some(n) = c.biome {
            s.set_field(h, "biome", Number(n.into()))?;
        }
        if let Some(value) = &c.palette {
            let text = value.as_deref().map(|v| s.text_node(v)).unwrap_or_default();
            s.set_field(h, "palette", Ref(text))?;
        }
        if let Some(index) = c.palette_index {
            let index = index.map(|v| s.boxed_int(v)).unwrap_or_default();
            s.set_field(h, "paletteIndex", Ref(index))?;
        }
        for (k, v) in [("export", c.export), ("hide", c.hide)] {
            if let Some(v) = v {
                s.set_field(h, k, Number(v.into()))?;
            }
        }
        if let Some(data) = &c.material {
            let m = s.read_script_mixed(data)?;
            s.set_field(h, "mixedMaterial", Ref(m))?;
        }
        if let Some(noise) = &c.noise {
            let n = noise
                .as_ref()
                .map(|n| n.build(s))
                .transpose()?
                .unwrap_or_default();
            s.set_field(h, "noiseSettings", Ref(n))?;
        }
        if let Some(smooth) = c.smooth {
            s.set_field(h, "smooth", Number(smooth.into()))?;
        }
        if let Some(index) = c.index {
            let v = index.map(|i| s.boxed_int(i)).unwrap_or_default();
            s.set_field(h, "index", Ref(v))?;
        }
        for (field, value) in [
            ("layerAnchor", &c.anchor),
            ("edgeShape", &c.shape),
            ("name", &c.name),
        ] {
            if let Some(value) = value {
                let v = s.text_node(value);
                s.set_field(h, field, Ref(v))?;
            }
        }
        if c.name.is_some() || c.thickness.is_some() {
            let n = c.thickness.unwrap_or_else(|| s.int(h, "thickness", 1));
            let name = s.string_field(h, "name").unwrap_or_default();
            let desc = s.text_node(&format!(
                "a {n} block layer of {name} on top of the terrain"
            ));
            s.set_field(h, "description", Ref(desc))?;
        }
        for (field, n) in [("thickness", c.thickness), ("edgeWidth", c.width)] {
            if let Some(n) = n {
                s.set_field(h, field, Number(n.into()))?;
            }
        }
        Ok(())
    }
}
