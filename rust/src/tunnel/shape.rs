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
    pub index: Option<i32>,
    pub priority: i32,
    floor: Level,
    roof: Level,
    edge: Edge,
    floating: bool,
    pub custom: Option<Arc<Dimension>>,
    biome_names: Option<std::collections::HashMap<u8, String>>,
    pub top_relative: bool,
    pub sub_relative: bool,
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
        custom: Option<(Handle, Arc<Dimension>)>,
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
        let src = custom.as_ref().map(|c| c.0).unwrap_or_default();
        Ok(Self {
            layer,
            index: s.number(s.reference(h, "index"), "value").map(|v| v as i32),
            priority: s.int(h, "priority", 22),
            floor,
            roof,
            edge,
            floating,
            custom: custom.map(|c| c.1),
            biome_names: biome_names.cloned(),
            top_relative: s.string_field(src, "topLayerAnchor") == Some("TERRAIN"),
            sub_relative: s.string_field(src, "subsurfaceLayerAnchor") == Some("TERRAIN"),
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
        let mut f = WorldPainterChunkFactory::new(self.custom.as_ref().unwrap());
        f.top_relative = self.top_relative;
        f.subsurface_relative = self.sub_relative;
        f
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
struct WallTile {
    distance: Vec<f32>,
    height: Option<Vec<f32>>,
}
impl WallTile {
    fn bake(shape: &Shape, d: &Dimension, tx: i32, ty: i32) -> Self {
        let r = shape.floor.wall.max(shape.roof.wall);
        let (ox, oy) = (tx * 128, ty * 128);
        let mut distance = vec![r as f32; 128 * 128];
        let floor = shape.custom.as_ref().filter(|_| {
            shape.floating && shape.roof.mode == Mode::Fixed && !matches!(shape.edge, Edge::Sheer)
        });
        let mut height = floor.map(|_| vec![d.build_limits().0 as f32; 128 * 128]);
        if r == 0 {
            return Self { distance, height };
        }
        let painted =
            |i: i32, j: i32| d.value(shape.layer, ox.wrapping_add(i), oy.wrapping_add(j)) != 0;
        for i in -r..=127i32.saturating_add(r) {
            for j in -r..=127i32.saturating_add(r) {
                let inside = painted(i, j);
                if inside && floor.is_none() {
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

#[derive(Default)]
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
