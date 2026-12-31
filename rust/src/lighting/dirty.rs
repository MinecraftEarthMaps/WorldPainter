// SPDX-License-Identifier: GPL-3.0-or-later
//! BlockPropertiesCalculator's local passes for an accepted WPObjectFixup.
use super::*;
use std::collections::BTreeMap;

/// Resolve the sparse chunk and section maps once per fixup. Move only the
/// byte array handles. Writes must be visible to the very next column, even
/// when the neighbouring column belongs to a different region.
struct LocalChunk<'a> {
    chunk: &'a mut Chunk,
    sections: Vec<[Option<ByteArray>; 2]>,
    highest_sky: i32,
}

impl<'a> LocalChunk<'a> {
    fn new(chunk: &'a mut Chunk) -> Self {
        let highest_sky = chunk
            .nbt
            .sky_light
            .keys()
            .copied()
            .max()
            .unwrap_or(i32::MIN);
        let sections = ((chunk.min >> 4)..=((chunk.max - 1) >> 4))
            .map(|level| {
                [
                    chunk.nbt.block_light.remove(&level),
                    chunk.nbt.sky_light.remove(&level),
                ]
            })
            .collect();
        Self {
            chunk,
            sections,
            highest_sky,
        }
    }

    #[inline]
    fn nibble(bytes: &ByteArray, offset: usize) -> u8 {
        (bytes[offset >> 1] as u8 >> ((offset & 1) * 4)) & 15
    }

    #[inline]
    fn light(&self, col: usize, z: i32, sky: bool) -> u8 {
        self.read_light(z, sky, |bytes, base| Self::nibble(bytes, base + col))
    }

    #[inline]
    fn read_light(&self, z: i32, sky: bool, read: impl FnOnce(&ByteArray, usize) -> u8) -> u8 {
        if z < self.chunk.min {
            return 0;
        }
        if z >= self.chunk.max {
            return if sky { 15 } else { 0 };
        }
        let level = z >> 4;
        let section = &self.sections[(level - (self.chunk.min >> 4)) as usize];
        if let Some(bytes) = &section[sky as usize] {
            read(bytes, (z as usize & 15) * 256)
        } else if sky && level > self.highest_sky {
            15
        } else {
            0
        }
    }

    fn write(&mut self, col: usize, z: i32, sky: bool, value: u8) -> bool {
        let old = self.light(col, z, sky);
        self.update(col, z, sky, old, value)
    }

    #[inline]
    fn update(&mut self, col: usize, z: i32, sky: bool, old: u8, value: u8) -> bool {
        if old == value {
            return false;
        }
        let level = z >> 4;
        let section = &mut self.sections[(level - (self.chunk.min >> 4)) as usize];
        // MC115 and MC118 initialise only the touched section to its previous
        // implicit light. Gaps below a new highest skylight section become dark.
        let bytes = section[sky as usize].get_or_insert_with(|| {
            ByteArray::new(vec![if sky && old == 15 { -1 } else { 0 }; 2048])
        });
        if sky {
            self.highest_sky = self.highest_sky.max(level);
        }
        let offset = (z as usize & 15) * 128 + (col >> 1);
        let shift = (col & 1) * 4;
        bytes[offset] = ((bytes[offset] as u8 & !(15 << shift)) | (value << shift)) as i8;
        true
    }

    fn set_block(&mut self, col: usize, z: i32, id: MaterialId) {
        let c = &mut self.chunk;
        if z < c.write_limit() {
            c.nbt
                .replace_block(c.min, z, &mut c.columns[col][(z - c.min) as usize], id);
        }
    }
}

