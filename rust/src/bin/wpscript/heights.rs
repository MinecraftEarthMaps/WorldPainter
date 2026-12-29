// SPDX-License-Identifier: GPL-3.0-or-later
//! Compile JavaScript height-map nodes into the same native operations
//! used by HeightMapTileFactory. Children share rasters and noise tables.
use super::bitmap::Bitmap;
use serde::Deserialize;
use std::sync::Arc;
use wp_slope::{anvil::Result, perlin::PerlinNoise, HeightRaster, Heights};

impl HeightRaster for Bitmap {
    fn dimensions(&self) -> [i32; 2] {
        [self.width as i32, self.height as i32]
    }
    fn sample(&self, x: i32, y: i32) -> f64 {
        self.sample(x, y)
    }
    fn range(&self) -> [f64; 2] {
        self.range()
    }
    fn colour(&self, x: i32, y: i32) -> Result<u32> {
        self.colour(x, y)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind")]
pub enum Node {
    Bitmap {
        index: usize,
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
#[derive(Default)]
pub struct Maps(Vec<Option<Arc<Heights>>>);
impl Maps {
    pub fn get(&self, index: usize) -> Result<&Arc<Heights>> {
        self.0
            .get(index)
            .and_then(Option::as_ref)
            .ok_or_else(|| "unknown height map".into())
    }
    pub fn release(&mut self, index: usize) {
        if let Some(slot) = self.0.get_mut(index) {
            *slot = None;
        }
    }
    pub fn insert(
        &mut self,
        node: Node,
        children: &[usize],
        images: &[Option<Arc<Bitmap>>],
    ) -> Result<usize> {
        use Heights as H;
        let child = |i: usize| -> Result<Arc<H>> {
            Ok(self
                .get(*children.get(i).ok_or("missing height map child")?)?
                .clone())
        };
        let map = match node {
            Node::Bitmap { index } => H::Raster(
                images
                    .get(index)
                    .and_then(Option::as_ref)
                    .ok_or("missing bitmap")?
                    .clone(),
            ),
            Node::Constant { height } => H::Constant(height),
            Node::Banded {
                lengths,
                ends,
                smooth,
            } => H::Banded(lengths.map(|x| x as f32), ends, smooth),
            Node::NinePatch {
                inner,
                border,
                coast,
                height,
            } => H::NinePatch([inner; 2], border, coast, height),
            Node::Mandelbrot => H::Mandelbrot,
            Node::Shelving { period, strength } => {
                H::Shelving(child(0)?, period.into(), strength.into())
            }
            Node::Slope { vertical } => H::Slope(child(0)?, vertical.into()),
            Node::Displacement => H::Displacement(child(0)?, child(1)?, child(2)?),
            Node::Transforming {
                scale,
                offset,
                rotation,
            } => H::transformed(child(0)?, scale, offset, rotation),
            Node::Bicubic { repeat } => {
                let base = child(0)?;
                let size = match base.extent() {
                    Some([0, 0, w, h]) => [w, h],
                    Some(_) => {
                        return Err(
                            "Only extents with the origin at zero are currently supported".into(),
                        )
                    }
                    None => [-1, -1],
                };
                if repeat && size.iter().any(|n| *n <= 0) {
                    return Err(
                        "Base height map must have an extent if it is to be repeated".into(),
                    );
                }
                H::Bicubic(base, size, repeat)
            }
            Node::Product => H::Product(child(0)?, child(1)?),
            Node::Sum => H::Binary(|a, b| a + b, child(0)?, child(1)?),
            Node::Difference => H::Binary(|a, b| a - b, child(0)?, child(1)?),
            Node::Maximising => H::Binary(f64::max, child(0)?, child(1)?),
            Node::Minimising => H::Binary(f64::min, child(0)?, child(1)?),
            Node::Noise {
                height,
                scale,
                octaves,
                seed,
            } => {
                if octaves > 10 {
                    return Err("More than 10 octaves not supported".into());
                }
                H::Noise(
                    Box::new(PerlinNoise::new(seed.parse()?)),
                    height,
                    scale,
                    octaves,
                )
            }
        };
        self.0.push(Some(Arc::new(map)));
        Ok(self.0.len() - 1)
    }
}
