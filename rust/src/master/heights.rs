// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter heightMaps used by HeightMapTileFactory.
use super::cubic;
use crate::{
    object_stream::{Handle, Stream},
    perlin::PerlinNoise,
};
use std::f64::consts::{PI, TAU};

pub(super) enum Heights {
    Banded([f32; 2], [f64; 2], bool),
    NinePatch([i32; 2], i32, i32, f64),
    Mandelbrot,
    Shelving(Box<Self>, f64, f64),
    Slope(Box<Self>, f64),
    Displacement(Box<Self>, Box<Self>, Box<Self>),
    Translate(Box<Self>, [i32; 2]),
    Transform(Box<Self>, [[f64; 3]; 2]),
    Bicubic(Box<Self>, [i32; 2], bool),
    Product(Box<Self>, Box<Self>),
    Constant(f64),
    Noise(Box<PerlinNoise>, f64, f64, i32),
    Binary(fn(f64, f64) -> f64, Box<Self>, Box<Self>),
}
impl Heights {
    pub(super) fn from_factory(s: &Stream, factory: Handle, seed: Option<i64>) -> Option<Self> {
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
                    Box::new(Self::Constant(base as f64)),
                    Box::new(Self::Noise(Box::new(noise), range, scale, 1)),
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
            Self::decode(s, key, seed, depth + 1).map(Box::new)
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
                let [sx, sy] =
                    ["scaleX", "scaleY"].map(|k| f64::from(1f32 / s.real(h, k, 1.) as f32));
                let angle = -s.real(h, "rotation", 0.);
                if num("translateOnly") != 0
                    || (transform == Handle::default() && sx == 1. && sy == 1. && angle == 0.)
                {
                    return Some(Self::Translate(child(0)?, offsets));
                }
                // Point2D.Float is transformed by the saved java.awt.geom
                // matrix. Reconstruct it only for streams lacking the matrix.
                let matrix = if s.class_name(transform) == Some("java.awt.geom.AffineTransform") {
                    [["m00", "m01", "m02"], ["m10", "m11", "m12"]]
                        .map(|row| row.map(|field| s.real(transform, field, 0.)))
                } else {
                    let (sin, cos) = angle.sin_cos();
                    let [dx, dy] = offsets.map(|n| f64::from(n.wrapping_neg()));
                    [
                        [sx * cos, -sx * sin, sx * dx],
                        [sy * sin, sy * cos, sy * dy],
                    ]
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
    pub(super) fn range(&self) -> [f64; 2] {
        match self {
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
    pub(super) fn sample_scaled(&self, x: f32, y: f32) -> f64 {
        self.at(x as f64, y as f64, false)
    }
    pub(super) fn sample(&self, x: i32, y: i32) -> f64 {
        self.at(x as f64, y as f64, true)
    }
    // Integer calls pass through combiners unchanged. A transformed coordinate
    // invokes getHeight(float,float), even if its value happens to be integral.
    fn at(&self, x: f64, y: f64, integer: bool) -> f64 {
        let (u, v) = (x as f32, y as f32);
        let eval = |map: &Self| map.at(x, y, integer);
        let point = |map: &Self, a: f32, b: f32| map.at(a as f64, b as f64, false);
        match self {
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
                let [tx, ty] =
                    matrix.map(|[a, b, c]| (a * f64::from(u) + b * f64::from(v) + c) as f32);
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
                    if *repeat {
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
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                let rows = std::array::from_fn(|i| {
                    let row = std::array::from_fn(|j| {
                        let z = point(base, extend(xs[i], *w), extend(ys[j], *h));
                        if (1..=2).contains(&i) && (1..=2).contains(&j) {
                            lo = lo.min(z);
                            hi = hi.max(z);
                        }
                        z
                    });
                    cubic(row, dy)
                });
                cubic(rows, dx).max(lo).min(hi)
            }
            Self::Noise(noise, height, scale, n) => {
                let mut sum = 0.;
                for i in 0..*n {
                    let coord = |v: f64| (v / 65.537f32 as f64 / scale * (1 << i) as f64) as f32;
                    sum += noise.at_2d(coord(x), coord(y)) as f64;
                }
                (sum / *n as f64 + 0.5) * height
            }
        }
    }
}
