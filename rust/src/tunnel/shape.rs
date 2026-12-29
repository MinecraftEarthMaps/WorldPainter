// SPDX-License-Identifier: GPL-3.0-or-later
//! TunnelLayerHelper and Dimension.getEdgeHeights.
use super::*;
use crate::mixed_material::NoiseHeightMap;

#[derive(PartialEq)]
enum Mode {
    Fixed,
    Depth,
    Inverted,
    Relative,
    Custom,
}
struct Level {
    mode: Mode,
    level: i32,
    min: i32,
    max: i32,
    wall: i32,
    noise: Option<NoiseHeightMap>,
}
impl Level {
    fn load(s: &Stream, h: Handle, seed: i64, floor: bool) -> Result<Self> {
        let prefix = if floor { "floor" } else { "roof" };
        let mode = match s
            .string_field(h, &format!("{prefix}Mode"))
            .unwrap_or(if floor {
                "FIXED_HEIGHT"
            } else {
                "FIXED_HEIGHT_ABOVE_FLOOR"
            }) {
            "FIXED_HEIGHT" => Mode::Fixed,
            "CONSTANT_DEPTH" => Mode::Depth,
            "INVERTED_DEPTH" => Mode::Inverted,
            "FIXED_HEIGHT_ABOVE_FLOOR" => Mode::Relative,
            "CUSTOM_DIMENSION" => Mode::Custom,
            other => return Err(format!("unknown tunnel level mode {other}").into()),
        };
        let field = |suffix: &str, default| s.int(h, &format!("{prefix}{suffix}"), default);
        let mut min = field("Min", i32::MIN);
        if s.int(h, "wpVersion", 0) < 1 && min == 0 {
            min = i32::MIN;
        }
        let max = field("Max", i32::MAX);
        if min > max {
            return Err("inverted tunnel height limits".into());
        }
        let n = s.reference(h, &format!("{prefix}Noise"));
        let noise = if n == Handle::default() {
            None
        } else {
            Some(NoiseHeightMap::load(
                s,
                n,
                seed.wrapping_add(if floor { 177766561 } else { 184818453 }),
            )?)
        };
        Ok(Self {
            mode,
            level: field("Level", if floor { 32 } else { 16 }),
            min,
            max,
            wall: field("WallDepth", 4).max(0),
            noise,
        })
    }
    fn variation(&self, x: i32, y: i32) -> f64 {
        self.noise.as_ref().map_or(0., |n| n.variation_2d(x, y))
    }
    fn height(&self, x: i32, y: i32, h: i32, floor: i32) -> i32 {
        let v = match self.mode {
            Mode::Depth => h.wrapping_sub(self.level),
            Mode::Inverted => self.level.wrapping_mul(2).wrapping_sub(h),
            Mode::Relative => floor.wrapping_add(self.level),
            Mode::Fixed => self.level,
            Mode::Custom => return floor,
        };
        let base = if self.mode == Mode::Fixed {
            v
        } else {
            v.clamp(self.min, self.max)
        };
        base.wrapping_add(
            self.noise
                .as_ref()
                .map_or(0, |n| n.integer_variation_2d(x, y)),
        )
    }
    fn ledge(&self, distance: f32) -> i32 {
        let depth = self.wall as f32;
        if distance >= depth {
            return 0;
        }
        let a = depth - distance;
        (depth as f64 - ((depth * depth - a * a) as f64).sqrt() + 0.5).floor() as i32
    }
}
enum Edge {
    Linear,
    Sheer,
    Rounded,
}
pub(super) struct Shape {
    pub layer: Layer,
    pub order: crate::layer_order::LayerOrder<String>,
    floor: Level,
    roof: Level,
    edge: Edge,
    floating: bool,
    pub custom: Option<Arc<Dimension>>,
    biome_names: Option<std::collections::HashMap<u8, String>>,
}
#[derive(Clone, Copy)]
pub(super) struct Column {
    pub x: i32,
    pub y: i32,
    pub floor: i32,
    pub roof: i32,
    pub lower: bool,
    pub upper: bool,
}
impl Shape {
    pub fn load(
        w: &World2,
        d: &Dimension,
        layer: Layer,
        h: Handle,
        custom: Option<Arc<Dimension>>,
        biome_names: Option<&std::collections::HashMap<u8, String>>,
        floating: bool,
    ) -> Result<Self> {
        let s = &w.stream;
        let floor = Level::load(s, h, d.seed(), true)?;
        let roof = Level::load(s, h, d.seed(), false)?;
        let name = s.string_field(h, "name").unwrap_or("unnamed");
        if floor.mode == Mode::Relative
            || roof.mode == Mode::Custom
            || (floating && !matches!(roof.mode, Mode::Fixed | Mode::Relative))
        {
            return Err(format!("unsupported WorldPainter floor or roof mode for {name}").into());
        }
        // TunnelLayer.readObject sets LINEAR for all pre-v5 layers. Caves
        // never consult the floating bottom shape, even when it is SMOOTH.
        let edge = if !floating || s.int(h, "wpVersion", 0) < 5 {
            Edge::Linear
        } else {
            match s.string_field(h, "bottomEdgeShape") {
                Some("SHEER") => Edge::Sheer,
                Some("ROUNDED") => Edge::Rounded,
                Some("LINEAR") => Edge::Linear,
                shape => {
                    return Err(format!(
                        "WorldPainter does not support floating edge {} for {name}",
                        shape.unwrap_or("<missing>")
                    )
                    .into())
                }
            }
        };
        Ok(Self {
            layer,
            order: crate::layer_order::LayerOrder::load(s, h, 22),

            floor,
            roof,
            edge,
            floating,
            custom,
            biome_names: biome_names.cloned(),
        })
    }
    /// BiomeUtils.findBiomeName prefers the built-in table, then the
    /// registry belonging to the layer's source dimension.
    pub fn set_biome(&self, chunk: &mut Chunk, x: i32, y: i32, z: i32, id: u8) -> Result<()> {
        let name = match &self.biome_names {
            Some(names) if crate::mc118::modern_id(id).is_none() => Some(
                names
                    .get(&id)
                    .ok_or_else(|| format!("unregistered tunnel biome {id}"))?
                    .as_str(),
            ),
            _ => None,
        };
        chunk.set_volume_biome(x, y, z, id, name);
        Ok(())
    }
    pub fn factory(&self) -> WorldPainterChunkFactory<'_> {
        WorldPainterChunkFactory::new(self.custom.as_ref().unwrap())
    }
    pub fn column(&self, walls: &mut Walls, d: &Dimension, x: i32, y: i32) -> Option<Column> {
        let h = d.int_height_at(x, y)?;
        let (min, max) = d.build_limits();
        let clamp = |v: i32| v.clamp(min + i32::from(!d.bottomless), max - 1);
        let custom = self
            .custom
            .as_ref()
            .map_or(32, |f| f.int_height_at(x, y).unwrap_or(i32::MIN));
        let floor = clamp(self.floor.height(x, y, h, custom));
        let roof = clamp(self.roof.height(x, y, h, floor));
        if roof <= floor {
            return None;
        }
        let distance = walls.sample(self, d, x, y).0 - 1.;
        let lower = self.floor.ledge(distance);
        let upper = self.roof.ledge(distance);
        (roof - upper > floor + lower).then_some(Column {
            x,
            y,
            floor: floor + lower,
            roof: roof - upper,
            lower: lower > 0,
            upper: upper > 0,
        })
    }
    /// FloatingLayerExporter uses a different minHeightField for first-pass
    /// layers than for terrain. Both use the same edge interpolation.
    pub fn bottoms(&self, walls: &mut Walls, d: &Dimension, x: i32, y: i32, h: i32) -> (i32, i32) {
        let f = self.custom.as_ref().unwrap();
        let (min, max) = f.build_limits();
        let low = min + i32::from(!f.bottomless);
        let floor = self.floor.height(x, y, h, h);
        let layer_floor = match self.floor.mode {
            Mode::Depth | Mode::Inverted => {
                self.floor
                    .height(x, y, d.int_height_at(x, y).unwrap_or(i32::MIN), h)
            }
            _ => floor,
        };
        let (distance, edge) = walls.sample(self, d, x, y);
        let fraction = if self.roof.wall == 0 {
            1.
        } else {
            (distance / self.roof.wall as f32).min(1.) as f64
        };
        let m = match self.edge {
            Edge::Linear => fraction,
            Edge::Sheer => 1.,
            Edge::Rounded => fraction.sqrt(),
        };
        let noise = self.roof.variation(x, y) * m;
        let fixed = if self.roof.mode == Mode::Fixed {
            Some(edge as f64 * (1. - m) + self.roof.level as f64 * m)
        } else {
            None
        };
        let bottom = |level: i32, lower: i32| {
            let base = fixed.unwrap_or_else(|| {
                (level.clamp(lower, max - 1) as f64 - m * self.roof.level as f64)
                    .clamp(self.roof.min as f64, self.roof.max as f64)
            });
            ((base + noise).clamp(lower as f64, (max - 1) as f64) + 0.5).floor() as i32
        };
        (bottom(floor, low), bottom(layer_floor, min))
    }
}

