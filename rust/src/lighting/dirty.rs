// SPDX-License-Identifier: GPL-3.0-or-later
//! BlockPropertiesCalculator's local passes for an accepted WPObjectFixup.
use super::*;
use crate::chunk_factory::MaterialId;
use std::collections::BTreeMap;

type Pos = (i32, i32, i32);

fn nibble((x, y, z): Pos) -> (usize, usize) {
    (
        ((z & 15) * 128 + (y & 15) * 8 + (x & 15) / 2) as usize,
        ((x & 1) * 4) as usize,
    )
}

fn read(r: &Region, pos: Pos, sky: bool) -> u8 {
    let (x, y, z) = pos;
    let Some(c) = r.chunks.get(&(x >> 4, y >> 4)) else {
        return 0;
    };
    if z < c.min {
        return 0;
    }
    if z >= c.max {
        return if sky { 15 } else { 0 };
    }
    let map = if sky {
        &c.nbt.sky_light
    } else {
        &c.nbt.block_light
    };
    let level = z >> 4;
    if let Some(bytes) = map.get(&level) {
        let (i, shift) = nibble(pos);
        (bytes[i] as u8 >> shift) & 15
    } else if sky && !map.keys().any(|&k| k > level) {
        15
    } else {
        0
    }
}

fn write(r: &mut Region, pos: Pos, sky: bool, value: u8) -> bool {
    let old = read(r, pos, sky);
    if old == value {
        return false;
    }
    let (x, y, z) = pos;
    let c = r.chunks.get_mut(&(x >> 4, y >> 4)).unwrap();
    let map = if sky {
        &mut c.nbt.sky_light
    } else {
        &mut c.nbt.block_light
    };
    let level = z >> 4;
    // MC115 and MC118 initialise only the touched section to its previous
    // implicit light. Gaps below a new highest skylight section become dark.
    let bytes = map
        .entry(level)
        .or_insert_with(|| ByteArray::new(vec![if sky && old == 15 { -1 } else { 0 }; 2048]));
    let (i, shift) = nibble(pos);
    bytes[i] = ((bytes[i] as u8 & !(15 << shift)) | (value << shift)) as i8;
    true
}

fn distance(p: &NamedPalette, id: MaterialId) -> Option<u8> {
    p.state(id)
        .split(['[', ',', ']'])
        .find_map(|s| s.strip_prefix("distance=")?.parse().ok())
}

fn surrounding(r: &Region, (x, y, z): Pos, sky: bool, loss: u8) -> u8 {
    let mut best = 0;
    for [dx, dh, dy] in LIGHT_OFFSETS {
        best = best.max(read(r, (x + dx, y + dy, z + dh), sky));
        if best == 15 {
            break;
        }
    }
    best.saturating_sub(loss.max(1))
}

impl BlockPropertiesCalculator {
    pub(crate) fn enabled(&self) -> bool {
        self.sky || self.block || self.distance
    }

    pub fn for_fixup(
        version: i32,
        sky: bool,
        block: bool,
        distance: bool,
        remove: bool,
    ) -> Option<Self> {
        let calc = Self {
            numbered: false,
            mc_region: false,
            sky,
            block,
            distance,
            remove: distance && remove,
        }
        .for_version(version);
        calc.enabled().then_some(calc)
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
        let mut distances = HashMap::new();
        let mut leaf_distance = |p: &NamedPalette, id: MaterialId| {
            *distances.entry(id).or_insert_with(|| distance(p, id))
        };
        let mut heights = BTreeMap::new();
        for (&key, c) in r.chunks.range((x0, i32::MIN)..=(x1, i32::MAX)) {
            if !(y0..=y1).contains(&key.1) {
                continue;
            }
            let highest = self.highest(c, p);
            heights.insert(key, highest);
        }
        let mut limits = Vec::new();
        for (&(cx, cy), &highest) in &heights {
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
                limits.push((cx, cy, (limit + 15).min(max - 1)));
            }
            // Java firstPass includes the upper boundary, while secondPass
            // and finalise use the exclusive upper bound of the box.
            let start = highest.min(end);
            for x in cx * 16..=cx * 16 + 15 {
                for y in cy * 16..=cy * 16 + 15 {
                    let mut above = read(r, (x, y, start + 1), true);
                    for z in (low..=start).rev() {
                        let pos = (x, y, z);
                        let mut id = r.block(x, y, z).unwrap();
                        if self.distance && p.properties(id).leaf {
                            id = variants.get(p, id, UNSET_LEAF)?;
                            r.set_block(x, y, z, id);
                        }
                        let props = p.properties(id);
                        if self.sky {
                            let loss = self.opacity(props);
                            if above != 15 || loss != 0 {
                                above = above.saturating_sub(loss.max(1));
                            }
                            write(r, pos, true, above);
                        }
                        if self.block {
                            write(r, pos, false, props.block_light);
                        }
                    }
                }
            }
        }

