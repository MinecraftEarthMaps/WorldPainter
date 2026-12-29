// SPDX-License-Identifier: GPL-3.0-or-later
//! BlockPropertiesCalculator for WorldPainter block-based platforms.
//! Propagate from changed cells instead of rescanning the entire dirty volume.
mod dirty;
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, TerrainPalette},
    export::Region,
    materials::NamedPalette,
    object_stream::{Handle, Stream},
};
use fastnbt::ByteArray;
use std::collections::{HashMap, VecDeque};

pub struct BlockPropertiesCalculator {
    numbered: bool,
    sky: bool,
    block: bool,
    distance: bool,
    remove: bool,
}
impl BlockPropertiesCalculator {
    pub fn load(s: &Stream, dimension: Handle) -> Self {
        let h = s.reference(dimension, "exportSettings");
        let calculate = |key| s.int(h, "version", 0) < 1 || s.int(h, key, 1) != 0;
        Self {
            numbered: false,
            sky: calculate("calculateSkyLight"),
            block: calculate("calculateBlockLight"),
            distance: calculate("calculateLeafDistance"),
            remove: s.int(h, "removeFloatingLeaves", 0) != 0,
        }
    }
    pub(crate) fn numbered(mut self, enabled: bool) -> Self {
        self.numbered = enabled;
        if enabled {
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
    pub fn calculate(&self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        if self.distance {
            self.leaves(r, p)?;
        }
        if self.sky || self.block {
            self.light(r, p)?;
        }
        Ok(())
    }
    fn leaves(&self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        let mut leaves = HashMap::new();
        let mut queue = VecDeque::new();
        for (&(cx, cy), chunk) in &r.chunks {
            for (i, column) in chunk.columns.iter().enumerate() {
                let (x, y) = (cx * 16 + (i % 16) as i32, cy * 16 + (i / 16) as i32);
                for (j, &id) in column.iter().enumerate() {
                    if !p.properties(id).leaf {
                        continue;
                    }
                    let z = chunk.min + j as i32;
                    let supported = self.distance
                        && neighbours(x, y, z).iter().any(|&(u, v, h)| {
                            r.block(u, v, h)
                                .is_some_and(|b| p.properties(b).sustains_leaves)
                        });
                    if supported {
                        queue.push_back((x, y, z));
                    }
                    leaves.insert((x, y, z), (id, if supported { 1 } else { 7 }));
                }
            }
        }
        while let Some(pos) = queue.pop_front() {
            let distance = leaves[&pos].1 + 1;
            if distance >= 7 {
                continue;
            }
            for near in neighbours(pos.0, pos.1, pos.2) {
                if let Some((_, d)) = leaves.get_mut(&near) {
                    if *d > distance {
                        *d = distance;
                        queue.push_back(near);
                    }
                }
            }
        }
        let mut cache = HashMap::new();
        for ((x, y, z), (id, d)) in leaves {
            let new = if let Some(&v) = cache.get(&(id, d)) {
                v
            } else {
                let v = if self.remove && d > 6 && !p.state(id).contains("persistent=true") {
                    p.materials().air
                } else {
                    p.with_property(id, "distance", &d.to_string())?
                };
                cache.insert((id, d), v);
                v
            };
            r.set_block(x, y, z, new);
        }
        Ok(())
    }
    // Chunk.getHighestNonAirBlock compares against AIR itself. Cave air,
    // void air and other empty materials still count in named chunks.
    fn highest(&self, c: &Chunk, p: &NamedPalette) -> i32 {
        c.columns
            .iter()
            .filter_map(|col| {
                col.iter().rposition(|&id| {
                    if self.numbered && p.numbered() {
                        p.numbers()[id as usize].is_some_and(|n| (n >> 4) as u8 != 0)
                    } else {
                        id != p.materials().air
                    }
                })
            })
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

    fn light(&self, r: &mut Region, p: &NamedPalette) -> Result<()> {
        let Some(first) = r.chunks.values().next() else {
            return Ok(());
        };
        let height = (first.max - first.min) as usize;
        if height % 16 != 0 || first.min % 16 != 0 {
            return Err("non-section-aligned lighting range".into());
        }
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
        let mut opacity = vec![15u8; count * stride];
        let mut daylight = vec![height + 1; count];
        let mut light = vec![0u8; count * stride];
        let mut sources = VecDeque::new();
        for (&(cx, cy), c) in &mut r.chunks {
            let start = positions[&(cx, cy)];
            // firstPass starts at the top of the highest occupied section.
            // A column that never receives direct sky keeps the chunk high mark.
            let top = if self.numbered && self.sky {
                let highest = self.highest(c, p);
                c.heights.fill(highest.max(c.min));
                ((highest - c.min + 1) as usize).next_multiple_of(16)
            } else {
                height
            };
            for (i, col) in c.columns.iter().enumerate() {
                let index = start + i;
                let base = index * stride;
                let x = 16 * cx + (i % 16) as i32;
                let y = 16 * cy + (i / 16) as i32;
                adjacent[index] = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].map(|(u, v)| {
                    positions
                        .get(&(u >> 4, v >> 4))
                        .map_or(0, |&n| n + ((u & 15) + 16 * (v & 15)) as usize)
                });
                let mut direct = self.sky;
                let mut empty_above = true;
                if self.sky {
                    light[base + height + 1] = 15;
                }
                for (j, &id) in col.iter().enumerate().rev() {
                    let at = base + j + 1;
                    let props = p.properties(id);
                    let water = p.name(id) == "water";
                    let loss = self.opacity(props);
                    opacity[at] = loss.max(1);
                    if direct && (loss == 0 || (!self.numbered && water && empty_above)) {
                        light[at] = 15;
                        daylight[index] = j + 1;
                        if self.numbered && j < top {
                            c.heights[i] = c.min + j as i32;
                        }
                    }
                    direct &= loss == 0;
                    empty_above = props.empty;
                    if self.block && props.block_light > 0 {
                        light[at] |= props.block_light << 4;
                        sources.push_back(at);
                    }
                }
            }
        }
        if self.sky {
            for i in 1..count {
                // Only the edges of directly sunlit columns can illuminate a shadow.
                let edge = adjacent[i]
                    .iter()
                    .filter(|&&j| j != 0)
                    .map(|&j| daylight[j])
                    .max()
                    .unwrap_or(0);
                for h in daylight[i]..edge.max(daylight[i] + 1).min(height + 2) {
                    sources.push_back(i * stride + h);
                }
            }
        }
        while let Some(at) = sources.pop_front() {
            let value = light[at];
            let (sky, block) = (value & 15, value >> 4);
            let (i, h) = (at / stride, at % stride);
            let [a, b, c, d] = adjacent[i].map(|n| n * stride + h);
            for next in [at - 1, at + 1, a, b, c, d] {
                let loss = opacity.get(next).copied().unwrap_or(15);
                if loss == 15 {
                    continue;
                }
                let old = light[next];
                let ns = (old & 15).max(sky.saturating_sub(loss));
                let nb = (old >> 4).max(block.saturating_sub(loss));
                let new = ns | (nb << 4);
                if new != old {
                    light[next] = new;
                    if ns > 1 || nb > 1 {
                        sources.push_back(next);
                    }
                }
            }
        }
        for (&coords, c) in &mut r.chunks {
            if (coords.0 >> 5, coords.1 >> 5) != r.coords {
                continue;
            }
            let start = positions[&coords];
            let mut above = true;
            for section in (0..height / 16).rev() {
                let mut sky = vec![0i8; 2048];
                let mut block = vec![0i8; 2048];
                for (i, col) in c.columns.iter().enumerate() {
                    let base = (start + i) * stride;
                    for j in (0..16).rev() {
                        let h = section * 16 + j;
                        let at = base + h + 1;
                        if self.sky && p.properties(col[h]).receives_light {
                            let top = light[at + 1] & 15;
                            light[at] = (light[at] & 240)
                                | if top == 15 { 15 } else { top.saturating_sub(1) };
                        }
                        let index = j * 128 + i / 2;
                        let shift = (i & 1) * 4;
                        sky[index] |= ((light[at] & 15) << shift) as i8;
                        block[index] |= ((light[at] >> 4) << shift) as i8;
                    }
                }
                let level = c.min / 16 + section as i32;
                if self.sky && sky.iter().any(|&v| v != if above { -1 } else { 0 }) {
                    c.nbt.sky_light.insert(level, ByteArray::new(sky));
                    above = false;
                }
                if self.block && block.iter().any(|&v| v != 0) {
                    c.nbt.block_light.insert(level, ByteArray::new(block));
                }
            }
        }
        Ok(())
    }
}
fn neighbours(x: i32, y: i32, z: i32) -> [(i32, i32, i32); 6] {
    [
        (x - 1, y, z),
        (x + 1, y, z),
        (x, y - 1, z),
        (x, y + 1, z),
        (x, y, z - 1),
        (x, y, z + 1),
    ]
}
