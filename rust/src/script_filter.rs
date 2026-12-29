// SPDX-License-Identifier: GPL-3.0-or-later
//! CreateFilterOp, DefaultFilter and the final strength calculation of MappingOp.
//! Keep the filter independent of its target dimension. MappingOp binds the
//! dimension when it runs, and later mappings observe earlier tile edits.
use crate::{
    anvil::Result,
    dimension::{slope, Dimension, Realm, TerrainBiomes},
    terrain::Terrain,
    tile::{
        round_height, DataSize, Layer, Tile, ANNOTATIONS, BIOME, FLOOD_WITH_LAVA, SELECTION_BLOCK,
        SELECTION_CHUNK,
    },
};

use std::collections::HashMap;

// MappingOp writes terrain or a layer, never elevations. The only filter
// reading outside the current cell is slope, and its radius is one block.
// Copy just those neighbour heights before granting parallel mutable access.
struct Border {
    north: [f32; 130],
    south: [f32; 130],
    west: [f32; 128],
    east: [f32; 128],
}
impl Border {
    fn new(d: &Dimension, tx: i32, ty: i32) -> Self {
        let mut border = Self {
            north: [f32::MIN; 130],
            south: [f32::MIN; 130],
            west: [f32::MIN; 128],
            east: [f32::MIN; 128],
        };
        // Dimension.doGetSlope adds neighbours in Java int block coordinates
        // before shifting to tile indices. At the extrema this wraps a tile.
        let adjacent = |tile: i32, delta: i32| (tile << 7).wrapping_add(delta * 128) >> 7;
        for (offset, row, y) in [(-1, &mut border.north, 127), (1, &mut border.south, 0)] {
            let ny = adjacent(ty, offset);
            d.sample_tile(tx, ny, |t| {
                for x in 0..128 {
                    row[x + 1] = t.height(x, y);
                }
            });
            d.sample_tile(adjacent(tx, -1), ny, |t| row[0] = t.height(127, y));
            d.sample_tile(adjacent(tx, 1), ny, |t| row[129] = t.height(0, y));
        }
        for (offset, column, x) in [(-1, &mut border.west, 127), (1, &mut border.east, 0)] {
            d.sample_tile(adjacent(tx, offset), ty, |t| {
                for (y, h) in column.iter_mut().enumerate() {
                    *h = t.height(x, y);
                }
            });
        }
        border
    }
    fn height(&self, x: i32, y: i32) -> f32 {
        match (x, y) {
            (_, -1) => self.north[(x + 1) as usize],
            (_, 128) => self.south[(x + 1) as usize],
            (-1, _) => self.west[y as usize],
            (128, _) => self.east[y as usize],
            _ => unreachable!("expected a neighbour of the tile"),
        }
    }
}

pub struct MappingContext {
    realm: Realm,
    borders: HashMap<(i32, i32), Box<Border>>,
}
impl MappingContext {
    pub fn new(d: &Dimension, bounds: Option<[i64; 4]>, slopes: bool) -> Self {
        use rayon::prelude::*;
        let borders = if slopes {
            let tiles = d
                .tiles()
                .filter_map(|tile| {
                    let x = i64::from(tile.x) * 128;
                    let y = i64::from(tile.y) * 128;
                    bounds
                        .is_none_or(|[l, t, r, b]| x < r && y < b && x + 128 > l && y + 128 > t)
                        .then_some((tile.x, tile.y))
                })
                .collect::<Vec<_>>();
            tiles
                .into_par_iter()
                .map(|(x, y)| ((x, y), Box::new(Border::new(d, x, y))))
                .collect()
        } else {
            HashMap::new()
        };
        Self {
            realm: d.realm,
            borders,
        }
    }
    pub fn tile(&self, x: i32, y: i32) -> TileContext<'_> {
        TileContext {
            context: self,
            border: self.borders.get(&(x, y)).map(Box::as_ref),
        }
    }
}
#[derive(Clone, Copy)]
pub struct TileContext<'a> {
    context: &'a MappingContext,
    border: Option<&'a Border>,
}