/// Dimension.getDistancesToEdge and getEdgeHeights, baked one tile at a
/// time. Include the neighbours in the source scan even across tile seams.
#[derive(Clone)]
struct WallTile {
    distance: Vec<f32>,
    height: Option<Vec<f32>>,
}
impl WallTile {
    fn bake(shape: &Shape, d: &Dimension, tx: i32, ty: i32) -> Self {
        let r = shape.floor.wall.max(shape.roof.wall);
        let floor = shape.custom.as_deref().filter(|_| {
            shape.floating && shape.roof.mode == Mode::Fixed && !matches!(shape.edge, Edge::Sheer)
        });
        Self::bake_layer(d, shape.layer, (tx, ty), r as f32, floor, true)
    }
    fn bake_layer(
        d: &Dimension,
        layer: Layer,
        (tx, ty): (i32, i32),
        limit: f32,
        floor: Option<&Dimension>,
        distances: bool,
    ) -> Self {
        let r = limit.ceil() as i32;
        let (ox, oy) = (tx << 7, ty << 7);
        let mut distance = if distances {
            vec![limit; 128 * 128]
        } else {
            vec![]
        };
        let mut height = floor.map(|_| vec![d.build_limits().0 as f32; 128 * 128]);
        if r == 0 && distances {
            return Self { distance, height };
        }
        // Most probes stay on the current tile. Resolve it once, retaining
        // dimension lookup for seam pixels and lazily generated tiles.
        let centre = d.tile(tx, ty);
        let painted = |i: i32, j: i32| {
            if let Some(tile) = centre {
                if (0..128).contains(&i) && (0..128).contains(&j) {
                    return tile.value(layer, i as usize, j as usize) != 0;
                }
            }
            d.value(layer, ox.wrapping_add(i), oy.wrapping_add(j)) != 0
        };
        for i in -r..=127i32.saturating_add(r) {
            for j in -r..=127i32.saturating_add(r) {
                let inside = painted(i, j);
                if (inside && floor.is_none()) || (!inside && !distances) {
                    continue;
                }
                if ![
                    (i.wrapping_sub(1), j),
                    (i, j.wrapping_sub(1)),
                    (i.wrapping_add(1), j),
                    (i, j.wrapping_add(1)),
                ]
                .into_iter()
                .any(|(a, b)| painted(a, b) != inside)
                {
                    continue;
                }
                if !inside {
                    // Distance is measured to the first unpainted pixel.
                    for a in i.saturating_sub(r).max(0)..=i.saturating_add(r).min(127) {
                        for b in j.saturating_sub(r).max(0)..=j.saturating_add(r).min(127) {
                            let dx = (a - i) as f64;
                            let dy = (b - j) as f64;
                            let val = &mut distance[(a + 128 * b) as usize];
                            *val = val.min((dx * dx + dy * dy).sqrt() as f32);
                        }
                    }
                } else if let (Some(f), Some(values)) = (floor, height.as_mut()) {
                    // Fixed bottoms interpolate from the highest painted rim.
                    let z = f.height_at(ox.wrapping_add(i), oy.wrapping_add(j));
                    crate::geometry::filled_circle(r, |a, b| {
                        let (x, y) = (i.wrapping_add(a), j.wrapping_add(b));
                        if (0..128).contains(&x) && (0..128).contains(&y) {
                            let val = &mut values[(x + 128 * y) as usize];
                            *val = val.max(z);
                        }
                    });
                }
            }
        }
        Self { distance, height }
    }
}

