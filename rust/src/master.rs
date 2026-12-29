// SPDX-License-Identifier: GPL-3.0-or-later
//! ScalingHelper and FlatteningDimension for WorldPainter's 1:16 master dimension.
pub(crate) mod fancy;
pub(crate) mod theme;
use crate::{
    anvil::Result,
    dimension::Dimension,
    object_stream::Handle,
    perlin::PerlinNoise,
    tile::{
        DataSize, Layer, Tile, ANNOTATIONS, BIOME, FLOOD_WITH_LAVA, GARDEN_CATEGORY, NOT_PRESENT,
    },
    world_io::{ProjectDimension, World2},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, OnceLock},
};

pub(crate) mod heights;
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
    source: Dimension,
    fringe: BTreeSet<(i32, i32)>,
    layers: BTreeMap<Layer, bool>,
    factory: HeightMapTileFactory,
    tiles: Mutex<VecDeque<CachedTile>>,
}

// RODelegatingDimension caches tiles through soft references. Bound the
// retained set here while letting active region views own their tiles.
struct CachedTile {
    coords: (i32, i32),
    detail: Option<Arc<Tile>>,
    result: Arc<OnceLock<Arc<Tile>>>,
}
impl CachedTile {
    fn matches(&self, coords: (i32, i32), detail: Option<&Arc<Tile>>) -> bool {
        self.coords == coords
            && match (&self.detail, detail) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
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
        selection: Option<&crate::export::TileSelection>,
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
        // AbstractWorldExporter constructs ScaledDimension before calling
        // setupDimensionForExport. ScalingHelper snapshots the original layer
        // keys, but reads the live tiles after CombinedLayer.apply.
        let layers = project
            .dimension
            .tiles()
            .flat_map(|t| t.layers())
            .map(|l| {
                (
                    l,
                    matches!(l, BIOME | ANNOTATIONS | GARDEN_CATEGORY) || discrete.contains(&l),
                )
            })
            .collect();
        // ScalingHelper rounds the last block through a float. At large
        // coordinates this can include the first tile of the next square.
        // Only store that extra fringe, keeping ordinary 16x16 spans implicit.
        let mut fringe = BTreeSet::new();
        let last = |n: i32| (((n * 128 + 127) as f32 * 16.) as i32) >> 7;
        for tile in source.tiles() {
            let (x, y) = (tile.x * 16, tile.y * 16);
            let (x1, y1) = (last(tile.x), last(tile.y));
            if x1 >= x + 16 {
                fringe.extend((y..=y1).map(|ty| (x1, ty)));
            }
            if y1 >= y + 16 {
                fringe.extend((x..=x1).map(|tx| (tx, y1)));
            }
        }
        fringe.retain(|&(x, y)| source.tile(x >> 4, y >> 4).is_none());
        d.master = Some(Arc::new(Master {
            source,
            fringe,
            layers,
            factory,
            tiles: Mutex::default(),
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
    fn tile(tile: i32) -> ([Self; 128], Vec<i32>) {
        // The float conversion can collapse adjacent taps or round beyond
        // the usual two-block apron. Index the actual sampled coordinates.
        let mut samples = Vec::with_capacity(13);
        let axis = std::array::from_fn(|i| {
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
                samples
                    .iter()
                    .position(|&n| n == sample)
                    .unwrap_or_else(|| {
                        samples.push(sample);
                        samples.len() - 1
                    })
            });
            Self {
                scaled,
                taps,
                delta: (shifted - floor as f32) as f64,
            }
        });
        (axis, samples)
    }
}
struct Grid {
    values: Vec<f64>,
    stride: usize,
}
impl Grid {
    fn new(xs: &[i32], ys: &[i32], f: impl Fn(i32, i32) -> f64) -> Self {
        let mut values = Vec::with_capacity(xs.len() * ys.len());
        for &x in xs {
            values.extend(ys.iter().map(|&y| f(x, y)));
        }
        Self {
            values,
            stride: ys.len(),
        }
    }
    fn sample(&self, x: Axis, y: Axis) -> f64 {
        let at = |i: usize, j: usize| self.values[x.taps[i] * self.stride + y.taps[j]];
        let corners = [at(1, 1), at(2, 1), at(1, 2), at(2, 2)];
        let low = corners.into_iter().fold(f64::INFINITY, f64::min);
        let high = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let rows = std::array::from_fn(|i| cubic(std::array::from_fn(|j| at(i, j)), y.delta));
        cubic(rows, x.delta).clamp(low, high)
    }
}

impl Master {
    pub fn present(&self, x: i32, y: i32) -> bool {
        self.source.tile(x >> 4, y >> 4).is_some() || self.fringe.contains(&(x, y))
    }
    pub fn coords(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.source
            .tiles()
            .flat_map(|t| {
                (0..16).flat_map(move |x| (0..16).map(move |y| (t.x * 16 + x, t.y * 16 + y)))
            })
            .chain(self.fringe.iter().copied())
    }
    pub fn has_layer(&self, l: Layer) -> bool {
        self.layers.contains_key(&l)
            || self.factory.theme.contains(l)
            || l == FLOOD_WITH_LAVA && self.factory.lava
    }
    pub fn flatten(&self, tx: i32, ty: i32, detail: Option<&Arc<Tile>>) -> Arc<Tile> {
        let coords = (tx, ty);
        let result = {
            let mut cache = self.tiles.lock().unwrap();
            let entry = if let Some(index) = cache.iter().position(|e| e.matches(coords, detail)) {
                cache.remove(index).unwrap()
            } else {
                // One region view covers up to 10 x 10 tiles including margins.
                if cache.len() >= 128 {
                    cache.pop_front();
                }
                CachedTile {
                    coords,
                    detail: detail.cloned(),
                    result: Arc::default(),
                }
            };
            let result = Arc::clone(&entry.result);
            cache.push_back(entry);
            result
        };
        // Only contenders for this tile wait while it is being generated.
        Arc::clone(result.get_or_init(|| self.build_tile(tx, ty, detail)))
    }

    fn build_tile(&self, tx: i32, ty: i32, detail: Option<&Arc<Tile>>) -> Arc<Tile> {
        let d = &self.source;
        let (min, max) = d.build_limits();
        let mut t = Tile::new(tx, ty, min, max);
        let (x0, y0) = (tx * 8, ty * 8);
        let (xs, x_samples) = Axis::tile(tx);
        let (ys, y_samples) = Axis::tile(ty);
        let heights = Grid::new(&x_samples, &y_samples, |x, y| {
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
                let grid = (!discrete)
                    .then(|| Grid::new(&x_samples, &y_samples, |x, y| d.value(l, x, y) as f64));
                (l, grid)
            })
            .collect();
        // ScalingHelper.createScaledTile runs the entire theme in factory
        // order before overlaying any saved layer, including chunk-wide bits.
        for (u, a) in xs.iter().enumerate() {
            for (v, b) in ys.iter().enumerate() {
                let x = a.scaled;
                let y = b.scaled;
                let base = self
                    .factory
                    .height
                    .as_ref()
                    .map_or_else(
                        || d.height_at(x as i32, y as i32),
                        |map| map.sample_scaled(x, y) as f32,
                    )
                    .clamp(min as f32, (max - 1) as f32);
                self.factory.apply(&mut t, u, v, base);
            }
        }
        let mut missing = [[0u16; 8]; 8];
        for (u, &a) in xs.iter().enumerate() {
            for (v, &b) in ys.iter().enumerate() {
                let x = a.scaled;
                let y = b.scaled;
                // Java casts scaled coordinates towards zero for discrete samples.
                let Some((src, i, j)) = d.at(x as i32, y as i32) else {
                    missing[u >> 4][v >> 4] += 1;
                    continue;
                };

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
                    // ScalingHelper only sets bits on top of the generated
                    // theme. Discrete bits are copied when true, interpolated
                    // bits when the rounded sample differs from the default.
                    match l.size {
                        DataSize::Bit | DataSize::BitPerChunk => {
                            let skip = if grid.is_some() { l.default } else { 0 };
                            if value != skip {
                                t.set_value(*l, u, v, 1);
                            }
                        }
                        _ if value != l.default => t.set_value(*l, u, v, value),
                        _ => {}
                    }
                }
            }
        }
        for (cx, column) in missing.iter().enumerate() {
            for (cy, &count) in column.iter().enumerate() {
                if count == 256 {
                    t.set_value(NOT_PRESENT, cx * 16, cy * 16, 1);
                }
            }
        }
        if let Some(original) = detail {
            if !original.layers().any(|l| l == NOT_PRESENT) {
                // All values come from detail, but FlatteningTile.getLayers()
                // still reports the scaled tile's layers to the exporters.
                let mut result = Arc::clone(original);
                for key in t.layers() {
                    if !original.layers().any(|l| l == key) {
                        Arc::make_mut(&mut result).include_layer(key);
                    }
                }
                return result;
            }
            t.overlay_detail(original);
        }
        Arc::new(t)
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
        // Collect the coordinates before mutating the floor. No complete
        // dimension clone is needed to preserve the original project.
        for (tx, ty) in missing.collect::<Vec<_>>() {
            let tile = floor.ensure_tile(tx, ty);
            for u in 0..crate::tile::SIZE {
                for v in 0..crate::tile::SIZE {
                    let x = tx.wrapping_mul(128).wrapping_add(u as i32);
                    let y = ty.wrapping_mul(128).wrapping_add(v as i32);
                    let height = (map.sample(x, y) as f32).clamp(min as f32, (max - 1) as f32);
                    factory.apply(tile, u, v, height);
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
        Ok(Self {
            height,
            lava: s.int(factory, "floodWithLava", 0) != 0,
            theme: theme::Theme::load(w, theme, factory, scaled.then_some(seed), d, pending)?,
        })
    }

    fn apply(&self, t: &mut Tile, u: usize, v: usize, height: f32) {
        t.set_height(u, v, height);
        t.set_water_level(u, v, self.theme.water_height());
        if self.lava {
            t.set_value(FLOOD_WITH_LAVA, u, v, 1);
        }
        self.theme.apply(t, u, v);
    }
}
