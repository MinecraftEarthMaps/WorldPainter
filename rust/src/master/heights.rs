// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter heightMaps used by HeightMapTileFactory.
use super::cubic;
use crate::{
    object_stream::{Handle, Stream},
    perlin::PerlinNoise,
};
use std::f64::consts::{PI, TAU};

use std::sync::Arc;

pub trait HeightRaster: Send + Sync {
    fn dimensions(&self) -> Option<[i32; 2]>;
    fn extent(&self) -> Option<[i32; 4]> {
        self.dimensions().map(|[w, h]| [0, 0, w, h])
    }
    fn sample_scaled(&self, x: f32, y: f32) -> f64 {
        self.sample(x as i32, y as i32)
    }
    fn sample(&self, x: i32, y: i32) -> f64;
    /// Finite, single-band integer samples in row-major order, starting at
    /// (0, 0). The second value is the width in bytes. No wrapping or scaling.
    fn byte_grid(&self) -> Option<(&[u8], usize)> {
        None
    }
    /// Optional bulk read for MappingOp. Return false to use scalar sampling.
    /// Outputs are destination levels, with -1 for unmapped input samples.
    fn map_column(&self, _x: i32, _y: i32, _table: &[i32], _out: &mut [i32]) -> bool {
        false
    }
    fn colour(&self, x: i32, y: i32) -> crate::anvil::Result<u32>;
    fn range(&self) -> [f64; 2];
}
#[derive(Clone)]
pub enum Heights {
    Raster(Arc<dyn HeightRaster>),
    Banded([f32; 2], [f64; 2], bool),
    NinePatch([i32; 2], i32, i32, f64),
    Mandelbrot,
    Shelving(Arc<Self>, f64, f64),
    Slope(Arc<Self>, f64),
    Displacement(Arc<Self>, Arc<Self>, Arc<Self>),
    Translate(Arc<Self>, [i32; 2]),
    Transform(Arc<Self>, [[f64; 3]; 2]),
    Bicubic(Arc<Self>, [i32; 2], bool),
    Product(Arc<Self>, Arc<Self>),
    Constant(f64),
    Noise(Box<PerlinNoise>, f64, f64, i32),
    Binary(fn(f64, f64) -> f64, Arc<Self>, Arc<Self>),
}
impl Heights {
    pub(crate) fn from_factory(s: &Stream, factory: Handle, seed: Option<i64>) -> Option<Self> {
        if let Some(live) = s.raster_factories.get(&factory) {
            return Some(live.as_ref().clone());
        }
        let map = s.reference(factory, "heightMap");
        if map != Handle::default() {
            return Self::load(s, map, |_| seed);
        }
        // The original flat and noise factories predate the heightMap field.
        match s.class_name(factory)? {
            "org.pepsoft.worldpainter.FlatTileFactory" => {
                Some(Self::Constant(s.int(factory, "height", 0) as f64))
            }
            "org.pepsoft.worldpainter.NoiseTileFactory" => {
                let mut base = s.int(factory, "baseHeight", 0);
                let mut range = s.real(factory, "range", 0.);
                let mut scale = s.real(factory, "scale", 0.);
                if range == 0. {
                    base = base.wrapping_add(1);
                    range = 20.;
                    scale = 1.;
                }
                // NoiseTileFactory.readObject constructs a fresh one-octave
                // NoiseHeightMap with an unsaved random seed offset.
                let offset = crate::random::Random::unseeded().next_long();
                let noise = PerlinNoise::new(seed.unwrap_or(0).wrapping_add(offset));
                Some(Self::Binary(
                    |a, b| a + b,
                    Arc::new(Self::Constant(base as f64)),
                    Arc::new(Self::Noise(Box::new(noise), range, scale, 1)),
                ))
            }
            _ => None,
        }
    }

