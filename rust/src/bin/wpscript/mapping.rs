// SPDX-License-Identifier: GPL-3.0-or-later
//! MappingOp. Bulk edits stay native. With live Tile.Listener callbacks,
//! resume the x-major scan after each observable write.
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use worldpainter::Heights;
use worldpainter::{
    anvil::Result,
    dimension::{Dimension, TileEdit},
    script_filter::{FilterSource, MappingContext, ScriptFilter},
    terrain::Terrain,
    tile::*,
    world_io::Anchor,
};

#[derive(Deserialize)]
pub struct Mapping {
    pub world: usize,
    pub image: Option<usize>,
    #[serde(default)]
    scripted: bool,
    extent: Option<[i32; 4]>,
    pub layer: Option<usize>,
    #[serde(rename = "layerName")]
    layer_name: Option<String>,
    pub filters: Vec<super::filters::Spec>,
    pub dimension: i32,
    mode: String,
    value: Option<i32>,
    terrain: Option<i32>,
    ranges: Vec<[i32; 4]>,
    colours: Vec<(u32, i32)>,
    shift: [i32; 2],
    scale: i32,
}
pub fn builtin(name: &str) -> Option<Layer> {
    Some(match name {
        "Biomes" | "Biome" => BIOME,
        "Read Only" => READ_ONLY,
        "SelectionBlock" => SELECTION_BLOCK,
        "SelectionChunk" => SELECTION_CHUNK,
        "Not Present" => NOT_PRESENT,
        "NotPresentBlock" => NOT_PRESENT_BLOCK,
        "River" => RIVER,
        "Lava" => FLOOD_WITH_LAVA,
        "Category" => GARDEN_CATEGORY,
        "Annotations" => ANNOTATIONS,
        "Populate" => POPULATE,
        "Frost" => FROST,
        "Caves" => CAVES,
        "Caverns" => CAVERNS,
        "Chasms" => CHASMS,
        "Deciduous" => DECIDUOUS,
        "Pine" => PINE,
        "Swamp" => SWAMP,
        "Jungle" => JUNGLE,
        "Void" => VOID,
        "Resources" => RESOURCES,
        _ => return None,
    })
}
pub fn size(l: Layer) -> &'static str {
    match l.size {
        DataSize::Bit => "BIT",
        DataSize::BitPerChunk => "BIT_PER_CHUNK",
        DataSize::Nibble => "NIBBLE",
        DataSize::Byte => "BYTE",
    }
}
pub fn anchor(id: i32) -> Result<Anchor> {
    if !(-3..=2).contains(&id) {
        return Err("invalid dimension".into());
    }
    Ok(Anchor {
        dim: if id < 0 { !id } else { id },
        role: "DETAIL".into(),
        invert: id < 0,
        id: 0,
    })
}
// Unobserved edits need only a change number. Deferred listeners need
// one record per touched tile, including default writes that inhibit the
// tile without producing a layer notification.
pub enum Changes {
    Count(AtomicU64),
    Deferred(Mutex<std::collections::BTreeMap<(i32, i32), u64>>),
}
impl Changes {
    pub fn new(deferred: bool) -> Self {
        if deferred {
            Self::Deferred(Default::default())
        } else {
            Self::Count(AtomicU64::new(0))
        }
    }
    fn record(&self, x: i32, y: i32, n: u64) {
        match self {
            Self::Count(count) => {
                count.fetch_add(n, Ordering::Relaxed);
            }
            Self::Deferred(tiles) => *tiles.lock().unwrap().entry((x, y)).or_default() += n,
        }
    }
    pub fn result(self) -> serde_json::Value {
        match self {
            Self::Count(n) => serde_json::json!(n.into_inner()),
            Self::Deferred(tiles) => serde_json::json!(tiles
                .into_inner()
                .unwrap()
                .into_iter()
                .map(|((x, y), n)| (x, y, n))
                .collect::<Vec<_>>()),
        }
    }
}