impl Drop for LocalChunk<'_> {
    fn drop(&mut self) {
        let first = self.chunk.min >> 4;
        for (i, [block, sky]) in self.sections.drain(..).enumerate() {
            let level = first + i as i32;
            if let Some(bytes) = block {
                self.chunk.nbt.block_light.insert(level, bytes);
            }
            if let Some(bytes) = sky {
                self.chunk.nbt.sky_light.insert(level, bytes);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Column {
    // usize::MAX is a missing neighbour. Reads use slice.get for this case.
    slot: usize,
    col: usize,
}

impl Column {
    fn index(self) -> usize {
        if self.slot == usize::MAX {
            0
        } else {
            1 + self.slot * 256 + self.col
        }
    }

    fn block(self, chunks: &[LocalChunk], z: i32) -> Option<MaterialId> {
        let c = &chunks.get(self.slot)?.chunk;
        c.columns[self.col].get((z - c.min) as usize).copied()
    }

    #[inline]
    fn light(self, chunks: &[LocalChunk], z: i32, sky: bool) -> u8 {
        chunks
            .get(self.slot)
            .map_or(0, |c| c.light(self.col, z, sky))
    }
}

struct Neighbours {
    centre: Column,
    sides: [Column; 4],
}

impl Neighbours {
    /// Iterate in WorldPainter's X-major order. Column storage is Y-major.
    fn columns(slot: usize, [w, e, n, s]: [usize; 4]) -> Vec<Self> {
        let column = |slot, x: usize, y: usize| Column {
            slot,
            col: x % 16 + 16 * (y % 16),
        };
        (0..16)
            .flat_map(|x| {
                (0..16).map(move |y| {
                    let centre = column(slot, x, y);
                    let sides = [
                        column(if x == 0 { w } else { slot }, x + 15, y),
                        column(if x == 15 { e } else { slot }, x + 1, y),
                        column(if y == 0 { n } else { slot }, x, y + 15),
                        column(if y == 15 { s } else { slot }, x, y + 1),
                    ];
                    Self { centre, sides }
                })
            })
            .collect()
    }

    #[inline]
    fn surrounding(&self, chunks: &[LocalChunk], z: i32, sky: bool, loss: u8) -> u8 {
        let mut best = self.centre.light(chunks, z + 1, sky);
        let col = self.centre.col;
        if best == 15 {
            return best.saturating_sub(loss.max(1));
        }
        if (16..240).contains(&col) && (1..15).contains(&(col & 15)) {
            // Interior columns share a section with all four sides. Resolve
            // it once, using its current implicit light when unallocated.
            let sides = chunks[self.centre.slot].read_light(z, sky, |bytes, base| {
                let at = base + col;
                [at - 1, at + 1, at - 16, at + 16]
                    .into_iter()
                    .map(|i| LocalChunk::nibble(bytes, i))
                    .max()
                    .unwrap()
            });
            best = best.max(sides);
        } else {
            for side in self.sides {
                if best == 15 {
                    break;
                }
                best = best.max(side.light(chunks, z, sky));
            }
        }
        if best < 15 {
            best = best.max(self.centre.light(chunks, z - 1, sky));
        }
        best.saturating_sub(loss.max(1))
    }
}

fn distance(p: &NamedPalette, id: MaterialId) -> Option<u8> {
    p.state(id)
        .split(['[', ',', ']'])
        .find_map(|s| s.strip_prefix("distance=")?.parse().ok())
}

impl BlockPropertiesCalculator {
    pub(crate) fn enabled(&self) -> bool {
        self.sky || self.block || self.distance
    }

    pub fn after_object(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        [x0, y0, x1, y1]: [i32; 4],
        bottom: i32,
        top: i32,
    ) -> Result<()> {
        let Some(c) = r.chunks.values().next() else {
            return Ok(());
        };
        let (min, max) = (c.min, c.max);
        // WP expands the post-processing bounds vertically by one, then
        // includes another four blocks below the object for uneven terrain.
        let low = bottom.saturating_sub(5).clamp(min, max - 1);
        let end = top.saturating_add(2).min(max);
        if end <= low {
            return Ok(());
        }
        let mut variants = LeafVariants::default();
        // The same leaf state is read many times in the six-neighbour
        // sweeps. Palette IDs are stable throughout this fixup.
        let mut distances = vec![None; p.state_count()];
        let mut leaf_distance = |p: &NamedPalette, id: MaterialId| {
            // Resolving a leaf variant can grow the palette during the pass.
            if id as usize >= distances.len() {
                distances.resize(p.state_count(), None);
            }
            *distances[id as usize].get_or_insert_with(|| distance(p, id))
        };
        // One cardinal neighbour on each side is enough for both light
        // and leaf distances. Keep absent chunks dark, including at edges.
        let mut slots = BTreeMap::new();
        let mut chunks = Vec::new();
        let mut heights = BTreeMap::new();
        for (&key, c) in r.chunks.range_mut((x0 - 1, i32::MIN)..=(x1 + 1, i32::MAX)) {
            if !(y0 - 1..=y1 + 1).contains(&key.1) {
                continue;
            }
            if (x0..=x1).contains(&key.0) && (y0..=y1).contains(&key.1) {
                heights.insert(key, self.highest(c, p));
            }
            slots.insert(key, chunks.len());
            chunks.push(LocalChunk::new(c));
        }
        let mut limits = Vec::new();
        for (&(cx, cy), &highest) in &heights {
            let slot = slots[&(cx, cy)];
            let mut limit = highest;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(&h) = heights.get(&(cx + dx, cy + dy)) {
                        limit = limit.max(h);
                    }
                }
            }
            // Empty chunks have no propagation range unless reached by
            // the 15-block halo of a neighbouring occupied chunk.
            if limit >= min {
                let sides = [(cx - 1, cy), (cx + 1, cy), (cx, cy - 1), (cx, cy + 1)]
                    .map(|k| slots.get(&k).copied().unwrap_or(usize::MAX));
                limits.push((
                    slot,
                    Neighbours::columns(slot, sides),
                    (limit + 15).min(max - 1),
                ));
            }
            // Java firstPass includes the upper boundary, while secondPass
            // and finalise use the exclusive upper bound of the box.
            let start = highest.min(end);
            let c = &mut chunks[slot];
            for x in 0..16 {
                for y in 0..16 {
                    let col = x + 16 * y;
                    let mut above = c.light(col, start + 1, true);
                    for z in (low..=start).rev() {
                        let mut id = c.chunk.columns[col][(z - min) as usize];
                        if self.distance && p.properties(id).leaf {
                            id = variants.get(p, id, UNSET_LEAF)?;
                            c.set_block(col, z, id);
                        }
                        let props = p.properties(id);
                        if self.sky {
                            let loss = self.opacity(props);
                            if above != 15 || loss != 0 {
                                above = above.saturating_sub(loss.max(1));
                            }
                            c.write(col, z, true, above);
                        }
                        if self.block {
                            c.write(col, z, false, props.block_light);
                        }
                    }
                }
            }
        }

        // First pass installed every emitter. If no block light exists
        // even in the surrounding chunks, all neighbour maxima stay zero.
        let spread_block = self.block
            && chunks
                .iter()
                .any(|c| c.sections.iter().any(|section| section[0].is_some()));
        let (mut from, mut to) = (low, end - 1);
        let mut active = Sweep::new(1 + chunks.len() * 256);
        loop {
            active.begin(from, to);
            let (mut first, mut last) = (max, min - 1);
            for (slot, columns, limit) in &limits {
                let slot = *slot;
                for near in columns {
                    let col = near.centre.col;
                    let index = near.centre.index();
                    let mut scan = active.column(index, *limit);
                    while let Some(z) = scan.next_level() {
                        let id = chunks[slot].chunk.columns[col][(z - min) as usize];
                        let mut props = p.properties(id);
                        let mut changed = false;
                        if self.distance && props.leaf {
                            let old = leaf_distance(p, id).unwrap_or(8);
                            let mut d = old;
                            // Keep LEAF_OFFSETS order, including the early exit at a log.
                            let [west, east, north, south] = near.sides;
                            for (neighbour, h) in [
                                (south, z),
                                (west, z),
                                (near.centre, z - 1),
                                (east, z),
                                (near.centre, z + 1),
                                (north, z),
                            ] {
                                let candidate = match neighbour.block(&chunks, h) {
                                    Some(n) if p.properties(n).sustains_leaves => 1,
                                    Some(n) if p.properties(n).leaf => {
                                        leaf_distance(p, n).map_or(7, |v| v.saturating_add(1))
                                    }
                                    _ => 7,
                                };
                                d = d.min(candidate);
                                if d == 1 {
                                    break;
                                }
                            }
                            if d != old {
                                let updated = variants.get(p, id, d)?;
                                chunks[slot].set_block(col, z, updated);
                                props = p.properties(updated);
                                changed = true;
                            }
                        }
                        let loss = self.opacity(props);
                        if self.sky {
                            let old = chunks[slot].light(col, z, true);
                            let v = if loss == 15 {
                                0
                            } else if old == 15
                                || (!self.numbered
                                    && props.water
                                    && chunks[slot].light(col, z + 1, true) == 15
                                    && near
                                        .centre
                                        .block(&chunks, z + 1)
                                        .is_none_or(|n| p.properties(n).empty))
                            {
                                15
                            } else {
                                near.surrounding(&chunks, z, true, loss)
                            };
                            let highest = chunks[slot].highest_sky;
                            if chunks[slot].update(col, z, true, old, v) {
                                if chunks[slot].highest_sky > highest.saturating_add(1) {
                                    active.invalidate(&mut scan);
                                }
                                changed = true;
                            }
                        }
                        if spread_block {
                            let old = chunks[slot].light(col, z, false);
                            let v = if loss != 15 {
                                old.max(near.surrounding(&chunks, z, false, loss))
                            } else if props.block_light > 0 {
                                old
                            } else {
                                0
                            };
                            changed |= chunks[slot].update(col, z, false, old, v);
                        }
                        if changed {
                            scan.changed(z);
                        }
                    }
                    let changes = scan.changes;
                    if changes.low <= changes.high {
                        first = first.min(changes.low);
                        last = last.max(changes.high);
                        active.finish(index, near.sides.map(Column::index), changes);
                    }
                }
            }
            if first > last {
                break;
            }
            from = (first - 1).max(min);
            to = (last + 1).min(max - 1);
        }
        if !self.remove && !self.sky {
            return Ok(());
        }
        for (slot, columns, limit) in limits {
            for near in columns {
                let col = near.centre.col;
                for z in (low..=limit.min(end - 1)).rev() {
                    let id = chunks[slot].chunk.columns[col][(z - min) as usize];
                    let props = p.properties(id);
                    if self.remove
                        && props.leaf
                        && leaf_distance(p, id).is_some_and(|v| v > 6)
                        && !persistent(p, id)
                    {
                        chunks[slot].set_block(col, z, p.materials().air);
                        if self.sky && chunks[slot].light(col, z, true) < 15 {
                            let v = near.surrounding(&chunks, z, true, 0);
                            chunks[slot].write(col, z, true, v);
                        }
                        if spread_block {
                            let v = near.surrounding(&chunks, z, false, 0);
                            chunks[slot].write(col, z, false, v);
                        }
                    } else if self.sky && props.receives_light {
                        let above = chunks[slot].light(col, z + 1, true);
                        chunks[slot].write(
                            col,
                            z,
                            true,
                            if above == 15 {
                                15
                            } else {
                                above.saturating_sub(1)
                            },
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