        let (mut from, mut to) = (low, end - 1);
        loop {
            let (mut first, mut last) = (max, min - 1);
            for &(cx, cy, limit) in &limits {
                for x in cx * 16..=cx * 16 + 15 {
                    for y in cy * 16..=cy * 16 + 15 {
                        for z in (from..=to.min(limit)).rev() {
                            let pos = (x, y, z);
                            let id = r.block(x, y, z).unwrap();
                            let mut props = p.properties(id);
                            let mut changed = false;
                            if self.distance && props.leaf {
                                let old = leaf_distance(p, id).unwrap_or(8);
                                let mut d = old;
                                for [dx, dh, dy] in LEAF_OFFSETS {
                                    let candidate = match r.block(x + dx, y + dy, z + dh) {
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
                                    r.set_block(x, y, z, updated);
                                    props = p.properties(updated);
                                    changed = true;
                                }
                            }
                            let loss = self.opacity(props);
                            if self.sky {
                                let v = if loss == 15 {
                                    0
                                } else if read(r, pos, true) == 15
                                    || (!self.numbered
                                        && p.name(id) == "water"
                                        && read(r, (x, y, z + 1), true) == 15
                                        && r.block(x, y, z + 1)
                                            .is_none_or(|n| p.properties(n).empty))
                                {
                                    15
                                } else {
                                    surrounding(r, pos, true, loss)
                                };
                                changed |= write(r, pos, true, v);
                            }
                            if self.block {
                                let old = read(r, pos, false);
                                let v = if loss != 15 {
                                    old.max(surrounding(r, pos, false, loss))
                                } else if props.block_light > 0 {
                                    old
                                } else {
                                    0
                                };
                                changed |= write(r, pos, false, v);
                            }
                            if changed {
                                first = first.min(z);
                                last = last.max(z);
                            }
                        }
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
        for (cx, cy, limit) in limits {
            for x in cx * 16..=cx * 16 + 15 {
                for y in cy * 16..=cy * 16 + 15 {
                    for z in (low..=limit.min(end - 1)).rev() {
                        let pos = (x, y, z);
                        let id = r.block(x, y, z).unwrap();
                        let props = p.properties(id);
                        if self.remove
                            && props.leaf
                            && leaf_distance(p, id).is_some_and(|v| v > 6)
                            && !persistent(p, id)
                        {
                            r.set_block(x, y, z, p.materials().air);
                            if self.sky && read(r, pos, true) < 15 {
                                write(r, pos, true, surrounding(r, pos, true, 0));
                            }
                            if self.block {
                                write(r, pos, false, surrounding(r, pos, false, 0));
                            }
                        } else if self.sky && props.receives_light {
                            let above = read(r, (x, y, z + 1), true);
                            write(
                                r,
                                pos,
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
        }
        Ok(())
    }
}

impl Chunk {
    /// Script worlds supply explicit light levels, including under gaps between
    /// nonempty sections. Store each section even when all samples are dark.
    pub fn import_light(&mut self, pos: (i32, i32, i32), light: u8) {
        let (i, shift) = nibble(pos);
        for (map, value) in [
            (&mut self.nbt.sky_light, light >> 4),
            (&mut self.nbt.block_light, light & 15),
        ] {
            let bytes = map
                .entry(pos.2 >> 4)
                .or_insert_with(|| ByteArray::new(vec![0; 2048]));
            bytes[i] = ((bytes[i] as u8 & !(15 << shift)) | (value << shift)) as i8;
        }
    }
}
impl Region {
    pub fn packed_light(&self, pos: (i32, i32, i32)) -> u8 {
        (read(self, pos, true) << 4) | read(self, pos, false)
    }
}