pub struct Plan {
    pub request: Mapping,
    layer: Option<Layer>,
    image: Option<Arc<Heights>>,
    bounds: Option<[i64; 4]>,
    script_transform: Option<[[f64; 3]; 2]>,
    table: Vec<i32>,
    colours: HashMap<u32, i32>,
    grey: bool,
    limit: i32,
    constant: i32,
    parallel_safe: bool,
}

struct Levels {
    table: Vec<i32>,
    colours: HashMap<u32, i32>,
    grey: bool,
    limit: i32,
    constant: i32,
}

impl Mapping {
    // MappingOp checks the final mapping table (including overwritten ranges)
    // before resolving the dimension or asking a scripted map for its extent.
    pub fn validate(&self, has_image: bool, layer: Option<&str>) -> Result<()> {
        self.levels(has_image, layer).map(|_| ())
    }

    fn levels(&self, has_image: bool, layer: Option<&str>) -> Result<Levels> {
        let terrain = self.mode == "terrain";
        if !terrain && layer.is_none() {
            return Err("layer not specified".into());
        }
        // Missing lookups are unmapped (-1). Most masks only address the
        // first 256 values, and constant or colour mappings need no table.
        let length = self
            .ranges
            .iter()
            .map(|r| r[1].min(65535))
            .max()
            .unwrap_or(-1)
            .max(-1)
            + 1;
        let mut table = vec![-1; length as usize];
        for &[lo, hi, start, end] in &self.ranges {
            if !(0..=65535).contains(&lo) {
                return Err("invalid input range".into());
            }
            if lo == hi && start != end {
                return Err("Cannot map a single value to a range".into());
            }
            let last = hi.min(65535);
            if lo > last {
                continue;
            }
            if start == end {
                table[lo as usize..=last as usize].fill(start);
                continue;
            }
            let factor = end.wrapping_sub(start) as f32 / (hi - lo) as f32;
            for n in lo..=last {
                table[n as usize] =
                    start.wrapping_add((f64::from((n - lo) as f32 * factor) + 0.5).floor() as i32);
            }
        }
        let colours: HashMap<_, _> = self.colours.iter().copied().collect();
        let grey = table.iter().any(|&v| v != -1);
        let limit = match layer {
            Some("NIBBLE") => 15,
            Some("BIT" | "BIT_PER_CHUNK") => 1,
            _ => 255,
        };
        let valid = |n| {
            if terrain {
                Terrain::from_script_index(n).is_some()
            } else {
                (0..=limit).contains(&n)
            }
        };
        let constant = if terrain { self.terrain } else { self.value }.unwrap_or(0);
        if has_image {
            if grey && !colours.is_empty() {
                return Err("Cannot mix grey scale and colour mapping".into());
            }
            if !grey && colours.is_empty() {
                return Err("mapping not specified".into());
            }
            if layer == Some("NONE") {
                let name = self.layer_name.as_deref().unwrap_or("null");
                return Err(format!("Layer of unsupported type specified: {name}").into());
            }
            for &v in table.iter().filter(|&&v| v != -1).chain(colours.values()) {
                if !valid(v) {
                    if terrain {
                        return Err(format!("Invalid terrain index {v} specified").into());
                    }
                    let bits = match limit {
                        1 => 1,
                        15 => 4,
                        _ => 8,
                    };
                    let name = self.layer_name.as_deref().unwrap_or("null");
                    return Err(format!(
                        "Invalid destination level {v} specified for {bits}-bit layer {name}"
                    )
                    .into());
                }
            }
        } else if terrain && (grey || !colours.is_empty()) {
            return Err("Mapping specified but no height map or layer specified".into());
        } else if terrain && !valid(constant) {
            return Err("invalid constant value".into());
        }
        Ok(Levels {
            table,
            colours,
            grey,
            limit,
            constant,
        })
    }