    pub(super) fn load(
        s: &Stream,
        h: Handle,
        seed: impl Fn(Handle) -> Option<i64>,
    ) -> Option<Self> {
        Self::decode(s, h, &seed, 0)
    }
    fn decode(
        s: &Stream,
        h: Handle,
        seed: &dyn Fn(Handle) -> Option<i64>,
        depth: u8,
    ) -> Option<Self> {
        if depth > 32 {
            return None;
        }
        let name = s.class_name(h)?.rsplit('.').next()?;
        // ConstantHeightMap and NoiseHeightMap migrate their float field
        // in readObject. NinePatchHeightMap always uses height directly.
        let height = if matches!(name, "ConstantHeightMap" | "NoiseHeightMap")
            && s.int(h, "version", 0) != 0
        {
            s.real(h, "dHeight", 0.)
        } else {
            s.real(h, "height", 0.)
        };
        // SumHeightMap.readResolve replaces the entire node when it finds
        // the legacy pair, even if DelegatingHeightMap also has children.
        let legacy_sum =
            name == "SumHeightMap" && s.reference(h, "heightMap1") != Handle::default();
        let child = |i| {
            let legacy = || s.reference(h, ["heightMap1", "heightMap2", "heightMap3"][i]);
            let key = if legacy_sum {
                legacy()
            } else {
                s.elements(s.reference(h, "children"))
                    .nth(i)
                    .unwrap_or_else(legacy)
            };
            Self::decode(s, key, seed, depth + 1).map(Arc::new)
        };
        let num = |key| s.int(h, key, 0);
        match name {
            "BandedHeightMap" => Some(Self::Banded(
                [num("segment1Length") as f32, num("segment2Length") as f32],
                [
                    s.real(h, "segment1EndHeight", 0.),
                    s.real(h, "segment2EndHeight", 0.),
                ],
                num("smooth") != 0,
            )),
            "NinePatchHeightMap" => Some(Self::NinePatch(
                [num("innerSizeX"), num("innerSizeY")],
                num("borderSize"),
                num("coastSize"),
                height,
            )),
            "MandelbrotHeightMap" => Some(Self::Mandelbrot),
            "ShelvingHeightMap" => Some(Self::Shelving(
                child(0)?,
                num("shelveHeight") as f64,
                num("shelveStrength") as f64,
            )),
            "SlopeHeightMap" => Some(Self::Slope(child(0)?, s.real(h, "verticalScaling", 1.))),
            "DisplacementHeightMap" => Some(Self::Displacement(child(0)?, child(1)?, child(2)?)),
            "TransformingHeightMap" => {
                let offsets = [num("offsetX"), num("offsetY")];
                let transform = s.reference(h, "transform");
                let scale = ["scaleX", "scaleY"].map(|k| s.real(h, k, 1.) as f32);
                let angle = s.real(h, "rotation", 0.) as f32;
                if num("translateOnly") != 0
                    || (transform == Handle::default() && scale == [1.; 2] && angle == 0.)
                {
                    return Some(Self::Translate(child(0)?, offsets));
                }
                // Point2D.Float is transformed by the saved java.awt.geom
                // matrix. Reconstruct it only for streams lacking the matrix.
                let matrix = if s.class_name(transform) == Some("java.awt.geom.AffineTransform") {
                    [["m00", "m01", "m02"], ["m10", "m11", "m12"]]
                        .map(|row| row.map(|field| s.real(transform, field, 0.)))
                } else {
                    Self::transform_matrix(scale, offsets, angle)
                };
                Some(Self::Transform(child(0)?, matrix))
            }
            "BicubicHeightMap" => {
                let size = [num("width"), num("height")];
                let repeat = num("repeat") != 0;
                if repeat && size.iter().any(|&n| n <= 0) {
                    return None;
                }
                Some(Self::Bicubic(child(0)?, size, repeat))
            }
            "ProductHeightMap" => Some(Self::Product(child(0)?, child(1)?)),
            "ConstantHeightMap" => Some(Self::Constant(height)),
            "NoiseHeightMap" => {
                // NoiseHeightMap.setSeed only updates the embedded generator
                // if the requested seed differs from AbstractHeightMap.seed.
                let saved = s.number(h, "seed").unwrap_or(0);
                let offset = s.number(h, "seedOffset").unwrap_or(0);
                let seed = match seed(h) {
                    Some(next) if next != saved => next.wrapping_add(offset),
                    _ => s
                        .number(s.reference(h, "perlinNoise"), "seed")
                        .unwrap_or_else(|| saved.wrapping_add(offset)),
                };
                Some(Self::Noise(
                    Box::new(PerlinNoise::new(seed)),
                    height,
                    s.real(h, "scale", 1.),
                    s.int(h, "octaves", 1).clamp(1, 10),
                ))
            }
            _ => {
                let op: fn(f64, f64) -> f64 = match name {
                    "SumHeightMap" => |a, b| a + b,
                    "DifferenceHeightMap" => |a, b| a - b,
                    "MaximisingHeightMap" => f64::max,
                    "MinimisingHeightMap" => f64::min,
                    _ => return None,
                };
                Some(Self::Binary(op, child(0)?, child(1)?))
            }
        }
    }
    // AbstractHeightMap.getBaseHeight returns getRange()[0]. WorldPainter
    // combines corresponding endpoints, even for difference and product.
    pub fn range(&self) -> [f64; 2] {
        match self {
            Self::Raster(b) => b.range(),
            Self::Constant(h) => [*h; 2],
            Self::Noise(_, h, ..) | Self::NinePatch(_, _, _, h) => [0., *h],
            Self::Mandelbrot => [0., 255.],
            Self::Slope(..) => [0., 90.],
            Self::Banded(..) => [0., 1.],
            Self::Translate(base, ..)
            | Self::Transform(base, ..)
            | Self::Bicubic(base, ..)
            | Self::Displacement(base, ..) => base.range(),
            Self::Shelving(base, period, strength) => {
                // ShelvingHeightMap returns just its transformed upper bound.
                let h = base.range()[1];
                [h - (h * TAU / period).sin() * strength; 2]
            }
            Self::Product(a, b) | Self::Binary(_, a, b) => {
                let x = a.range();
                let y = b.range();
                std::array::from_fn(|i| {
                    if let Self::Binary(op, ..) = self {
                        op(x[i], y[i])
                    } else {
                        x[i] * y[i]
                    }
                })
            }
        }
    }
    pub fn sample_scaled(&self, x: f32, y: f32) -> f64 {
        self.at(x as f64, y as f64, false)
    }
    pub fn sample(&self, x: i32, y: i32) -> f64 {
        self.at(x as f64, y as f64, true)
    }
    // Integer calls pass through combiners unchanged. A transformed coordinate
    // invokes getHeight(float,float), even if its value happens to be integral.
    fn at(&self, x: f64, y: f64, integer: bool) -> f64 {
        let (u, v) = (x as f32, y as f32);
        let eval = |map: &Self| map.at(x, y, integer);
        let point = |map: &Self, a: f32, b: f32| map.at(a as f64, b as f64, false);
        match self {
            Self::Raster(b) if !integer => b.sample_scaled(x as f32, y as f32),
            Self::Raster(b) => b.sample(x as i32, y as i32),
            Self::Constant(h) => *h,
            Self::Binary(op, a, b) => op(eval(a), eval(b)),
            Self::Product(a, b) => {
                let z = eval(a);
                if z == 0. {
                    0.
                } else {
                    z * eval(b)
                }
            }
            Self::Mandelbrot => {
                let (mut a, mut b) = (0f32, 0f32);
                let mut i = 0;
                while a * a + b * b < 4. && i < 255 {
                    (a, b) = (a * a - b * b + u, 2. * a * b + v);
                    i += 1;
                }
                i as f64
            }
            Self::Banded([l, r], [a, b], smooth) => {
                let d = u.rem_euclid(l + r);
                let (p, len, start, end) = if d < *l {
                    (d, *l, *b, *a)
                } else {
                    (d - l, *r, *a, *b)
                };
                let factor = if *smooth {
                    0.5 - (p as f64 * PI / len as f64).cos() / 2.
                } else {
                    (p / len) as f64
                };
                start + factor * (end - start)
            }
            Self::NinePatch(inner, border, coast, h) => {
                // NinePatchHeightMap adds the widths as integers before
                // converting to float. Only the corners use radial distance.
                let [x, y] = [u.abs(), v.abs()];
                let [ix, iy] = inner.map(|n| n as f32);
                let edge = inner.map(|n| n.wrapping_add(*border));
                let [ex, ey] = edge.map(|n| n as f32);
                let [cx, cy] = edge.map(|n| n.wrapping_add(*coast) as f32);
                if x >= cx || y >= cy {
                    return 0.;
                }
                let distance = if x < ix {
                    if y < ey {
                        return *h;
                    }
                    y - ey
                } else if y < iy {
                    if x < ex {
                        return *h;
                    }
                    x - ex
                } else {
                    let (dx, dy) = (x - ix, y - iy);
                    let radius = (dx * dx + dy * dy).sqrt();
                    if radius < *border as f32 {
                        return *h;
                    }
                    radius - *border as f32
                };
                if distance < *coast as f32 {
                    let half = *h / 2.;
                    ((distance / *coast as f32) as f64 * PI).cos() * half + half
                } else {
                    0.
                }
            }
            Self::Shelving(base, period, strength) => {
                let z = point(base, u, v);
                z - (z * TAU / period).sin() * strength
            }
            Self::Displacement(base, angle, distance) => {
                let a = point(angle, u, v);
                let r = point(distance, u, v);
                point(
                    base,
                    (u as f64 + a.sin() * r) as f32,
                    (v as f64 + a.cos() * r) as f32,
                )
            }
            Self::Slope(base, scale) => {
                let gradient = |dx: f32, dy: f32| {
                    let z1 = point(base, u + dx, v + dy) / scale;
                    let z2 = point(base, u - dx, v - dy) / scale;
                    (z1 - z2).abs()
                        / if dx == 0. || dy == 0. {
                            2.
                        } else {
                            8f64.sqrt()
                        }
                };
                gradient(1., 0.)
                    .max(gradient(1., 1.))
                    .max(gradient(0., 1.))
                    .max(gradient(-1., 1.))
                    .tan()
                    .to_degrees()
            }
            Self::Translate(base, [ox, oy]) => {
                if integer {
                    base.sample((x as i32).wrapping_sub(*ox), (y as i32).wrapping_sub(*oy))
                } else {
                    point(base, u - *ox as f32, v - *oy as f32)
                }
            }
            Self::Transform(base, matrix) => {
                let [tx, ty] = Self::transform_point(matrix, u, v);
                point(base, tx, ty)
            }
            Self::Bicubic(base, [w, h], repeat) => {
                if integer {
                    return if *repeat {
                        base.sample((x as i32).rem_euclid(*w), (y as i32).rem_euclid(*h))
                    } else {
                        base.sample(x as i32, y as i32)
                    };
                }
                bicubic(u, v, [*w, *h], *repeat, |x, y| point(base, x, y))
            }
            Self::Noise(..) => self.noise_value(&[x, y]),
        }
    }
}

