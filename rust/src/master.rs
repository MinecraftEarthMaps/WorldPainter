// SPDX-License-Identifier: GPL-3.0-or-later
//! ScalingHelper and FlatteningDimension for WorldPainter's 1:16 master dimension.
mod fancy;
mod theme;
use crate::{
    anvil::Result,
    dimension::Dimension,
    object_stream::Handle,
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

mod heights;
use heights::Heights;

pub(crate) const HEIGHT_MAP_FACTORY: &str = "org.pepsoft.worldpainter.HeightMapTileFactory";

pub(crate) fn factory_theme(s: &crate::object_stream::Stream, factory: Handle) -> Handle {
    if s.int(
        factory,
        "org.pepsoft.worldpainter.HeightMapTileFactory#version",
        0,
    ) < 1
    {
        factory
    } else {
        s.reference(factory, "theme")
    }
}

pub(crate) fn base_height(s: &crate::object_stream::Stream, factory: Handle) -> Option<f64> {
    Heights::from_factory(s, factory, None).map(|map| map.range()[0])
}

pub(crate) struct Master {
    pub source: Dimension,
    layers: BTreeMap<Layer, bool>,
    factory: HeightMapTileFactory,
}

pub(crate) struct HeightMapTileFactory {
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
        selection: Option<&std::collections::HashSet<crate::export::Coordinates>>,
        pending: &mut BTreeSet<String>,
    ) -> Result<()> {
        let source = self
            .expand_selected(&project.dimension, selection)?
            .into_owned();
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
        let factory = HeightMapTileFactory::load(self, project, &source, true, pending)?;
        if factory.height.is_none() {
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
        d.master = Some(Arc::new(Master {
            source,
            layers,
            factory,
        }));
        Ok(())
    }
}

fn cubic([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}
// BicubicHeightMap shifts by half a pixel towards zero. Keep the
// fractional part in world coordinates, including across negative tile seams.
#[derive(Clone, Copy)]
struct Axis {
    scaled: f32,
    taps: [usize; 4],
    delta: f64,
}
impl Axis {
    fn tile(tile: i32) -> [Self; 128] {
        let origin = tile * 8;
        std::array::from_fn(|i| {
            let scaled = (tile * 128 + i as i32) as f32 / 16.;
            let shifted = if scaled == 0. {
                0.
            } else {
                scaled - scaled.signum() / 2.
            };
            let floor = shifted.floor() as i32;
            // getExtHeight takes float arguments even for integer taps.
            let taps = std::array::from_fn(|k| {
                let sample = (floor + k as i32 - 1) as f32 as i32;
                (sample - origin + 2) as usize
            });
            Self {
                scaled,
                taps,
                delta: (shifted - floor as f32) as f64,
            }
        })
    }
}
// Eight master samples per tile plus the bicubic apron on both sides.
struct Grid([[f64; 13]; 13]);
impl Grid {
    fn new(x: i32, y: i32, f: impl Fn(i32, i32) -> f64) -> Self {
        Self(std::array::from_fn(|i| {
            std::array::from_fn(|j| f(x + i as i32 - 2, y + j as i32 - 2))
        }))
    }
    fn sample(&self, x: Axis, y: Axis) -> f64 {
        let at = |i: usize, j: usize| self.0[x.taps[i]][y.taps[j]];
        let corners = [at(1, 1), at(2, 1), at(1, 2), at(2, 2)];
        let low = corners.into_iter().fold(f64::INFINITY, f64::min);
        let high = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let rows = std::array::from_fn(|i| cubic(std::array::from_fn(|j| at(i, j)), y.delta));
        cubic(rows, x.delta).clamp(low, high)
    }
}

impl Master {
    pub fn has_layer(&self, l: Layer) -> bool {
        self.layers.contains_key(&l)
            || self.factory.theme.contains(l)
            || l == FLOOD_WITH_LAVA && self.factory.lava
    }
    pub fn flatten(&self, tx: i32, ty: i32, detail: Option<&Tile>) -> Tile {
        let d = &self.source;
        let (min, max) = d.build_limits();
        let mut t = detail
            .cloned()
            .unwrap_or_else(|| Tile::new(tx, ty, min, max));
        let (x0, y0) = (tx * 8, ty * 8);
        let (xs, ys) = (Axis::tile(tx), Axis::tile(ty));
        let heights = Grid::new(x0, y0, |x, y| {
            if let Some((tile, u, v)) = d.at(x, y) {
                return tile.height(u, v) as f64;
            }
            if let Some(map) = &self.factory.height {
                let value = (map.sample(x, y) as f32).clamp(min as f32, (max - 1) as f32);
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
                // ScalingHelper starts from a fully themed factory tile. Complete
                // this chunk before overlaying saved layers so a later theme
                // sample cannot clear a BIT_PER_CHUNK painted by the overlay.
                for u in cx * 16..cx * 16 + 16 {
                    for v in cy * 16..cy * 16 + 16 {
                        for &l in &old {
                            if l.size != DataSize::BitPerChunk || u % 16 == 0 && v % 16 == 0 {
                                t.clear_layer_at(l, u, v);
                            }
                        }
                        let x = xs[u].scaled;
                        let y = ys[v].scaled;
                        let base = self
                            .factory
                            .height
                            .as_ref()
                            .map_or_else(
                                || d.height_at(x as i32, y as i32),
                                |map| map.sample_scaled(x, y) as f32,
                            )
                            .clamp(min as f32, (max - 1) as f32);
                        self.factory.apply(&mut t, u, v, base, &mut rng);
                    }
                }
                let mut missing = 0;
                for u in cx * 16..cx * 16 + 16 {
                    for v in cy * 16..cy * 16 + 16 {
                        let x = xs[u].scaled;
                        let y = ys[v].scaled;
                        // Java casts scaled coordinates towards zero for discrete samples.
                        let Some((src, i, j)) = d.at(x as i32, y as i32) else {
                            missing += 1;
                            continue;
                        };
                        let (a, b) = (xs[u], ys[v]);
                        let h = heights.sample(a, b) as f32;
                        t.set_height(u, v, h);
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

impl HeightMapTileFactory {
    /// TunnelLayer.updateFloorDimensionTiles calls createTile once for
    /// each absent tile under a painted mask. Existing floor edits win.
    pub(crate) fn complete_floor(
        w: &World2,
        project: &ProjectDimension,
        floor: &mut Dimension,
        parent: &Dimension,
        owners: &BTreeSet<Layer>,
        pending: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut missing = parent
            .tiles()
            .filter(|t| t.layers().any(|l| owners.contains(&l)) && floor.tile(t.x, t.y).is_none())
            .map(|t| (t.x, t.y))
            .peekable();
        if missing.peek().is_none() {
            return Ok(());
        }
        let factory = Self::load(w, project, floor, false, pending)?;
        let map = factory.height.as_ref().ok_or_else(|| {
            let s = &w.stream;
            let factory = s.reference(project.source, "tileFactory");
            format!(
                "cannot create missing floor tiles with factory {:?} and height map {:?}",
                s.class_name(factory),
                s.class_name(s.reference(factory, "heightMap"))
            )
        })?;
        let (min, max) = floor.build_limits();
        let mut rng = crate::random::Random::unseeded();
        // Collect the coordinates before mutating the floor. No complete
        // dimension clone is needed to preserve the original project.
        for (tx, ty) in missing.collect::<Vec<_>>() {
            let tile = floor.ensure_tile(tx, ty);
            for u in 0..crate::tile::SIZE {
                for v in 0..crate::tile::SIZE {
                    let x = tx.wrapping_mul(128).wrapping_add(u as i32);
                    let y = ty.wrapping_mul(128).wrapping_add(v as i32);
                    let height = (map.sample(x, y) as f32).clamp(min as f32, (max - 1) as f32);
                    factory.apply(tile, u, v, height, &mut rng);
                }
            }
        }
        Ok(())
    }

    fn load(
        w: &World2,
        project: &ProjectDimension,
        d: &Dimension,
        scaled: bool,
        pending: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let s = &w.stream;
        let factory = s.reference(project.source, "tileFactory");
        // HeightMapTileFactory.readObject migrates version zero's inline
        // SimpleTheme fields, preferring ranges over the legacy table.
        let theme = factory_theme(s, factory);
        // ScalingHelper constructs a new HeightMapTileFactory, which calls
        // setSeed on the scaled map (including every child) and its theme.
        let seed = s.number(factory, "seed").unwrap_or(0);
        let height = Heights::from_factory(s, factory, scaled.then_some(seed));
        // An unscaled saved factory retains its maps' and theme's own seeds.
        let theme_seed = if scaled {
            seed
        } else {
            s.number(theme, "seed").unwrap_or(seed)
        };
        Ok(Self {
            height,
            lava: s.int(factory, "floodWithLava", 0) != 0,
            theme: theme::Theme::load(w, theme, theme_seed, d, pending)?,
        })
    }

    fn apply(
        &self,
        t: &mut Tile,
        u: usize,
        v: usize,
        height: f32,
        rng: &mut crate::random::Random,
    ) {
        t.set_height(u, v, height);
        if self.lava {
            t.set_value(FLOOD_WITH_LAVA, u, v, 1);
        }
        self.theme.apply(t, u, v, rng);
    }
}
