// SPDX-License-Identifier: GPL-3.0-or-later
//! BlockPropertiesCalculator for WorldPainter block-based platforms.
//! Java firstPass, ordered secondPass sweeps and finalise over the original dirty box.
mod dirty;
mod gpu;
pub use gpu::warm_up as warm_up_gpu;
mod sweep;
use crate::export::progress::{Pass, Reporter};
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, MaterialId, TerrainPalette},
    export::{Coordinates, Region},
    materials::NamedPalette,
    object_stream::{Handle, Stream},
};
use fastnbt::ByteArray;
use std::collections::HashMap;
use sweep::{Span, Sweep};

// Each column has a sentinel above and below it. One byte stores sky and
// block light, a second stores attenuation and the neighbour information
// used by calculateDistance and calculateSkyLightLevel.
const UNSET_LEAF: u8 = 8;
const LEAF_SLOTS: usize = UNSET_LEAF as usize + 1;
const SUPPORT: u8 = 9;
const EXPOSED_WATER: u8 = 10;

fn persistent(p: &NamedPalette, id: MaterialId) -> bool {
    p.state(id)
        .split(['[', ',', ']'])
        .any(|s| s == "persistent=true")
}

#[derive(Default)]
struct LeafVariants(Vec<[Option<MaterialId>; LEAF_SLOTS]>);
impl LeafVariants {
    fn get(&mut self, p: &mut NamedPalette, id: MaterialId, distance: u8) -> Result<MaterialId> {
        // Palette IDs remain stable as new distance variants are interned.
        if distance > UNSET_LEAF {
            // Script-provided states may contain a nonstandard distance.
            return p.with_property(id, "distance", &distance.to_string());
        }
        let index = id as usize;
        if index >= self.0.len() {
            self.0.resize(p.state_count(), [None; LEAF_SLOTS]);
        }
        if let Some(v) = self.0[index][distance as usize] {
            return Ok(v);
        }
        let v = if distance == UNSET_LEAF {
            if p.state(id)
                .split(['[', ','])
                .any(|s| s.starts_with("distance="))
            {
                p.without_property(id, "distance")?
            } else {
                id
            }
        } else {
            p.with_property(id, "distance", &distance.to_string())?
        };
        self.0[index][distance as usize] = Some(v);
        Ok(v)
    }
}

struct ChunkLimit {
    key: Coordinates,
    start: usize,
    cap: usize,
    // Highest possible block light from this chunk or any neighbour.
    block_cap: Option<usize>,
}

struct LightVolume {
    stride: usize,
    adjacent: Vec<[usize; 4]>,
    light: Vec<u8>,
    cells: Vec<u8>,
    variants: LeafVariants,
    limits: Vec<ChunkLimit>,
    // Levels between the solid base and direct daylight, including leaves.
    sweep_ranges: Vec<Span>,
    low: usize,
    high: usize,
    highest_sky: Vec<Option<usize>>,
    // Inclusive bounds for leaf removal and special sky-light receivers.
    final_ranges: Vec<Span>,
}

pub struct BlockPropertiesCalculator {
    numbered: bool,
    mc_region: bool,
    sky: bool,
    block: bool,
    distance: bool,
    remove: bool,
}
impl BlockPropertiesCalculator {
    pub fn load(s: &Stream, dimension: Handle) -> Self {
        let h = s.reference(dimension, "exportSettings");
        let calculate = |key| s.int(h, "version", 0) < 1 || s.int(h, key, 1) != 0;
        let distance = calculate("calculateLeafDistance");
        Self {
            numbered: false,
            mc_region: false,
            sky: calculate("calculateSkyLight"),
            block: calculate("calculateBlockLight"),
            distance,
            remove: distance && s.int(h, "removeFloatingLeaves", 0) != 0,
        }
    }
    pub(crate) fn for_version(mut self, version: i32) -> Self {
        self.mc_region = version == 0;
        self.numbered = version <= 1343;
        if self.numbered {
            self.distance = false;
            self.remove = false;
        }
        self
    }
    pub(crate) fn with_settings(
        mut self,
        settings: &crate::export_settings::WorldExportSettings,
    ) -> Self {
        use crate::export_settings::Step;
        if settings.skips(Step::Lighting) {
            self.sky = false;
            self.block = false;
        }
        if settings.skips(Step::Leaves) {
            self.distance = false;
            self.remove = false;
        }
        self
    }
    // Chunk.getHighestNonAirBlock compares against AIR itself. Cave air,
    // void air and other empty materials still count in named chunks.
    fn highest(&self, c: &Chunk, p: &NamedPalette) -> i32 {
        c.columns
            .iter()
            .filter_map(|col| p.highest_non_air(col))
            .max()
            .map_or(c.min - 1, |i| c.min + i as i32)
    }

