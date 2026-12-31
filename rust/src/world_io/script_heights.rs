// SPDX-License-Identifier: GPL-3.0-or-later
//! Mutable HeightMapTileFactory trees shared by WorldIO and the script evaluator.
//! Nodes are ordered children first so references can be shared without cycles.
use super::*;
use crate::object_stream::{
    schema::Graph,
    Field::{Float, Number, Ref},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum HeightNode {
    Bitmap {
        index: usize,
        channel: usize,
        repeat: bool,
    },
    Constant {
        height: f64,
    },
    Banded {
        lengths: [i32; 2],
        ends: [f64; 2],
        smooth: bool,
    },
    NinePatch {
        inner: i32,
        border: i32,
        coast: i32,
        height: f64,
    },
    Mandelbrot,
    Shelving {
        period: i32,
        strength: i32,
    },
    Slope {
        vertical: f32,
    },
    Displacement,
    Transforming {
        scale: [f32; 2],
        offset: [i32; 2],
        rotation: f32,
    },
    Bicubic {
        repeat: bool,
    },
    Product,
    Sum,
    Difference,
    Maximising,
    Minimising,
    Noise {
        height: f64,
        scale: f64,
        octaves: i32,
        seed: String,
    },
}
#[derive(Serialize, Deserialize)]
pub struct MapRow {
    node: HeightNode,
    name: Option<String>,
    seed: String,
    offset: Option<String>,
    children: Vec<usize>,
}

impl Stream {
    pub(super) fn read_map(
        &self,
        h: Handle,
        rows: &mut Vec<MapRow>,
        ids: &mut HashMap<Handle, usize>,
        depth: usize,
    ) -> Option<usize> {
        if let Some(i) = ids.get(&h) {
            return Some(*i);
        }
        if depth > 32 {
            return None;
        }
        use HeightNode::*;
        let int = |k| self.int(h, k, 0);
        let real = |k| self.real(h, k, 0.);
        let seed = self.number(h, "seed").unwrap_or_default();
        let offset = self.number(h, "seedOffset");
        let height = if int("version") == 0 {
            real("height")
        } else {
            real("dHeight")
        };
        let kind = self
            .class_name(h)?
            .strip_prefix("org.pepsoft.worldpainter.heightMaps.")?;
        let (node, count) = match kind {
            "ConstantHeightMap" => (Constant { height }, 0),
            "NoiseHeightMap" => (
                Noise {
                    height,
                    scale: real("scale"),
                    octaves: int("octaves"),
                    seed: self
                        .number(self.reference(h, "perlinNoise"), "seed")
                        .unwrap_or_else(|| seed.wrapping_add(offset.unwrap_or_default()))
                        .to_string(),
                },
                0,
            ),
            "SumHeightMap" => (Sum, 2),
            "DifferenceHeightMap" => (Difference, 2),
            "MinimisingHeightMap" => (Minimising, 2),
            "MaximisingHeightMap" => (Maximising, 2),
            "ProductHeightMap" => (Product, 2),
            "DisplacementHeightMap" => (Displacement, 3),
            "BicubicHeightMap" if int("repeat") == 0 => (Bicubic { repeat: false }, 1),
            "MandelbrotHeightMap" => (Mandelbrot, 0),
            "ShelvingHeightMap" => (
                Shelving {
                    period: int("shelveHeight"),
                    strength: int("shelveStrength"),
                },
                1,
            ),
            "SlopeHeightMap" => (
                Slope {
                    vertical: real("verticalScaling") as f32,
                },
                1,
            ),
            "NinePatchHeightMap" if int("innerSizeX") == int("innerSizeY") => (
                NinePatch {
                    inner: int("innerSizeX"),
                    border: int("borderSize"),
                    coast: int("coastSize"),
                    height: real("height"),
                },
                0,
            ),
            "BandedHeightMap" => (
                Banded {
                    lengths: [int("segment1Length"), int("segment2Length")],
                    ends: [real("segment1EndHeight"), real("segment2EndHeight")],
                    smooth: int("smooth") != 0,
                },
                0,
            ),
            "TransformingHeightMap" => (
                Transforming {
                    scale: [real("scaleX") as f32, real("scaleY") as f32],
                    offset: [int("offsetX"), int("offsetY")],
                    rotation: real("rotation") as f32,
                },
                1,
            ),
            _ => return None,
        };
        let mut children = vec![];
        for i in 0..count {
            let legacy = self.reference(h, ["heightMap1", "heightMap2", "heightMap3"][i]);
            let child = if kind == "SumHeightMap" && legacy != Handle::default() {
                legacy
            } else {
                self.elements(self.reference(h, "children"))
                    .nth(i)
                    .unwrap_or(legacy)
            };
            children.push(self.read_map(child, rows, ids, depth + 1)?);
        }
        let id = rows.len();
        ids.insert(h, id);
        rows.push(MapRow {
            node,
            name: self.string_field(h, "name").map(str::to_owned),
            seed: seed.to_string(),
            offset: offset.map(|n| n.to_string()),
            children,
        });
        Some(id)
    }

    pub(super) fn write_maps(&mut self, rows: Vec<MapRow>) -> Result<Vec<Handle>> {
        use HeightNode::*;
        let sdk = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let mut nodes = Vec::new();
        for row in rows {
            let kind = match &row.node {
                Constant { .. } => "Constant",
                Noise { .. } => "Noise",
                Sum => "Sum",
                Difference => "Difference",
                Product => "Product",
                Minimising => "Minimising",
                Maximising => "Maximising",
                Displacement => "Displacement",
                Shelving { .. } => "Shelving",
                Slope { .. } => "Slope",
                Mandelbrot => "Mandelbrot",
                NinePatch { .. } => "NinePatch",
                Banded { .. } => "Banded",
                Transforming { .. } => "Transforming",
                Bicubic { repeat: false } => "Bicubic",
                Bicubic { repeat: true } | Bitmap { .. } => {
                    return Err("cannot serialize raster factory height map".into())
                }
            };
            let h = self.import_graph(&sdk.s, sdk.get(&format!("map.{kind}"))?)?;
            let name = row.name.map(|n| self.text_node(&n)).unwrap_or_default();
            self.set_field(h, "name", Ref(name))?;
            self.set_field(h, "seed", Number(row.seed.parse()?))?;
            let array = self.reference(h, "children");
            if let Node::Objects(items, desc) = self.node(array) {
                if row.children.len() != items.len() {
                    return Err("wrong height map child count".into());
                }
                let desc = *desc;
                let mut children = vec![];
                for i in row.children {
                    let child = *nodes.get(i).ok_or("invalid height map child")?;
                    self.set_field(child, "parent", Ref(h))?;
                    children.push(child);
                }
                let array = self.append_node(Node::Objects(children, desc));
                self.set_field(h, "children", Ref(array))?;
            }
            match row.node {
                Constant { height } => self.set_field(h, "dHeight", Float(height))?,
                Noise {
                    height,
                    scale,
                    octaves,
                    seed,
                } => {
                    self.set_field(h, "dHeight", Float(height))?;
                    self.set_field(h, "scale", Float(scale))?;
                    self.set_field(h, "octaves", Number(octaves.into()))?;
                    self.set_field(
                        h,
                        "seedOffset",
                        Number(row.offset.as_deref().unwrap_or("0").parse()?),
                    )?;
                    self.set_noise_seed(self.reference(h, "perlinNoise"), seed.parse()?)?;
                }
                Shelving { period, strength } => {
                    self.set_field(h, "shelveHeight", Number(period.into()))?;
                    self.set_field(h, "shelveStrength", Number(strength.into()))?;
                }
                Slope { vertical } => {
                    self.set_field(h, "verticalScaling", Float(vertical.into()))?
                }
                Banded {
                    lengths: [a, b],
                    ends: [x, y],
                    smooth,
                } => {
                    for (k, v) in [
                        ("segment1Length", a),
                        ("segment2Length", b),
                        ("totalLength", a.wrapping_add(b)),
                        ("smooth", smooth as i32),
                    ] {
                        self.set_field(h, k, Number(v.into()))?;
                    }
                    for (k, v) in [
                        ("segment1EndHeight", x),
                        ("segment2EndHeight", y),
                        ("segment1EndDelta", x - y),
                        ("segment2EndDelta", y - x),
                    ] {
                        self.set_field(h, k, Float(v))?;
                    }
                }
                NinePatch {
                    inner,
                    border,
                    coast,
                    height,
                } => {
                    let total = inner.wrapping_add(border);
                    for (k, v) in [
                        ("innerSizeX", inner),
                        ("innerSizeY", inner),
                        ("borderSize", border),
                        ("coastSize", coast),
                        ("borderTotalX", total),
                        ("borderTotalY", total),
                        ("coastTotalX", total.wrapping_add(coast)),
                        ("coastTotalY", total.wrapping_add(coast)),
                    ] {
                        self.set_field(h, k, Number(v.into()))?;
                    }
                    self.set_field(h, "height", Float(height))?;
                    self.set_field(h, "halfHeight", Float(height / 2.))?;
                }
                Transforming {
                    scale,
                    offset,
                    rotation,
                } => {
                    for (k, v) in [
                        ("scaleX", scale[0]),
                        ("scaleY", scale[1]),
                        ("rotation", rotation),
                    ] {
                        self.set_field(h, k, Float(v.into()))?;
                    }
                    self.set_field(h, "offsetX", Number(offset[0].into()))?;
                    self.set_field(h, "offsetY", Number(offset[1].into()))?;
                    let only = scale == [1.; 2] && rotation == 0.;
                    self.set_field(h, "translateOnly", Number(only.into()))?;
                    if only {
                        self.set_field(h, "transform", Ref(Handle::default()))?;
                    } else {
                        let t = self.reference(h, "transform");
                        let [sx, sy] = scale.map(|n| f64::from(1f32 / n));
                        let [dx, dy] = offset.map(|n| f64::from(n.wrapping_neg()));
                        let (sin, cos) = (-f64::from(rotation)).sin_cos();
                        for (k, v) in [
                            ("m00", sx * cos),
                            ("m01", -sx * sin),
                            ("m02", sx * dx),
                            ("m10", sy * sin),
                            ("m11", sy * cos),
                            ("m12", sy * dy),
                        ] {
                            self.set_field(t, k, Float(v))?;
                        }
                    }
                }
                _ => {}
            }
            nodes.push(h);
        }
        Ok(nodes)
    }
    pub(super) fn set_noise_seed(&mut self, noise: Handle, seed: i64) -> Result<()> {
        self.set_field(noise, "seed", Number(seed))?;
        let fast = self.reference(noise, "fastPerlin");
        let pairs = self.reference(fast, "permPair");
        if let Node::PrimitiveArray(b'S', _, desc) = *self.node(pairs) {
            let bytes = crate::perlin::PerlinNoise::new(seed).permutation_pairs();
            let array = self.append_node(Node::PrimitiveArray(b'S', bytes, desc));
            self.set_field(fast, "permPair", Ref(array))?;
        }
        Ok(())
    }
}

impl World2 {
    pub fn factory_map_rows(&self, f: Handle) -> Option<Vec<MapRow>> {
        let mut rows = vec![];
        self.stream.read_map(
            self.stream.reference(f, "heightMap"),
            &mut rows,
            &mut HashMap::new(),
            0,
        )?;
        Some(rows)
    }
    pub fn set_factory_map(&mut self, f: Handle, rows: Vec<MapRow>) -> Result<()> {
        let mut temp = Stream::empty();
        let root = temp.write_maps(rows)?.pop().ok_or("empty height map")?;
        let map = self.stream.import_graph(&temp, root)?;
        self.stream.set_field(f, "heightMap", Ref(map))?;
        self.stream.raster_factories.remove(&f);
        Ok(())
    }
    // Java BitmapHeightMap retains a non-serializable BufferedImage. Keep the
    // live evaluator available for generation without replacing it on save.
    pub fn set_raster_factory(&mut self, f: Handle, map: std::sync::Arc<crate::Heights>) {
        self.stream.raster_factories.insert(f, map);
    }
    pub fn check_factory_save(&self) -> Result<()> {
        if self.dimensions.values().any(|d| {
            self.stream
                .raster_factories
                .contains_key(&self.stream.reference(d.source, "tileFactory"))
        }) {
            return Err("java.io.NotSerializableException: java.awt.image.BufferedImage".into());
        }
        Ok(())
    }
    pub fn resize_factory(&mut self, f: Handle, [min, max]: [i32; 2]) -> Result<()> {
        if !(1..=65536).contains(&(max as i64 - min as i64)) {
            return Err("invalid factory height range".into());
        }
        self.stream.set_field(f, "minHeight", Number(min.into()))?;
        self.stream.set_field(f, "maxHeight", Number(max.into()))
    }
}