pub(crate) fn bicubic(
    u: f32,
    v: f32,
    [w, h]: [i32; 2],
    repeat: bool,
    sample: impl Fn(f32, f32) -> f64,
) -> f64 {
    bicubic_grid(u, v, [w, h], repeat, sample).interpolate(|z| *z)
}

/// ScalingHelper interpolates all continuous fields at the same locations.
/// Keep their source cells together to resolve each tile only once per tap.
pub(crate) struct BicubicGrid<T> {
    samples: [[T; 4]; 4],
    dx: f64,
    dy: f64,
}
pub(crate) fn bicubic_grid<T>(
    u: f32,
    v: f32,
    [w, h]: [i32; 2],
    repeat: bool,
    sample: impl Fn(f32, f32) -> T,
) -> BicubicGrid<T> {
    let shift = |a: f32| if a == 0. { a } else { a - a.signum() / 2. };
    // BicubicHeightMap adds offsets to an int floor before
    // getExtHeight converts each tap to float. Above 2^24 the
    // conversion order changes which adjacent pixels are read.
    let axis = |v: f32| {
        let shifted = shift(v);
        let floor = shifted.floor() as i32;
        let taps = [-1, 0, 1, 2].map(|i| floor.wrapping_add(i) as f32);
        (taps, f64::from(shifted - floor as f32))
    };
    let (xs, dx) = axis(u);
    let (ys, dy) = axis(v);
    let extend = |n: f32, size: i32| {
        if repeat {
            n.rem_euclid(size as f32)
        } else if size > 0 {
            if n >= size as f32 {
                size as f32 - 1.
            } else {
                n.max(0.)
            }
        } else {
            n
        }
    };
    let samples = xs.map(|x| ys.map(|y| sample(extend(x, w), extend(y, h))));
    BicubicGrid { samples, dx, dy }
}
impl<T> BicubicGrid<T> {
    pub(crate) fn interpolate(&self, value: impl Fn(&T) -> f64) -> f64 {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let rows = std::array::from_fn(|i| {
            let row = std::array::from_fn(|j| {
                let z = value(&self.samples[i][j]);
                if (1..=2).contains(&i) && (1..=2).contains(&j) {
                    lo = lo.min(z);
                    hi = hi.max(z);
                }
                z
            });
            cubic(row, self.dy)
        });
        cubic(rows, self.dx).max(lo).min(hi)
    }
}