    fn opacity(&self, props: crate::block_properties::Properties) -> u8 {
        if props.opacity == 15 || !props.contains_water {
            props.opacity
        } else if self.numbered {
            3
        } else {
            1
        }
    }

    pub fn calculate(&self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        self.calculate_observed(r, p, Reporter::default())
    }
    pub(crate) fn calculate_observed(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        report: Reporter<'_>,
    ) -> Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let Some(first) = r.chunks.values().next() else {
            return Ok(());
        };
        let height = (first.max - first.min) as usize;
        if height == 0 || height % 16 != 0 || first.min % 16 != 0 {
            return Err("non-section-aligned lighting range".into());
        }
        let nouns = match (self.sky || self.block, self.distance) {
            (true, true) => "lighting and leaf distances",
            (true, false) => "lighting",
            _ => "leaf distances",
        };
        if report.observer.is_some() {
            report.message(Pass::Properties, &format!("Calculating initial {nouns}"))?;
        }
        let mut volume = self.first_pass(r, p, height, report)?;
        if report.observer.is_some() && volume.low <= volume.high {
            report.message(Pass::Properties, &format!("Propagating {nouns}"))?;
        }
        let gpu_enabled = self.sky
            && !self.numbered
            && !self.mc_region
            && report.observer.is_none()
            && std::env::var("MCEM_GPU_LIGHTING").as_deref() == Ok("1");
        if !gpu_enabled || !gpu::propagate(r, p, &mut volume)? {
            self.propagate(r, p, &mut volume, report)?;
        }
        if self.remove || self.sky {
            self.finalise(r, p, &mut volume);
        }
        if self.sky || self.block {
            self.write_sections(r, &volume);
        }
        report.fraction(Pass::Properties, 1.)
    }

    fn first_pass(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        height: usize,
        report: Reporter<'_>,
    ) -> Result<LightVolume> {
        // No sweep can reach above the tallest non-air block plus the
        // 15-block propagation halo. Named formats omit these uniform,
        // fully sunlit sections. Numbered formats explicitly write them.
        let occupied: Vec<_> = r
            .chunks
            .values()
            .map(|c| (self.highest(c, p) - c.min + 1) as usize)
            .collect();
        let height = if self.numbered {
            height
        } else {
            let peak = occupied.iter().copied().max().unwrap_or_default();
            height.min((peak + 15).next_multiple_of(16))
        };
        // Store only existing chunks and pad each column at both ends. Index
        // zero is a sentinel for an absent neighbour, never a source of light.
        let stride = height + 2;
        let positions: HashMap<_, _> = r
            .chunks
            .keys()
            .enumerate()
            .map(|(i, &xy)| (xy, i * 256 + 1))
            .collect();
        let count = positions.len() * 256 + 1;
        let mut adjacent = vec![[0usize; 4]; count];
        let mut cells = vec![1u8; count * stride];
        // Numbered height scans ignore the Add byte. Preserve checks above
        // their reported tops in case those levels contain a sky receiver.
        let full_finalise = self.numbered || p.properties(p.materials().air).receives_light;
        let mut final_ranges = vec![Span::EMPTY; count];
        let opaque: Vec<_> = (0..p.state_count())
            .map(|i| {
                let m = p.properties(i as MaterialId);
                m.opacity == 15
                    && m.block_light == 0
                    && !m.leaf
                    && !m.sustains_leaves
                    && !m.receives_light
                    && !m.water
            })
            .collect();
        let mut variants = LeafVariants::default();
        // MC115/118 allocate a skylight array on the first non-transparent
        // block scanned from above. It remains allocated even if secondPass
        // restores every nibble to 15 (e.g. a flat surface of shallow water).
        let mut highest_sky = vec![None; positions.len()];
        let mut light = vec![0u8; count * stride];
        let mut tops = HashMap::new();
        let mut sweep_ranges = vec![Span::EMPTY; count];
        let (mut low, mut high) = (height - 1, 0usize);
        let mut row = 0;
        let mut emit = |to: i32| -> Result<()> {
            while row < to {
                row += 1;
                report.fraction(Pass::Properties, 0.2 * row as f32 / 34.)?;
            }
            Ok(())
        };
        for ((&(cx, cy), c), span) in r.chunks.iter_mut().zip(occupied) {
            if report.observer.is_some() {
                emit(cx - r.coords.0 * 32 + 1)?;
            }
            let start = positions[&(cx, cy)];
            // firstPass starts at the top of the highest occupied section.
            if self.numbered && self.sky {
                c.heights.fill(c.min + span.saturating_sub(1) as i32);
            }
            let mut emitter = None;
            let top = span.next_multiple_of(16);
            let [west, east, north, south] =
                [(cx - 1, cy), (cx + 1, cy), (cx, cy - 1), (cx, cy + 1)]
                    .map(|key| positions.get(&key).copied());
            for (i, col) in c.columns.iter_mut().enumerate() {
                let index = start + i;
                let base = index * stride;
                // Interior neighbours are contiguous. Only the four edge
                // strips need a different chunk or the missing-column sentinel.
                adjacent[index] = [
                    if i % 16 == 0 {
                        west.map_or(0, |w| w + i + 15)
                    } else {
                        index - 1
                    },
                    if i % 16 == 15 {
                        east.map_or(0, |e| e + i - 15)
                    } else {
                        index + 1
                    },
                    if i < 16 {
                        north.map_or(0, |n| n + i + 240)
                    } else {
                        index - 16
                    },
                    if i >= 240 {
                        south.map_or(0, |s| s + i - 240)
                    } else {
                        index + 16
                    },
                ];
                let mut direct = self.sky;
                let mut empty_above = true;
                if self.sky {
                    // Only MCRegion allocates zero-filled sky above the
                    // first pass. The upper sentinel is daylight everywhere.
                    let first_sky = if self.mc_region { height } else { top };
                    light[base + first_sky + 1..base + stride].fill(15);
                }
                // A solid, non-emitting bottom run has zero light and cannot
                // support leaves. Scan its topmost block normally to close
                // direct skylight and record the highest affected section.
                let bottom = col[..top]
                    .iter()
                    .position(|&id| !opaque[id as usize])
                    .unwrap_or(top)
                    .saturating_sub(1);
                cells[base + 1..base + 1 + bottom].fill(15);
                let mut final_range = Span::EMPTY;
                // In MCRegion the sky above top starts dark. In the other
                // formats it is already full daylight and cannot brighten.
                let mut scan_top = if self.mc_region && self.sky {
                    height as i32 - 1
                } else {
                    -1
                };
                for (j, id) in col[..top].iter_mut().enumerate().skip(bottom).rev() {
                    let at = base + j + 1;
                    if self.distance && p.properties(*id).leaf {
                        *id = variants.get(p, *id, UNSET_LEAF)?;
                        low = low.min(j);
                        high = high.max(j);
                    }
                    let props = p.properties(*id);
                    if props.leaf || props.receives_light {
                        final_range.low = j as i32;
                        final_range.high = final_range.high.max(j as i32);
                    }
                    let loss = self.opacity(props);
                    if (self.sky && loss != 0) || (self.distance && props.leaf) {
                        scan_top = scan_top.max(j as i32);
                    }
                    let kind = if self.distance && props.leaf {
                        UNSET_LEAF
                    } else if self.distance && props.sustains_leaves {
                        SUPPORT
                    } else if self.sky && !self.numbered && props.water && empty_above {
                        EXPOSED_WATER
                    } else {
                        0
                    };
                    cells[at] = (kind << 4) | loss.max(1);
                    if self.sky {
                        if loss < 15 {
                            low = low.min(j);
                        }
                        if loss > 0 {
                            high = high.max(j);
                            if direct {
                                let section = &mut highest_sky[(start - 1) / 256];
                                *section = (*section).max(Some(j / 16));
                            }
                            direct = false;
                        }
                        if direct {
                            light[at] = 15;
                            if self.numbered {
                                c.heights[i] = c.min + j as i32;
                            }
                        }
                        empty_above = props.empty;
                    }
                    if self.block && props.block_light > 0 {
                        low = low.min(j);
                        high = high.max(j);
                        emitter = emitter.max(Some(j));
                        light[at] |= props.block_light << 4;
                    }
                }
                sweep_ranges[index] = Span {
                    low: bottom as i32,
                    high: scan_top,
                };
                final_ranges[index] = if full_finalise {
                    Span {
                        low: 0,
                        high: height as i32 - 1,
                    }
                } else {
                    final_range
                };
            }
            if span > 0 {
                tops.insert((cx, cy), (span - 1, emitter));
            }
        }

        if report.observer.is_some() {
            emit(34)?;
        }
        // setDirtyArea shares each occupied chunk's highest possible
        // affected level with all eight neighbours. BTreeMap supplies the
        // same chunk X then Z iteration order as BlockPropertiesCalculator.
        let mut limits = Vec::new();
        for &(x, y) in r.chunks.keys() {
            let mut cap = None;
            let mut block_cap = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(&(h, emitter)) = tops.get(&(x + dx, y + dy)) {
                        cap = cap.max(Some((h + 15).min(height - 1)));
                        // Every hop loses at least one of 15 levels. Light
                        // cannot cross an entire intervening chunk.
                        block_cap = block_cap.max(emitter.map(|z| z + 14));
                    }
                }
            }
            if let Some(cap) = cap {
                limits.push(ChunkLimit {
                    key: (x, y),
                    start: positions[&(x, y)],
                    cap,
                    block_cap,
                });
            }
        }

        Ok(LightVolume {
            stride,
            adjacent,
            light,
            cells,
            variants,
            sweep_ranges,
            limits,
            low,
            high,
            highest_sky,
            final_ranges,
        })
    }

    fn propagate(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        volume: &mut LightVolume,
        report: Reporter<'_>,
    ) -> Result<()> {
        let LightVolume {
            stride,
            adjacent,
            light,
            cells,
            variants,
            sweep_ranges,
            limits,
            low,
            high,
            ..
        } = volume;
        let stride = *stride;
        let height = stride - 2;
        let (mut from, mut to) = (*low, *high);
        let mut iteration = 0;
        let maximum = if self.sky || self.block { 16. } else { 7. };
        let mut active = Sweep::new(adjacent.len());
        while from <= to {
            active.begin(from as i32, to as i32);
            let (mut first, mut last) = (height, 0usize);
            for limit in limits.iter() {
                let c = r.chunks.get_mut(&limit.key).unwrap();
                let block_top = limit.block_cap.map_or(-1, |z| z as i32);
                for x in 0..16 {
                    for y in 0..16 {
                        let i = x + 16 * y;
                        let index = limit.start + i;
                        let range = sweep_ranges[index];
                        let top = range.high.max(block_top).min(limit.cap as i32);
                        let mut scan = active.column(index, top);
                        let base = index * stride;
                        let [west, east, north, south] = adjacent[index].map(|n| n * stride);
                        while let Some(z) = scan.next_level() {
                            if z < range.low {
                                break;
                            }
                            let j = z as usize;
                            let h = j + 1;
                            let at = base + h;
                            let near = [at + 1, west + h, east + h, north + h, south + h, at - 1];
                            let kind = cells[at] >> 4;
                            let leaf = (1..=UNSET_LEAF).contains(&kind);
                            // Opaque sources already hold their own emission.
                            // Leaf changes still count even with lighting off.
                            if !leaf && (cells[at] & 15 == 15 || (!self.sky && !self.block)) {
                                continue;
                            }
                            let mut changed = false;
                            if leaf && kind > 1 {
                                let mut distance = kind;
                                // calculateDistance checks south, west, below,
                                // east, above and north, stopping at a log.
                                for n in [south + h, west + h, at - 1, east + h, at + 1, north + h]
                                {
                                    let candidate = match cells[n] >> 4 {
                                        SUPPORT => 1,
                                        value @ 1..=7 => value + 1,
                                        _ => 7,
                                    };
                                    distance = distance.min(candidate);
                                    if distance == 1 {
                                        break;
                                    }
                                }
                                if distance != kind {
                                    let id = &mut c.columns[i][j];
                                    *id = variants.get(p, *id, distance)?;
                                    cells[at] =
                                        (distance << 4) | self.opacity(p.properties(*id)).max(1);
                                    changed = true;
                                }
                            }
                            let loss = cells[at] & 15;
                            let old = light[at];
                            if loss == 15 {
                                if changed {
                                    light[at] = if p.properties(c.columns[i][j]).block_light > 0 {
                                        old & 240
                                    } else {
                                        0
                                    };
                                }
                            } else {
                                let sky = if !self.sky {
                                    0
                                } else if old & 15 == 15
                                    || (kind == EXPOSED_WATER && light[at + 1] & 15 == 15)
                                {
                                    15
                                } else {
                                    near.iter()
                                        .map(|&n| light[n] & 15)
                                        .max()
                                        .unwrap()
                                        .saturating_sub(loss)
                                };
                                let block = if z <= block_top {
                                    (old >> 4).max(
                                        near.iter()
                                            .map(|&n| light[n] >> 4)
                                            .max()
                                            .unwrap()
                                            .saturating_sub(loss),
                                    )
                                } else {
                                    0
                                };
                                light[at] = sky | (block << 4);
                            }
                            if changed || light[at] != old {
                                scan.changed(z);
                            }
                        }
                        let changes = scan.changes;
                        if changes.low <= changes.high {
                            first = first.min(changes.low as usize);
                            last = last.max(changes.high as usize);
                            active.finish(index, adjacent[index], changes);
                        }
                    }
                }
            }
            if first > last {
                break;
            }
            iteration += 1;
            report.fraction(Pass::Properties, 0.2 + 0.8 * (iteration as f32 / maximum))?;
            from = first.saturating_sub(1);
            to = (last + 1).min(height - 1);
        }

        Ok(())
    }

    fn finalise(&self, r: &mut Region, p: &NamedPalette, volume: &mut LightVolume) {
        let LightVolume {
            stride,
            adjacent,
            light,
            cells,
            limits,
            low,
            high,
            ..
        } = volume;
        let (stride, low, high) = (*stride, *low, *high);
        // finalise uses the original vertical bounds. Neighbouring
        // removals see the corrected light of earlier cells in this scan.
        for limit in limits.iter() {
            let c = r.chunks.get_mut(&limit.key).unwrap();
            for x in 0..16 {
                for y in 0..16 {
                    let i = x + 16 * y;
                    let index = limit.start + i;
                    let base = index * stride;
                    let range = volume.final_ranges[index];
                    let bottom = range.low.max(low as i32);
                    let top = range.high.min(high.min(limit.cap) as i32);
                    for z in (bottom..=top).rev() {
                        let j = z as usize;
                        let id = &mut c.columns[i][j];
                        let at = base + j + 1;
                        if self.remove && cells[at] >> 4 == 7 && !persistent(p, *id) {
                            c.nbt.mark_removed_block(c.min, c.min + j as i32);
                            *id = p.materials().air;
                            let [a, b, c, d] = adjacent[index].map(|n| n * stride + j + 1);
                            let near = [a, b, c, d, at - 1, at + 1];
                            let sky = if light[at] & 15 == 15 {
                                15
                            } else {
                                near.iter()
                                    .map(|&n| light[n] & 15)
                                    .max()
                                    .unwrap()
                                    .saturating_sub(1)
                            };
                            let block = near
                                .iter()
                                .map(|&n| light[n] >> 4)
                                .max()
                                .unwrap()
                                .saturating_sub(1);
                            light[at] = sky | (block << 4);
                        } else if self.sky && p.properties(*id).receives_light {
                            receive_sky(light, at);
                        }
                    }
                }
            }
        }
    }

    fn write_sections(&self, r: &mut Region, volume: &LightVolume) {
        let stride = volume.stride;
        let height = stride - 2;
        let light = &volume.light;
        for (index, (&coords, c)) in r.chunks.iter_mut().enumerate() {
            let start = index * 256 + 1;
            if (coords.0 >> 5, coords.1 >> 5) != r.coords {
                continue;
            }
            let mut above = true;
            for section in (0..height / 16).rev() {
                let mut sky = vec![0i8; 2048];
                let mut block = vec![0i8; 2048];
                // Two consecutive X columns share a byte in each NBT
                // array. Pack both nibbles together in a single store.
                for pair in 0..128 {
                    let base = (start + 2 * pair) * stride + section * 16 + 1;
                    for j in 0..16 {
                        let a = light[base + j];
                        let b = light[base + stride + j];
                        let index = j * 128 + pair;
                        sky[index] = ((a & 15) | (b << 4)) as i8;
                        block[index] = ((a >> 4) | (b & 240)) as i8;
                    }
                }
                let level = c.min / 16 + section as i32;
                if self.sky
                    && (self.numbered
                        || volume.highest_sky[index] == Some(section)
                        || sky.iter().any(|&v| v != if above { -1 } else { 0 }))
                {
                    c.nbt.sky_light.insert(level, ByteArray::new(sky));
                    above = false;
                }
                if self.block && block.iter().any(|&v| v != 0) {
                    c.nbt.block_light.insert(level, ByteArray::new(block));
                }
            }
        }
    }
}
fn receive_sky(light: &mut [u8], at: usize) {
    let top = light[at + 1] & 15;
    light[at] = (light[at] & 240) | if top == 15 { 15 } else { top.saturating_sub(1) };
}

/// BlockPropertiesCalculator checks neighbours in Minecraft coordinates.
/// Stop at a supporting block for leaves, or the first level 15 for light.
pub const LEAF_OFFSETS: [[i32; 3]; 6] = [
    [0, 0, 1],
    [-1, 0, 0],
    [0, -1, 0],
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, -1],
];
pub const LIGHT_OFFSETS: [[i32; 3]; 6] = [
    [0, 1, 0],
    [-1, 0, 0],
    [1, 0, 0],
    [0, 0, -1],
    [0, 0, 1],
    [0, -1, 0],
];
