// SPDX-License-Identifier: GPL-3.0-or-later
//! ScalingHelper and FlatteningDimension for WorldPainter's 1:16 master dimension.
mod theme;
use crate::{
    anvil::Result,
    dimension::Dimension,
    object_stream::{Handle, Stream},
    perlin::PerlinNoise,
    tile::{
        DataSize, Layer, Tile, ANNOTATIONS, BIOME, FLOOD_WITH_LAVA, GARDEN_CATEGORY, NOT_PRESENT,
        READ_ONLY,
    },
    world_io::{ProjectDimension, World2},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

enum Heights {
    Constant(f64),
    Noise(Box<PerlinNoise>, f64, f64, i32),
    Binary(fn(f64, f64) -> f64, Box<Self>, Box<Self>),
}
impl Heights {
    fn load(s: &Stream, h: Handle, depth: u8) -> Option<Self> {
        if depth > 32 {
            return None;
        }
        let name = s.class_name(h)?.rsplit('.').next()?;
        let height = s.real(h, "dHeight", s.real(h, "height", 0.));
        match name {
            "ConstantHeightMap" => Some(Self::Constant(height)),
            "NoiseHeightMap" => {
                let seed = s
                    .number(h, "seed")
                    .unwrap_or(0)
                    .wrapping_add(s.number(h, "seedOffset").unwrap_or(0));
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
                    "ProductHeightMap" => |a, b| a * b,
                    "MaximisingHeightMap" => f64::max,
                    "MinimisingHeightMap" => f64::min,
                    _ => return None,
                };
                let mut children = s.elements(s.reference(h, "children"));
                let a = children
                    .next()
                    .unwrap_or_else(|| s.reference(h, "heightMap1"));
                let b = children
                    .next()
                    .unwrap_or_else(|| s.reference(h, "heightMap2"));
                Some(Self::Binary(
                    op,
                    Box::new(Self::load(s, a, depth + 1)?),
                    Box::new(Self::load(s, b, depth + 1)?),
                ))
            }
        }
    }
    fn sample(&self, x: f64, y: f64) -> f64 {
        match self {
            Self::Constant(h) => *h,
            Self::Binary(op, a, b) => op(a.sample(x, y), b.sample(x, y)),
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

pub(crate) struct Master {
    pub source: Dimension,
    layers: BTreeMap<Layer, bool>,
    height: Option<Heights>,
    lava: bool,
    theme: theme::Theme,
}
impl World2 {
    pub(crate) fn master(&self, dim: i32) -> Option<&ProjectDimension> {
        self.dimensions
            .iter()
            .find(|(a, _)| a.dim == dim && a.role == "MASTER" && !a.invert && a.id == 0)
            .map(|(_, v)| v)
    }
    pub(crate) fn attach_master(
        &self,
        d: &mut Dimension,
        project: &ProjectDimension,
        pending: &mut BTreeSet<String>,
    ) -> Result<()> {
        let source = self.expanded_dimension(&project.dimension)?.into_owned();
        if source.build_limits() != d.build_limits() {
            return Err("master and detail build limits differ".into());
        }
        if source
            .tiles()
            .any(|t| [t.x, t.y].iter().any(|n| !(-1048576..1048576).contains(n)))
        {
            return Err("scaled master tile outside block coordinate range".into());
        }
        let s = &self.stream;
        let factory = s.reference(project.source, "tileFactory");
        let theme = s.reference(factory, "theme");
        let height = Heights::load(s, s.reference(factory, "heightMap"), 0);
        if height.is_none() {
            pending.insert(
                "master edge heights use nearest saved terrain for unsupported tile factory".into(),
            );
        }
        let discrete: BTreeSet<_> = self
            .layers
            .values()
            .filter(|(_, h)| s.int(*h, "discrete", 0) != 0)
            .map(|(l, _)| *l)
            .collect();
        let layers = source
            .tiles()
            .flat_map(|t| t.layers())
            .map(|l| {
                (
                    l,
                    matches!(l, BIOME | ANNOTATIONS | GARDEN_CATEGORY) || discrete.contains(&l),
                )
            })
            .collect();
        let theme = theme::Theme::load(self, theme, &source, pending)?;
        d.master = Some(Arc::new(Master {
            source,
            layers,
            height,
            lava: s.int(factory, "floodWithLava", 0) != 0,
            theme,
        }));
        Ok(())
    }
}

fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}
// A scaled tile spans eight master samples per axis. Include a two-sample
// apron for BicubicHeightMap's half-pixel offset and Catmull-Rom kernel.
struct Grid([[f64; 13]; 13]);
impl Grid {
    fn new(x: i32, y: i32, f: impl Fn(i32, i32) -> f64) -> Self {
        Self(std::array::from_fn(|i| {
            std::array::from_fn(|j| f(x + i as i32 - 2, y + j as i32 - 2))
        }))
    }
    fn sample(&self, x: f32, y: f32) -> f64 {
        let i = x.floor() as usize;
        let j = y.floor() as usize;
        let (dx, dy) = ((x - x.floor()) as f64, (y - y.floor()) as f64);
        let a = &self.0;
        let corners = [a[i][j], a[i + 1][j], a[i][j + 1], a[i + 1][j + 1]];
        let low = corners.into_iter().fold(f64::INFINITY, f64::min);
        let high = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let rows =
            std::array::from_fn(|k| cubic(std::array::from_fn(|l| a[i + k - 1][j + l - 1]), dy));
        cubic(rows, dx).clamp(low, high)
    }
}

impl Master {
    pub fn has_layer(&self, l: Layer) -> bool {
        self.layers.contains_key(&l) || self.theme.contains(l) || l == FLOOD_WITH_LAVA && self.lava
    }
    pub fn flatten(&self, tx: i32, ty: i32, detail: Option<&Tile>) -> Tile {
        let d = &self.source;
        let (min, max) = d.build_limits();
        let mut t = detail
            .cloned()
            .unwrap_or_else(|| Tile::new(tx, ty, min, max));
        let (x0, y0) = (tx * 8, ty * 8);
        let heights = Grid::new(x0, y0, |x, y| {
            if let Some((tile, u, v)) = d.at(x, y) {
                return tile.height(u, v) as f64;
            }
            if let Some(map) = &self.height {
                let value =
                    (map.sample(x as f64, y as f64) as f32).clamp(min as f32, (max - 1) as f32);
                return (min as f32 + ((value - min as f32) * 256.).floor() / 256.) as f64;
            }
            d.height_at(x.clamp(x0, x0 + 7), y.clamp(y0, y0 + 7)) as f64
        });
        let maps: Vec<_> = self
            .layers
            .iter()
            .map(|(&l, &discrete)| {
                let grid = (!discrete).then(|| Grid::new(x0, y0, |x, y| d.value(l, x, y) as f64));
                (l, grid)
            })
            .collect();
        let mut rng = crate::random::Random::unseeded();
        let old = t.layers().collect::<Vec<_>>();
        for cx in 0..8 {
            for cy in 0..8 {
                if let Some(original) = detail {
                    if original.bit(READ_ONLY, cx * 16, cy * 16)
                        || !original.bit(NOT_PRESENT, cx * 16, cy * 16)
                    {
                        continue;
                    }
                }
                let mut missing = 0;
                for u in cx * 16..cx * 16 + 16 {
                    for v in cy * 16..cy * 16 + 16 {
                        for &l in &old {
                            if l.size != DataSize::BitPerChunk || u % 16 == 0 && v % 16 == 0 {
                                t.clear_layer_at(l, u, v);
                            }
                        }
                        let x = (tx * 128 + u as i32) as f32 / 16.;
                        let y = (ty * 128 + v as i32) as f32 / 16.;
                        let local = |v: f32, origin: i32| {
                            let offset = if v == 0. { 0. } else { v.signum() * 0.5 };
                            (v - offset - origin as f32 + 2.).clamp(1., 10.)
                        };
                        let (a, b) = (local(x, x0), local(y, y0));
                        let h = heights.sample(a, b) as f32;
                        t.set_height(u, v, h);
                        if self.lava {
                            t.set_value(FLOOD_WITH_LAVA, u, v, 1);
                        }
                        // Java casts scaled coordinates towards zero for discrete samples.
                        let src = d.at(x as i32, y as i32);
                        let base = self.height.as_ref().map_or(h, |map| {
                            (map.sample(x as f64, y as f64) as f32)
                                .clamp(min as f32, (max - 1) as f32)
                        });
                        self.theme
                            .apply(&mut t, u, v, base, src.is_none(), &mut rng);
                        let Some((src, i, j)) = src else {
                            missing += 1;
                            continue;
                        };
                        t.set_water_level(u, v, src.water_level(i, j));
                        t.set_terrain(u, v, src.terrain(i, j));
                        for (l, grid) in &maps {
                            let value = if let Some(grid) = grid {
                                (grid.sample(a, b) + 0.5).floor() as u8
                            } else {
                                src.value(*l, i, j)
                            };
                            if value != l.default {
                                t.set_value(*l, u, v, value);
                            }
                        }
                    }
                }
                if missing == 256 {
                    t.set_value(NOT_PRESENT, cx * 16, cy * 16, 1);
                }
            }
        }
        t
    }
}