#[derive(Clone, Default)]
pub(super) struct Walls(std::collections::BTreeMap<(i32, i32), WallTile>);
impl Walls {
    fn sample(&mut self, shape: &Shape, d: &Dimension, x: i32, y: i32) -> (f32, f32) {
        let key = (x >> 7, y >> 7);
        // One region plus the surrounding one-tile apron.
        if self.0.len() >= 36 && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let tile = self
            .0
            .entry(key)
            .or_insert_with(|| WallTile::bake(shape, d, key.0, key.1));
        let i = ((x & 127) + 128 * (y & 127)) as usize;
        (tile.distance[i], tile.height.as_ref().map_or(0., |h| h[i]))
    }
}

// TileCacheHeightMap has a finite, potentially negative origin and no data
// for holes in the tile grid. Retain only the tiles which contain the layer.
struct TileCache {
    tiles: BTreeMap<(i32, i32), Vec<f32>>,
    extent: [i32; 4],
    limit: f32,
}
impl crate::HeightRaster for TileCache {
    fn dimensions(&self) -> Option<[i32; 2]> {
        Some([self.extent[2], self.extent[3]])
    }
    fn extent(&self) -> Option<[i32; 4]> {
        Some(self.extent)
    }
    fn range(&self) -> [f64; 2] {
        [0., self.limit.into()]
    }
    fn sample(&self, x: i32, y: i32) -> f64 {
        self.tiles
            .get(&(x >> 7, y >> 7))
            .map_or(0., |v| v[((x & 127) + 128 * (y & 127)) as usize] as f64)
    }
    fn sample_scaled(&self, x: f32, y: f32) -> f64 {
        let round = |n: f32| (f64::from(n) + 0.5).floor() as i32;
        self.sample(round(x), round(y))
    }
    fn colour(&self, x: i32, y: i32) -> Result<u32> {
        Ok((self.sample(x, y).round().clamp(0., 255.) as u32) * 0x010101)
    }
}

