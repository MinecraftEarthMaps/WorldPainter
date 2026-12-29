// SPDX-License-Identifier: GPL-3.0-or-later
//! Deferred WPObject placement order determines which overlapping objects
//! survive the second collision check. Keep candidate order within each region.
use super::{point_order, Coordinates};
use crate::{anvil::Result, objects::layer::ObjectFixup};
use std::collections::BTreeMap;

type Batch = Vec<(Coordinates, Vec<ObjectFixup>)>;

pub(super) enum Queue {
    Neighbours {
        sequence: BTreeMap<Coordinates, usize>,
        batches: BTreeMap<usize, Batch>,
        waiting: point_order::Table,
    },
    Global {
        last: usize,
        pending: Batch,
    },
}

impl Queue {
    pub(super) fn new(order: &[Coordinates], global: bool) -> Self {
        if global {
            Self::Global {
                last: order.len().saturating_sub(1),
                pending: Vec::new(),
            }
        } else {
            Self::Neighbours {
                sequence: order
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, k)| (k, i))
                    .collect(),
                batches: BTreeMap::new(),
                waiting: point_order::Table::new(),
            }
        }
    }

    pub(super) fn push(
        &mut self,
        index: usize,
        coords: Coordinates,
        jobs: Vec<ObjectFixup>,
        limits: (i32, i32),
    ) -> Result<()> {
        match self {
            Self::Global { pending, .. } => pending.push((coords, jobs)),
            Self::Neighbours {
                sequence,
                batches,
                waiting,
            } => {
                let (rx, rz) = coords;
                // Wait for the eight scheduled neighbours. A displaced or oversized
                // object may also need chunks beyond that ring for light samples.
                let mut ready = index;
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        if let Some(&i) = sequence.get(&(rx + dx, rz + dy)) {
                            ready = ready.max(i);
                        }
                    }
                }
                for job in &jobs {
                    // A displaced entity may depend on a region beyond both
                    // the neighbour ring and the object's lighting samples.
                    for (cx, cy) in job.entity_chunks(limits) {
                        if let Some(&i) = sequence.get(&(cx >> 5, cy >> 5)) {
                            ready = ready.max(i);
                        }
                    }
                    let (lo, hi) = job.bounds()?;
                    let [a, b] = [lo[0], lo[1]].map(|v| v.saturating_sub(17) >> 9);
                    let [c, d] = [hi[0], hi[1]].map(|v| v.saturating_add(17) >> 9);
                    if a < rx - 1 || b < rz - 1 || c > rx + 1 || d > rz + 1 {
                        for (&(_, y), &i) in sequence.range((a, i32::MIN)..=(c, i32::MAX)) {
                            if (b..=d).contains(&y) {
                                ready = ready.max(i);
                            }
                        }
                    }
                }
                waiting.insert(coords);
                batches.entry(ready).or_default().push((coords, jobs));
            }
        }
        Ok(())
    }

    pub(super) fn release(&mut self, index: usize) -> Option<Batch> {
        match self {
            Self::Global { last, pending } => {
                // MC Earth Maps suppresses performFixupsIfNecessary, then
                // WorldPainterSupport.orderedFixups compares Point.y before x.
                if index != *last || pending.is_empty() {
                    return None;
                }
                let mut ready = std::mem::take(pending);
                ready.sort_unstable_by_key(|&((x, z), _)| (z, x));
                Some(ready)
            }
            Self::Neighbours {
                batches, waiting, ..
            } => {
                let mut ready = batches.remove(&index)?;
                waiting.drain_ready(&mut ready);
                Some(ready)
            }
        }
    }
}

// AbstractWorldExporter.performFixups opens one CachingMinecraftWorld for the
// entire released map. Keep dirty owner chunks live across region boundaries.
// The Rust renderer borrows whole windows, so pin one object's complete
// footprint through collision, frost and lighting, then trim to 512 chunks.
pub(super) struct Cache {
    pub window: super::Region,
    dirty: std::collections::HashSet<Coordinates>,
    used: std::collections::HashMap<Coordinates, u64>,
    ages: std::collections::BTreeSet<(u64, Coordinates)>,
    tick: u64,
}
impl Cache {
    pub(super) fn new() -> Self {
        Self {
            window: super::Region::new((0, 0)),
            dirty: Default::default(),
            used: Default::default(),
            ages: Default::default(),
            tick: 0,
        }
    }

    pub(super) fn finish_job(
        &mut self,
        store: &mut super::store::Store,
        [x0, z0, x1, z1]: [i32; 4],
        margin: i32,
        entities: &std::collections::BTreeSet<Coordinates>,
        placed: bool,
    ) -> Result<()> {
        let mut visit = |key, edit| {
            if placed && edit {
                self.dirty.insert(key);
            }
            self.tick += 1;
            if let Some(last) = self.used.insert(key, self.tick) {
                self.ages.remove(&(last, key));
            }
            self.ages.insert((self.tick, key));
        };
        for (&(x, z), _) in self
            .window
            .chunks
            .range((x0 - margin, i32::MIN)..=(x1 + margin, i32::MAX))
        {
            if (z0 - margin..=z1 + margin).contains(&z) {
                visit((x, z), (x0..=x1).contains(&x) && (z0..=z1).contains(&z));
            }
        }
        for &key in entities {
            if self.window.chunks.contains_key(&key) {
                visit(key, true);
            }
        }
        while self.ages.len() > 512 {
            let (_, key) = self.ages.pop_first().unwrap();
            self.used.remove(&key);
            let chunk = self.window.chunks.remove(&key).expect("cached fixup chunk");
            if self.dirty.remove(&key) {
                store.put(chunk)?;
            }
        }
        Ok(())
    }
    pub(super) fn flush(self, store: &mut super::store::Store) -> Result<()> {
        for (key, chunk) in self.window.chunks {
            if self.dirty.contains(&key) {
                store.put(chunk)?;
            }
        }
        Ok(())
    }
}
