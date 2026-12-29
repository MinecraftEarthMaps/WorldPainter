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
        base.wrapping_add(self.variation(x, y).floor() as i32)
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
    pub custom: Option<Dimension>,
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
        custom: Option<&ProjectDimension>,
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
        let src = custom.map(|c| c.source).unwrap_or_default();
        Ok(Self {
            layer,
            index: s.number(s.reference(h, "index"), "value").map(|v| v as i32),
            priority: s.int(h, "priority", 22),
            floor,
            roof,
            edge,
            custom: custom.map(|c| c.dimension.clone()),
            top_relative: s.string_field(src, "topLayerAnchor") == Some("TERRAIN"),
            sub_relative: s.string_field(src, "subsurfaceLayerAnchor") == Some("TERRAIN"),
        })
    }
    pub fn factory(&self) -> WorldPainterChunkFactory<'_> {
        let mut f = WorldPainterChunkFactory::new(self.custom.as_ref().unwrap());
        f.top_relative = self.top_relative;
        f.subsurface_relative = self.sub_relative;
        f
    }
    fn distance(&self, d: &Dimension, x: i32, y: i32) -> f32 {
        d.distance_to_edge(self.layer, x, y, self.floor.wall.max(self.roof.wall) as f32)
    }
    pub fn column(&self, d: &Dimension, x: i32, y: i32) -> Option<Column> {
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
        let distance = self.distance(d, x, y) - 1.;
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
    pub fn bottoms(&self, d: &Dimension, x: i32, y: i32, h: i32) -> (i32, i32) {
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
        let distance = self.distance(d, x, y);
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
            let mut edge = d.build_limits().0 as f32;
            if m < 1. {
                crate::geometry::filled_circle(self.roof.wall.max(self.floor.wall), |a, b| {
                    let (u, v) = (x + a, y + b);
                    if d.value(self.layer, u, v) != 0
                        && [(u - 1, v), (u, v - 1), (u + 1, v), (u, v + 1)]
                            .iter()
                            .any(|&(i, j)| d.value(self.layer, i, j) == 0)
                    {
                        edge = edge.max(f.height_at(u, v));
                    }
                });
            }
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