    pub fn prepare(self, image: Option<Arc<Heights>>, layer: Option<Layer>) -> Result<Plan> {
        let Levels {
            table,
            colours,
            grey,
            limit,
            constant,
        } = self.levels(image.is_some() || self.scripted, layer.map(size))?;
        let image = image.map(|base| {
            if self.scale == 100 && self.shift == [0; 2] {
                base
            } else {
                Arc::new(Heights::transformed(
                    base,
                    [self.scale as f32 / 100.; 2],
                    self.shift,
                    0.,
                ))
            }
        });
        let script_transform = (self.scripted && self.scale != 100)
            .then(|| Heights::transform_matrix([self.scale as f32 / 100.; 2], self.shift, 0.));
        let script_extent = self.extent.map(|[x, y, w, h]| match &script_transform {
            Some(m) => Heights::transform_extent(m, [x, y, w, h]),
            None => [
                x.wrapping_add(self.shift[0]),
                y.wrapping_add(self.shift[1]),
                w,
                h,
            ],
        });
        let bounds = image
            .as_ref()
            .and_then(|m| m.extent())
            .or(script_extent)
            .map(|r| {
                let [x, y, w, h] = r.map(i64::from);
                [x, y, x.wrapping_add(w), y.wrapping_add(h)]
            });
        let parallel_safe = (image.is_none() || grey)
            && (image.is_some()
                || layer.is_none()
                || (0..=limit).contains(&constant)
                || limit == 1);
        Ok(Plan {
            request: self,
            script_transform,
            layer,
            image,
            bounds,
            table,
            colours,
            grey,
            constant,
            limit,
            parallel_safe,
        })
    }
}

// Read contiguous source rows, then visit the matches in MappingOp's
// X-major order. One bit per Y preserves the ordering of chunk-layer writes.
#[derive(Clone, Copy)]
struct ByteGrid<'a> {
    data: &'a [u8],
    stride: usize,
    origin: [i64; 2],
}

impl<'a> ByteGrid<'a> {
    fn window(self, x: i64, y: i64, width: usize, height: usize) -> Option<Self> {
        let sx = usize::try_from(x - self.origin[0]).ok()?;
        let sy = usize::try_from(y - self.origin[1]).ok()?;
        if sx.checked_add(width)? > self.stride
            || sy.checked_add(height)? > self.data.len() / self.stride
        {
            return None;
        }
        Some(Self {
            data: &self.data[sy * self.stride + sx..],
            origin: [x, y],
            ..self
        })
    }

    fn columns(self, level: u8, width: usize, height: usize) -> [u128; SIZE] {
        let mut result = [0u128; SIZE];
        for (i, row) in self.data.chunks(self.stride).take(height).enumerate() {
            let samples = &row[..width];
            if !samples.contains(&level) {
                continue;
            }
            let bit = 1u128 << i;
            for (column, &sample) in result.iter_mut().zip(samples) {
                if sample == level {
                    *column |= bit;
                }
            }
        }
        result
    }
}

impl Plan {
    // Integer translations preserve BitmapHeightMap's integer overload.
    // Other transforms dispatch to the float overload and must stay scalar.
    fn raster(&self) -> Option<(&dyn worldpainter::HeightRaster, i32, i32)> {
        let mut map = self.image.as_deref()?;
        let (mut x, mut y) = (0i32, 0i32);
        while let Heights::Translate(child, [dx, dy]) = map {
            x = x.wrapping_add(*dx);
            y = y.wrapping_add(*dy);
            map = child;
        }
        match map {
            Heights::Raster(source) if self.grey => Some((source.as_ref(), x, y)),
            _ => None,
        }
    }

    fn sample(&self, x: i32, y: i32) -> Result<Option<i32>> {
        let Some(image) = &self.image else {
            return Ok(Some(self.constant));
        };
        if !self.grey {
            return Ok(self.colours.get(&image.colour(x, y)?).copied());
        }
        Ok(self.mapped_level(image.sample(x, y)))
    }

    fn mapped_level(&self, h: f64) -> Option<i32> {
        // Math.round(double) rounds ties towards positive infinity. Adding
        // 0.5 first can round the double immediately below 0.5 up to 1.
        let floor = h.floor();
        let n = floor as i64 + i64::from(h - floor >= 0.5);
        self.table.get(n as usize).copied().filter(|&v| v != -1)
    }