impl Heights {
    pub fn noise_value(&self, coords: &[f64]) -> f64 {
        let Self::Noise(noise, height, scale, n) = self else {
            return f64::NAN;
        };
        noise.height_value(coords, *height, *scale, *n)
    }
    pub fn transformed(base: Arc<Self>, scale: [f32; 2], offsets: [i32; 2], rotation: f32) -> Self {
        if scale == [1.; 2] && rotation == 0. {
            return Self::Translate(base, offsets);
        }
        Self::Transform(base, Self::transform_matrix(scale, offsets, rotation))
    }

    /// Unlike raster reads, script callbacks may observe tap order or throw.
    /// BicubicHeightMap reads the four central samples before the outer ring.
    pub fn try_bicubic<E>(
        x: f32,
        y: f32,
        size: [i32; 2],
        repeat: bool,
        mut read: impl FnMut(f32, f32) -> Result<f64, E>,
    ) -> Result<f64, E> {
        let grid = bicubic_grid(x, y, size, repeat, |u, v| (u, v));
        let mut values = BicubicGrid {
            samples: [[0.; 4]; 4],
            dx: grid.dx,
            dy: grid.dy,
        };
        for (i, j) in [
            (1, 1),
            (1, 2),
            (2, 1),
            (2, 2),
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 0),
            (1, 3),
            (2, 0),
            (2, 3),
            (3, 0),
            (3, 1),
            (3, 2),
            (3, 3),
        ] {
            let (u, v) = grid.samples[i][j];
            values.samples[i][j] = read(u, v)?;
        }
        Ok(values.interpolate(|z| *z))
    }

    pub fn transform_point(matrix: &[[f64; 3]; 2], u: f32, v: f32) -> [f32; 2] {
        matrix.map(|[a, b, c]| (a * f64::from(u) + b * f64::from(v) + c) as f32)
    }

    pub fn transform_matrix(scale: [f32; 2], offsets: [i32; 2], rotation: f32) -> [[f64; 3]; 2] {
        let [sx, sy] = scale.map(|n| f64::from(1f32 / n));
        let [dx, dy] = offsets.map(|n| f64::from(n.wrapping_neg()));
        // AffineTransform skips rotate and translate entirely when absent.
        // In particular, a zero scale must not introduce NaN cross terms.
        let [tx, ty] = if offsets == [0, 0] {
            [0., 0.]
        } else {
            [sx * dx, sy * dy]
        };
        if rotation == 0. {
            return [[sx, 0., tx], [0., sy, ty]];
        }
        let (sin, cos) = (-f64::from(rotation)).sin_cos();
        [[sx * cos, -sx * sin, tx], [sy * sin, sy * cos, ty]]
    }
    pub fn colour(&self, x: i32, y: i32) -> crate::anvil::Result<u32> {
        match self {
            Self::Raster(b) => b.colour(x, y),
            Self::Translate(base, [a, b]) => base.colour(x.wrapping_sub(*a), y.wrapping_sub(*b)),
            Self::Transform(base, m) => {
                let [u, v] = Self::transform_point(m, x as f32, y as f32)
                    .map(|n| (f64::from(n) + 0.5).floor() as i32);
                base.colour(u, v)
            }
            Self::Displacement(base, angle, distance) => {
                let a = angle.sample(x, y);
                let d = distance.sample(x, y);
                let axis = |n: i32, f: f64| (f64::from(n) + f * d + 0.5).floor() as i64 as i32;
                base.colour(axis(x, a.sin()), axis(y, a.cos()))
            }
            _ => Ok((self.sample(x, y).round().clamp(0., 255.) as u32) * 0x010101),
        }
    }

    /// WorldPainter's finite extent, or None for a map defined everywhere.
    pub fn extent(&self) -> Option<[i32; 4]> {
        match self {
            Self::Raster(b) => b.extent(),
            Self::Slope(base, _) | Self::Displacement(base, ..) => base.extent(),
            Self::Bicubic(_, [w, h], _) if *w >= 0 => Some([0, 0, *w, *h]),
            Self::Binary(_, a, b) | Self::Product(a, b) => match (a.extent(), b.extent()) {
                (None, v) | (v, None) => v,
                (Some([x, y, w, h]), Some([u, v, r, s])) => {
                    let union = |x: i32, w: i32, u: i32, r: i32| {
                        ((x as i64 + w as i64).max(u as i64 + r as i64) - x.min(u) as i64)
                            .min(i32::MAX as i64) as i32
                    };
                    Some([x.min(u), y.min(v), union(x, w, u, r), union(y, h, v, s)])
                }
            },
            Self::Translate(base, [a, b]) => {
                let [x, y, w, h] = base.extent()?;
                Some([x.wrapping_add(*a), y.wrapping_add(*b), w, h])
            }
            Self::Transform(base, matrix) => Some(Self::transform_extent(matrix, base.extent()?)),
            _ => None,
        }
    }

    pub fn transform_extent([[a, b, c], [d, e, f]]: &[[f64; 3]; 2], extent: [i32; 4]) -> [i32; 4] {
        let [x, y, w, h] = extent.map(f64::from);
        let det = a * e - b * d;
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for (u, v) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
            let (u, v) = (u - c, v - f);
            let p = if *b == 0. && *d == 0. {
                [u / a, v / e]
            } else {
                [(u * e - v * b) / det, (v * a - u * d) / det]
            };
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        [
            min[0] as i32,
            min[1] as i32,
            (max[0] - min[0]).ceil() as i32,
            (max[1] - min[1]).ceil() as i32,
        ]
    }
}