impl World2 {
    pub fn script_edge_map(
        &self,
        anchor: &Anchor,
        layer: Layer,
        limit: f32,
        heights: bool,
    ) -> Result<crate::Heights> {
        use crate::{tile::DataSize, Heights};
        if !limit.is_finite() || limit < 0. || limit.ceil() >= i32::MAX as f32 {
            return Err("invalid edge distance".into());
        }
        let d = &self
            .dimensions
            .get(anchor)
            .ok_or("missing dimension")?
            .dimension;
        let mut tiles = BTreeMap::new();
        let (mut lx, mut hx, mut ly, mut hy) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for tile in d.tiles().filter(|t| t.layers().any(|l| l == layer)) {
            lx = lx.min(tile.x);
            hx = hx.max(tile.x);
            ly = ly.min(tile.y);
            hy = hy.max(tile.y);
            tiles.insert((tile.x, tile.y), vec![]);
        }
        if tiles.is_empty() {
            return Ok(Heights::Constant(if heights {
                d.build_limits().0 as f64
            } else {
                0.
            }));
        }
        if !matches!(layer.size, DataSize::Bit | DataSize::BitPerChunk) {
            return Err("Layer is not bit sized".into());
        }
        let floor = if heights {
            let s = &self.stream;
            let (_, h) = self
                .layers
                .values()
                .copied()
                .find(|(key, _)| *key == layer)
                .ok_or("missing tunnel layer")?;
            let floating =
                s.int(h, "wpVersion", 0) >= 4 && s.string_field(h, "mode") == Some("FLOATING");
            let a = Anchor {
                role: if floating {
                    "FLOATING_FLOOR"
                } else {
                    "CAVE_FLOOR"
                }
                .into(),
                id: s.int(s.reference(h, "floorDimensionId"), "value", -1),
                ..anchor.clone()
            };
            Some(
                &self
                    .dimensions
                    .get(&a)
                    .ok_or("missing tunnel floor dimension")?
                    .dimension,
            )
        } else {
            None
        };
        for (&coords, values) in &mut tiles {
            let cache = WallTile::bake_layer(d, layer, coords, limit, floor, !heights);
            *values = cache.height.unwrap_or(cache.distance);
        }
        let extent = [
            lx << 7,
            ly << 7,
            hx.wrapping_sub(lx).wrapping_add(1) << 7,
            hy.wrapping_sub(ly).wrapping_add(1) << 7,
        ];
        Ok(Heights::Raster(Arc::new(TileCache {
            tiles,
            extent,
            limit,
        })))
    }
}