    // None means the comparison skipped the setter. Some(false) means
    // getTileForEditing ran, but Tile did not allocate a default-only layer.
    fn write(&self, tile: &mut TileEdit<'_>, u: usize, v: usize, out: i32) -> Result<Option<bool>> {
        if let Some(l) = self.layer {
            let bit = self.limit == 1;
            let out = if bit { i32::from(out != 0) } else { out };
            let mode = self.request.mode.as_str();
            if (mode == "higher"
                && if bit {
                    out == 0
                } else {
                    i32::from(tile.value(l, u, v)) >= out
                })
                || (mode == "lower"
                    && if bit {
                        out != 0
                    } else {
                        i32::from(tile.value(l, u, v)) <= out
                    })
            {
                return Ok(None);
            }
            return Ok(Some(tile.write_script_value(l, u, v, out)?));
        } else {
            let t = Terrain::from_script_index(out)
                .ok_or_else(|| format!("invalid destination value {out}"))?;
            tile.set_terrain(u, v, t.0);
        }
        Ok(Some(true))
    }

    fn ordered_write(
        &self,
        d: &mut Dimension,
        filter: &super::filters::Chain,
        x: i32,
        y: i32,
    ) -> Result<Option<bool>> {
        let Some(value) = self.sample(x, y)? else {
            return Ok(None);
        };
        let strength = filter.strength(Some(FilterSource::Dimension(d)), x, y, 1.0);
        self.filtered_write(d, x, y, value, strength)
    }

    pub(super) fn filtered_write(
        &self,
        d: &mut Dimension,
        x: i32,
        y: i32,
        value: i32,
        strength: f32,
    ) -> Result<Option<bool>> {
        let Some(out) = ScriptFilter::scale_value(strength, value, self.grey, self.layer) else {
            return Ok(None);
        };
        let Some((mut tile, u, v)) = d.edit_at(x, y) else {
            return Ok(None);
        };
        self.write(&mut tile, u, v, out)
    }