#[derive(Clone, Copy)]
pub enum FilterSource<'a> {
    Dimension(&'a Dimension),
    Tile(&'a Tile, TileContext<'a>),
}
impl FilterSource<'_> {
    fn sample<T>(self, x: i32, y: i32, f: impl FnOnce(&Tile, usize, usize) -> T) -> Option<T> {
        match self {
            Self::Dimension(d) => d.sample_cell(x, y, f),
            Self::Tile(tile, _) => Some(f(tile, (x & 127) as usize, (y & 127) as usize)),
        }
    }
    fn terrain_at(self, x: i32, y: i32) -> Option<Terrain> {
        self.sample(x, y, Tile::terrain).map(Terrain)
    }
    fn value(self, l: Layer, x: i32, y: i32) -> u8 {
        self.sample(x, y, |t, u, v| t.value(l, u, v))
            .unwrap_or(l.default)
    }
    fn water_at(self, x: i32, y: i32) -> Option<i32> {
        self.sample(x, y, Tile::water_level)
    }
    fn int_height_at(self, x: i32, y: i32) -> Option<i32> {
        self.sample(x, y, Tile::int_height)
    }
    fn auto_biome(self, x: i32, y: i32, default: i32, biomes: &TerrainBiomes) -> i32 {
        match self {
            Self::Dimension(d) => d.auto_biome_id(x, y, default, biomes),
            Self::Tile(t, ctx) => Dimension::classify_biome(
                ctx.context.realm,
                biomes,
                t,
                (x & 127) as usize,
                (y & 127) as usize,
                default,
            ),
        }
    }
    fn slope(self, x: i32, y: i32) -> f32 {
        match self {
            Self::Dimension(d) => d.slope(x, y),
            Self::Tile(t, ctx) => slope(|dx, dy| {
                let (u, v) = ((x & 127) + dx, (y & 127) + dy);
                if (u as usize) < 128 && (v as usize) < 128 {
                    t.height(u as usize, v as usize)
                } else {
                    ctx.border
                        .expect("slope filter requires neighbour heights")
                        .height(u, v)
                }
            }),
        }
    }
}

/// A live filter input at one coordinate. Delegating dimensions can compute
/// each quantity differently, so read only the properties the rules reach.
pub trait FilterCell {
    type Error;
    fn terrain(&self) -> std::result::Result<Option<Terrain>, Self::Error>;
    fn value(&self, layer: Layer) -> std::result::Result<u8, Self::Error>;
    fn water(&self) -> std::result::Result<i32, Self::Error>;
    fn height(&self) -> std::result::Result<i32, Self::Error>;
    fn auto_biome(&self) -> std::result::Result<i32, Self::Error>;
    fn slope(&self) -> std::result::Result<f32, Self::Error>;
}

struct NativeCell<'a> {
    source: FilterSource<'a>,
    x: i32,
    y: i32,
    biomes: &'a TerrainBiomes,
}
impl FilterCell for NativeCell<'_> {
    type Error = std::convert::Infallible;
    fn terrain(&self) -> std::result::Result<Option<Terrain>, Self::Error> {
        Ok(self.source.terrain_at(self.x, self.y))
    }
    fn value(&self, layer: Layer) -> std::result::Result<u8, Self::Error> {
        Ok(self.source.value(layer, self.x, self.y))
    }
    fn water(&self) -> std::result::Result<i32, Self::Error> {
        Ok(self.source.water_at(self.x, self.y).unwrap_or(i32::MIN))
    }
    fn height(&self) -> std::result::Result<i32, Self::Error> {
        Ok(self
            .source
            .int_height_at(self.x, self.y)
            .unwrap_or(i32::MIN))
    }
    fn auto_biome(&self) -> std::result::Result<i32, Self::Error> {
        Ok(self.source.auto_biome(self.x, self.y, -1, self.biomes))
    }
    fn slope(&self) -> std::result::Result<f32, Self::Error> {
        Ok(self.source.slope(self.x, self.y))
    }
}

#[derive(Clone, Copy)]
enum Target {
    Terrain(Terrain),
    Layer(Layer),
    Value(Layer, i32),
    Higher(Layer, i32),
    Lower(Layer, i32),
    Lava,
    Water,
    Land,
}

impl Target {
    fn value(layer: Layer, value: i32) -> Result<Self> {
        let limit = match layer.size {
            DataSize::Nibble => 15,
            DataSize::Byte => 255,
            _ => {
                return Err(
                    "A value may only be specified for continuous or discrete layer types".into(),
                )
            }
        };
        if !(-limit..=limit).contains(&value) {
            return Err(format!("value {value}").into());
        }
        Ok(Self::Value(layer, value))
    }

    fn accepts<C: FilterCell>(self, d: &C, except: bool) -> std::result::Result<bool, C::Error> {
        let matches = match self {
            Self::Terrain(t) => d.terrain()? == Some(t),
            Self::Layer(l) => d.value(l)? != 0,
            // LayerValue encodes a specific automatic biome by negating
            // its ID. OnlyOn also checks for an unpainted biome, whereas
            // ExceptOn always compares the inferred biome. A zero ID is
            // treated as a painted ocean, since Java's -0 is 0.
            Self::Value(BIOME, id) if id < 0 => {
                (except || d.value(BIOME)? == 255) && d.auto_biome()? == -id
            }
            Self::Value(layer @ (BIOME | ANNOTATIONS), value) => {
                i32::from(d.value(layer)?) == value
            }
            // OnlyOnTerrainOrLayerFilter rejects equality for ordinary
            // INT_LAYER_EQUAL, while ExceptOn rejects inequality.
            Self::Value(layer, value) => i32::from(d.value(layer)?) != value,
            Self::Higher(layer, value) => i32::from(d.value(layer)?) < value,
            Self::Lower(layer, value) => i32::from(d.value(layer)?) > value,
            Self::Lava => d.water()? > d.height()? && d.value(FLOOD_WITH_LAVA)? != 0,
            Self::Water => d.water()? > d.height()? && d.value(FLOOD_WITH_LAVA)? == 0,
            Self::Land => d.water()? <= d.height()?,
        };
        Ok(matches != except)
    }
}

