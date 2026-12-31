// SPDX-License-Identifier: GPL-3.0-or-later
//! Compile JavaScript height-map nodes into the same native operations
//! used by HeightMapTileFactory. Children share rasters and noise tables.
use super::bitmap::Bitmap;
use std::sync::Arc;
use worldpainter::world_io::script_heights::HeightNode as Node;
use worldpainter::{anvil::Result, perlin::PerlinNoise, HeightRaster, Heights};

struct View {
    bitmap: Arc<Bitmap>,
    channel: usize,
    repeat: bool,
    range: std::sync::OnceLock<[f64; 2]>,
}
impl View {
    fn coords(&self, x: i32, y: i32) -> (i32, i32) {
        if self.repeat {
            (
                x.rem_euclid(self.bitmap.width as i32),
                y.rem_euclid(self.bitmap.height as i32),
            )
        } else {
            (x, y)
        }
    }
}
impl HeightRaster for View {
    fn dimensions(&self) -> Option<[i32; 2]> {
        (!self.repeat).then_some([self.bitmap.width as i32, self.bitmap.height as i32])
    }
    fn sample(&self, x: i32, y: i32) -> f64 {
        let (x, y) = self.coords(x, y);
        self.bitmap.band(x, y, self.channel)
    }
    fn byte_grid(&self) -> Option<(&[u8], usize)> {
        if self.repeat || self.channel != 0 {
            return None;
        }
        self.bitmap.byte_grid()
    }
    fn map_column(&self, x: i32, y: i32, table: &[i32], out: &mut [i32]) -> bool {
        let (x, y) = self.coords(x, y);
        // Runs crossing a repeat seam fall back to per-pixel wrapping.
        self.bitmap.map_column(x, y, self.channel, table, out)
    }
    fn range(&self) -> [f64; 2] {
        *self.range.get_or_init(|| self.bitmap.range(self.channel))
    }
    fn colour(&self, x: i32, y: i32) -> Result<u32> {
        let (x, y) = self.coords(x, y);
        self.bitmap.colour(x, y)
    }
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
            Node::Bitmap {
                index,
                channel,
                repeat,
            } => {
                let bitmap = images
                    .get(index)
                    .and_then(Option::as_ref)
                    .ok_or("missing bitmap")?
                    .clone();
                if channel >= bitmap.stride {
                    return Err("Invalid height map channel".into());
                }
                H::Raster(Arc::new(View {
                    bitmap,
                    channel,
                    repeat,
                    range: Default::default(),
                }))
            }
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
        Ok(self.store(map))
    }
    pub fn store(&mut self, map: Heights) -> usize {
        self.0.push(Some(Arc::new(map)));
        self.0.len() - 1
    }
}

// Retain an immutable sampler in each QuickJS function. Avoid a JSON
// dispatch and a variable-length allocation on every coordinate lookup.
pub fn install_readers(
    globals: &rquickjs::Object<'_>,
    host: std::rc::Rc<std::cell::RefCell<super::host::Host>>,
) -> rquickjs::Result<()> {
    use rquickjs::function::{Func, Opt};
    // Scripted imports must sample and apply each column before the next
    // callback. Keep the level mapping and edge noise outside the host borrow.
    globals.set(
        "__importHeightReader",
        Func::from(
            |limits: Vec<i32>,
             image: Vec<f64>,
             levels: Vec<i32>,
             water: i32,
             scaled: bool,
             seed: String| {
                let mapping = worldpainter::world_io::import::HeightMapping::new(
                    limits.try_into().ok()?,
                    image.try_into().ok()?,
                    levels.try_into().ok()?,
                    water,
                    scaled,
                    seed.parse().ok()?,
                );
                Some(Func::from(
                    move |x: i32, y: i32, level: Option<f64>| match level {
                        Some(value) => mapping.height(value),
                        None => mapping.edge(x, y),
                    },
                ))
            },
        ),
    )?;
    globals.set(
        "__scriptBicubic",
        Func::from(
            |x: f32, y: f32, w: i32, h: i32, repeat: bool, read: rquickjs::Function| {
                Heights::try_bicubic(x, y, [w, h], repeat, |u, v| read.call::<_, f64>((u, v)))
            },
        ),
    )?;
    fn reader(sample: impl Fn(&[f64]) -> f64 + 'static) -> impl Fn(f64, Opt<f64>, Opt<f64>) -> f64 {
        move |x, y, z| {
            let n = if z.0.is_some() {
                3
            } else if y.0.is_some() {
                2
            } else {
                1
            };
            sample(&[x, y.0.unwrap_or_default(), z.0.unwrap_or_default()][..n])
        }
    }
    globals.set(
        "__perlin",
        Func::from(|seed: String, raw: bool| {
            let noise = PerlinNoise::new(seed.parse().ok()?);
            Some(Func::from(reader(move |v| {
                f64::from(if raw {
                    noise.sample_result(v)
                } else {
                    noise.get_perlin_noise(v)
                })
            })))
        }),
    )?;
    globals.set(
        "__promillage",
        Func::from(worldpainter::perlin::level_for_promillage),
    )?;
    globals.set(
        "__noiseReader",
        Func::from(move |id: usize| {
            let map = host.borrow().height_maps.get(id).ok()?.clone();
            Some(Func::from(reader(move |v| map.noise_value(v))))
        }),
    )
}