    pub fn apply(
        &self,
        d: &mut Dimension,
        filter: &super::filters::Chain,
        events: &Changes,
    ) -> Result<()> {
        let bounds = self.bounds;
        // Keep fallible colour reads and invalid constants on the ordered
        // path so a failure leaves the same partial edits as MappingOp.go().
        if self.parallel_safe {
            // Every mutable filter input is tile-local. Keep the original
            // x-major traversal within a tile, including chunk-sized masks.
            let context = MappingContext::new(d, bounds, filter.needs_target_slopes());
            let raster = self.raster();
            let grid = raster.and_then(|(source, dx, dy)| {
                let (data, stride) = source.byte_grid()?;
                Some(ByteGrid {
                    data,
                    stride,
                    origin: [i64::from(dx), i64::from(dy)],
                })
            });
            let single = grid.and_then(|_| {
                let mut mapped = self
                    .table
                    .iter()
                    .take(256)
                    .enumerate()
                    .filter(|(_, v)| **v != -1);
                let (level, &value) = mapped.next()?;
                mapped.next().is_none().then_some((level as u8, value))
            });
            d.edit_tiles_in_parallel(bounds, |mut tile| -> std::result::Result<(), String> {
                let local = context.tile(tile.x, tile.y);
                let mut changes = None;
                let left = i64::from(tile.x) * 128;
                let top = i64::from(tile.y) * 128;
                let [x1, y1, x2, y2] = bounds.unwrap_or([left, top, left + 128, top + 128]);
                // Preserve x-major order for BIT_PER_CHUNK, whose cells alias.
                let rows = top.max(y1)..(top + 128).min(y2);
                let cols = left.max(x1)..(left + 128).min(x2);
                if rows.is_empty() || cols.is_empty() {
                    return Ok(());
                }
                let width = (cols.end - cols.start) as usize;
                let height = (rows.end - rows.start) as usize;

                // MappingOp takes the destination value from a height map or
                // from layerValue/terrainIndex. Both forms use the same
                // onlyOnBiome/onlyOnTerrain selector. A write cannot change
                // a later cell in either of these per-block selectors.
                enum Values<'a> {
                    Constant(i32),
                    Mapped(ByteGrid<'a>),
                }
                let source = grid.and_then(|g| g.window(cols.start, rows.start, width, height));
                let selected = if let (Some(source), Some((level, value))) = (source, single) {
                    Some((
                        source.columns(level, width, height),
                        Values::Constant(value),
                    ))
                } else if source.is_some() || self.image.is_none() {
                    filter.required_grid(&tile).and_then(|(data, level)| {
                        let selector = ByteGrid {
                            data,
                            stride: SIZE,
                            origin: [left, top],
                        }
                        .window(cols.start, rows.start, width, height)?;
                        let values = source.map_or(Values::Constant(self.constant), Values::Mapped);
                        Some((selector.columns(level, width, height), values))
                    })
                } else {
                    None
                };
                let mut apply = |x: i32, y: i32, value: i32| -> std::result::Result<(), String> {
                    let Some(out) = ScriptFilter::scale_value(
                        filter.strength(Some(FilterSource::Tile(&tile, local)), x, y, 1.0),
                        value,
                        self.grey,
                        self.layer,
                    ) else {
                        return Ok(());
                    };
                    if let Some(changed) = self
                        .write(&mut tile, (x & 127) as usize, (y & 127) as usize, out)
                        .map_err(|e| e.to_string())?
                    {
                        *changes.get_or_insert(0) += u64::from(changed);
                    }
                    Ok(())
                };
                if let Some((bits, values)) = selected {
                    for (u, mut column) in bits.into_iter().take(width).enumerate() {
                        while column != 0 {
                            let v = column.trailing_zeros() as usize;
                            column &= column - 1;
                            let value = match values {
                                Values::Constant(value) => value,
                                Values::Mapped(source) => {
                                    let sample = source.data[v * source.stride + u];
                                    match self.table.get(sample as usize) {
                                        Some(&value) if value != -1 => value,
                                        _ => continue,
                                    }
                                }
                            };
                            apply(
                                (cols.start + u as i64) as i32,
                                (rows.start + v as i64) as i32,
                                value,
                            )?;
                        }
                    }
                } else {
                    let mut levels = [-1; 128];
                    let column = &mut levels[..(rows.end - rows.start) as usize];
                    for x in cols {
                        let x = x as i32;
                        let mapped = raster.is_some_and(|(source, dx, dy)| {
                            source.map_column(
                                x.wrapping_sub(dx),
                                (rows.start as i32).wrapping_sub(dy),
                                &self.table,
                                column,
                            )
                        });
                        for (i, y) in rows.clone().enumerate() {
                            let y = y as i32;
                            let value = if mapped {
                                if column[i] == -1 {
                                    continue;
                                }
                                column[i]
                            } else if let Some(value) =
                                self.sample(x, y).map_err(|e| e.to_string())?
                            {
                                value
                            } else {
                                continue;
                            };
                            apply(x, y, value)?;
                        }
                    }
                }
                if let Some(n) = changes {
                    events.record(tile.x, tile.y, n);
                }
                Ok(())
            })?;
            return Ok(());
        }
        // Dimension setters ignore absent tiles. Iterate existing tiles in
        // vertical strips to preserve the original x-major scan even across seams.
        let mut tiles = d.tiles().map(|t| (t.x, t.y)).collect::<Vec<_>>();
        tiles.sort_unstable();
        for strip in tiles.chunk_by(|a, b| a.0 == b.0) {
            for u in 0..128 {
                let x = strip[0].0 * 128 + u;
                if bounds.is_some_and(|b| i64::from(x) < b[0] || i64::from(x) >= b[2]) {
                    continue;
                }
                for &(_, ty) in strip {
                    let start = i64::from(ty) * 128;
                    let (lo, hi) = bounds.map_or((start, start + 128), |b| {
                        (start.max(b[1]), (start + 128).min(b[3]))
                    });
                    let mut changes = None;
                    for y in lo..hi {
                        match self.ordered_write(d, filter, x, y as i32) {
                            Ok(Some(changed)) => *changes.get_or_insert(0) += u64::from(changed),
                            Ok(None) => (),
                            Err(e) => {
                                if let Some(n) = changes {
                                    events.record(x >> 7, ty, n);
                                }
                                return Err(e);
                            }
                        }
                    }
                    if let Some(n) = changes {
                        events.record(x >> 7, ty, n);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn observe(self, d: &Dimension) -> Observed {
        let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        for tile in d.tiles() {
            let x = i64::from(tile.x) * 128;
            let y = i64::from(tile.y) * 128;
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].min(y);
            bounds[2] = bounds[2].max(x + 128);
            bounds[3] = bounds[3].max(y + 128);
        }
        if let Some([x, y, right, bottom]) = self.bounds {
            bounds = [
                bounds[0].max(x),
                bounds[1].max(y),
                bounds[2].min(right),
                bounds[3].min(bottom),
            ];
        }
        Observed {
            plan: self,
            bounds,
            x: bounds[0],
            y: bounds[1],
        }
    }
}

pub struct Observed {
    pub plan: Plan,
    bounds: [i64; 4],
    x: i64,
    y: i64,
}
impl Observed {
    // MappingOp calls the filter after accepting an input sample, even in
    // gaps between tiles. A script can create the missing tile in that call.
    // Only native filters without side effects may skip those gaps.
    fn next_position(&mut self, skip_missing: Option<&Dimension>) -> Option<(i32, i32)> {
        let [_, top, right, bottom] = self.bounds;
        while self.x < right && top < bottom {
            while self.y < bottom {
                let (x, y) = (self.x as i32, self.y as i32);
                if skip_missing.is_some_and(|d| d.tile(x >> 7, y >> 7).is_none()) {
                    self.y = (self.y | 127) + 1;
                    continue;
                }
                self.y += 1;
                return Some((x, y));
            }
            self.x += 1;
            self.y = top;
        }
        None
    }

    fn next_sample(&mut self, skip_missing: Option<&Dimension>) -> Result<Option<(i32, i32, i32)>> {
        while let Some((x, y)) = self.next_position(skip_missing) {
            if let Some(value) = self.plan.sample(x, y)? {
                return Ok(Some((x, y, value)));
            }
        }
        Ok(None)
    }

    pub(super) fn next_scripted(
        &mut self,
        reader: &rquickjs::Function<'_>,
    ) -> rquickjs::Result<Option<(i32, i32, i32)>> {
        while let Some((x, y)) = self.next_position(None) {
            let plan = &self.plan;
            let colour = !plan.grey;
            let sample: f64 = if let Some(matrix) = &plan.script_transform {
                let point = Heights::transform_point(matrix, x as f32, y as f32);
                if colour {
                    let [u, v] = point.map(|n| (f64::from(n) + 0.5).floor() as i32);
                    reader.call((u, v, true, true))?
                } else {
                    let [u, v] = point;
                    reader.call((u, v, false, true))?
                }
            } else {
                let [dx, dy] = plan.request.shift;
                reader.call((x.wrapping_sub(dx), y.wrapping_sub(dy), colour, false))?
            };
            let mapped = if colour {
                plan.colours.get(&(sample as u32)).copied()
            } else {
                plan.mapped_level(sample)
            };
            if let Some(value) = mapped {
                return Ok(Some((x, y, value)));
            }
        }
        Ok(None)
    }

    pub(super) fn next_callback(&mut self) -> Result<Option<(i32, i32, i32)>> {
        self.next_sample(None)
    }

    // Release the dimension before the tile listener runs.
    pub fn resume(
        &mut self,
        d: &mut Dimension,
        filter: &super::filters::Chain,
    ) -> Result<Option<(i32, i32, bool)>> {
        while let Some((x, y, value)) = self.next_sample(Some(d))? {
            let strength = filter.strength(Some(FilterSource::Dimension(d)), x, y, 1.0);
            if let Some(changed) = self.plan.filtered_write(d, x, y, value, strength)? {
                return Ok(Some((x >> 7, y >> 7, changed)));
            }
        }
        Ok(None)
    }
}