/// Build with `default()` and forward the JavaScript method calls to `push`
/// in their original order. The resulting filter can be reused for many pixels.
#[derive(Default, Clone)]
pub struct ScriptFilter {
    only: Option<Target>,
    except: Option<Target>,
    last_except: bool,
    above: Option<i32>,
    below: Option<i32>,
    feather: bool,
    slope: Option<(f32, bool)>,
    in_selection: Option<bool>,
}

impl ScriptFilter {
    pub fn gradient(degrees: i32) -> f32 {
        (f64::from(degrees) / (180.0 / std::f64::consts::PI)).tan() as f32
    }

    /// Supply `value` for integer methods, `layer` for layer methods and
    /// neither for zero-argument methods. Layer handles are resolved by the host.
    pub fn push(&mut self, method: &str, value: Option<i32>, layer: Option<Layer>) -> Result<()> {
        let number = || value.ok_or_else(|| format!("{method} requires an integer"));
        match method {
            "aboveLevel" | "belowLevel" => {
                let n = number()?;
                let bound = (n != i32::MIN).then_some(n);
                if method == "aboveLevel" {
                    self.above = bound
                } else {
                    self.below = bound
                }
            }
            "feather" => self.feather = true,
            "aboveDegrees" | "belowDegrees" | "slopeIsAbove" | "slopeIsBelow" => {
                let n = number()?;
                if !method.starts_with("slopeIs") && !(0..=90).contains(&n) {
                    return Err("Degrees must be between 0 and 90 (inclusive)".into());
                }
                if self.slope.is_some() {
                    return Err("aboveDegrees and belowDegrees may not both be specified".into());
                }
                let slope = Self::gradient(n);
                self.slope = Some((slope, matches!(method, "aboveDegrees" | "slopeIsAbove")));
            }
            "inSelection" | "outsideSelection" => {
                let inside = method == "inSelection";
                if self.in_selection.is_some_and(|v| v != inside) {
                    return Err("inSelection and outsideSelection may not both be specified".into());
                }
                self.in_selection = Some(inside);
            }
            "withValue" | "orHigher" | "orLower" => {
                let (slot, which) = if self.last_except {
                    (&mut self.except, "except on")
                } else {
                    (&mut self.only, "only on")
                };
                if method == "withValue" {
                    let Some(Target::Layer(layer)) = *slot else {
                        return Err(format!("No \"{which}\" layer selected for \"with value\", or more than one \"with value\" specified").into());
                    };
                    *slot = Some(Target::value(layer, number()?)?);
                } else {
                    // DefaultFilter.LayerValue(layer, value) already sets
                    // Condition.EQUAL. CreateFilterOp rejects a second condition,
                    // including orHigher()/orLower() immediately after withValue().
                    if matches!(slot, Some(Target::Value(..))) {
                        return Err(format!("Only one of \"or lower\" and \"or higher\" may be specified for \"{which}\" value").into());
                    }
                    let qualifier = if method == "orHigher" {
                        "or higher"
                    } else {
                        "or lower"
                    };
                    return Err(format!(
                        "No \"{which}\" layer value specified for \"{qualifier}\""
                    )
                    .into());
                }
            }
            _ => {
                let (except, kind) = if let Some(kind) = method.strip_prefix("exceptOn") {
                    (true, kind)
                } else if let Some(kind) = method.strip_prefix("onlyOn") {
                    (false, kind)
                } else {
                    return Err(format!("unknown filter method {method}").into());
                };
                let slot = if except {
                    &mut self.except
                } else {
                    &mut self.only
                };
                if slot.is_some() {
                    return Err(if except {
                        "Only one or \"except on\" condition may be specified"
                    } else {
                        "Only one \"only on\" or condition may be specified"
                    }
                    .into());
                }
                *slot = Some(match kind {
                    "Terrain" => Target::Terrain(
                        Terrain::from_script_index(number()?).ok_or("invalid terrain index")?,
                    ),
                    "Layer" => Target::Layer(layer.ok_or("layer required")?),
                    "Biome" => Target::value(BIOME, number()?)?,
                    "AutoBiome" => Target::value(BIOME, number()?.wrapping_neg())?,
                    "AutoBiomes" => Target::Value(BIOME, 255),
                    "Lava" => Target::Lava,
                    "TerrainOrdinal" => Target::Terrain(Terrain(number()?.try_into()?)),
                    "Higher" => Target::Higher(layer.ok_or("layer required")?, number()?),
                    "Lower" => Target::Lower(layer.ok_or("layer required")?, number()?),
                    "Water" => Target::Water,
                    "Land" => Target::Land,
                    _ => return Err(format!("unknown filter method {method}").into()),
                });
                self.last_except = except;
            }
        }
        Ok(())
    }

    /// A necessary equality check for OnlyOnTerrainOrLayerFilter. Automatic
    /// biome selectors also need the inferred biome, checked by modify_cell.
    /// No inference or other filter stage can admit a mismatching cell.
    pub fn required_grid<'a>(&self, tile: &'a Tile) -> Option<(&'a [u8], u8)> {
        match self.only? {
            Target::Terrain(t) => Some((tile.terrain_ordinals(), t.0)),
            Target::Value(BIOME, id) => {
                let painted = if id < 0 { BIOME.default } else { id as u8 };
                Some((tile.painted_biomes(), painted))
            }
            _ => None,
        }
    }

    pub fn needs_slope(&self) -> bool {
        self.slope.is_some()
    }

    pub fn modify_strength(&self, d: &Dimension, x: i32, y: i32, strength: f32) -> f32 {
        self.modify_at(
            FilterSource::Dimension(d),
            x,
            y,
            strength,
            &d.terrain_biomes,
        )
    }

    pub fn modify_at(
        &self,
        d: FilterSource<'_>,
        x: i32,
        y: i32,
        strength: f32,
        biomes: &TerrainBiomes,
    ) -> f32 {
        let Ok(value) = self.modify_cell(
            &NativeCell {
                source: d,
                x,
                y,
                biomes,
            },
            strength,
        );
        value
    }

    pub fn modify_cell<C: FilterCell>(
        &self,
        d: &C,
        strength: f32,
    ) -> std::result::Result<f32, C::Error> {
        if strength <= 0.0 || strength.is_nan() {
            return Ok(0.0);
        }
        if let Some(inside) = self.in_selection {
            let selected = d.value(SELECTION_CHUNK)? != 0 || d.value(SELECTION_BLOCK)? != 0;
            if inside != selected {
                return Ok(0.0);
            }
        }
        if let Some(t) = self.except {
            if !t.accepts(d, true)? {
                return Ok(0.0);
            }
        }
        if let Some(t) = self.only {
            if !t.accepts(d, false)? {
                return Ok(0.0);
            }
        }
        if self.above.is_some() || self.below.is_some() {
            let h = d.height()?;
            let fade = |delta: i32| 1.0 - delta as f32 / 4.0;
            // DefaultFilter returns from the level check for feathered
            // fringe pixels, before checking the slope.
            let factor = match (self.above, self.below) {
                (Some(a), Some(b)) if a <= b && (h < a || h > b) => {
                    Some(fade(a.wrapping_sub(h)).min(fade(h.wrapping_sub(b))))
                }
                (Some(a), Some(b)) if b < h && h < a => {
                    Some(fade(h.wrapping_sub(b)).max(fade(a.wrapping_sub(h))))
                }
                (Some(a), None) if h < a => Some(fade(a.wrapping_sub(h))),
                (None, Some(b)) if h > b => Some(fade(h.wrapping_sub(b))),
                _ => None,
            };
            if let Some(factor) = factor {
                return Ok(if self.feather {
                    (factor * strength).max(0.0)
                } else {
                    0.0
                });
            }
        }
        if let Some((limit, above)) = self.slope {
            let slope = d.slope()?;
            if (above && slope < limit) || (!above && slope > limit) {
                return Ok(0.0);
            }
        }
        Ok(strength)
    }

    /// MappingOp.go skips zero strength. Only greyscale layer mappings
    /// scale the value, and biome and annotation IDs are always discrete.
    pub fn mapped_value(
        &self,
        d: &Dimension,
        x: i32,
        y: i32,
        value_out: i32,
        grey_scale_map: bool,
        layer: Option<Layer>,
    ) -> Option<i32> {
        Self::scale_value(
            self.modify_strength(d, x, y, 1.0),
            value_out,
            grey_scale_map,
            layer,
        )
    }

    /// CombinedFilter passes strength through every child before rounding once.
    pub fn scale_value(
        strength: f32,
        value_out: i32,
        grey_scale_map: bool,
        layer: Option<Layer>,
    ) -> Option<i32> {
        if strength == 0.0 {
            None
        } else if strength != 1.0
            && grey_scale_map
            && layer.is_some_and(|l| !matches!(l, BIOME | ANNOTATIONS))
        {
            Some(round_height(strength * value_out as f32))
        } else {
            Some(value_out)
        }
    }
}
