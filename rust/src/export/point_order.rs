// SPDX-License-Identifier: GPL-3.0-or-later
//! Point2D.hashCode and the bucket traversal used by WorldPainter's
//! HashSet<Point> and HashMap<Point, ...> during export.
use super::Coordinates;

fn spread((x, y): Coordinates) -> usize {
    let bits = f64::from(x).to_bits() ^ f64::from(y).to_bits().wrapping_mul(31);
    let hash = (bits ^ (bits >> 32)) as u32;
    (hash ^ (hash >> 16)) as usize
}

// A HashMap does not shrink on removal. Before it reaches 64 buckets,
// inserting the ninth entry in a chain grows the table instead of creating
// a tree. Keep counts at the two small capacities so a resize is cheap.
#[derive(Clone)]
pub(crate) struct Table {
    size: usize,
    capacity: usize,
    small: [usize; 32],
}
impl Table {
    pub(crate) fn new() -> Self {
        Self {
            size: 0,
            capacity: 16,
            small: [0; 32],
        }
    }
    pub(crate) fn insert(&mut self, point: Coordinates) {
        self.size += 1;
        if self.capacity < 64 {
            let i = spread(point) & 31;
            self.small[i] += 1;
            let count = if self.capacity == 16 {
                self.small[i] + self.small[i ^ 16]
            } else {
                self.small[i]
            };
            if count > 8 {
                self.capacity *= 2;
            }
        }
        if self.size > self.capacity * 3 / 4 {
            self.capacity *= 2;
        }
    }
    pub(crate) fn remove(&mut self, point: Coordinates) {
        self.size -= 1;
        if self.capacity < 64 {
            self.small[spread(point) & 31] -= 1;
        }
    }
    pub(crate) fn sort(&self, points: &mut [Coordinates]) {
        points.sort_by_key(|&p| self.bucket(p));
    }
    fn bucket(&self, point: Coordinates) -> usize {
        spread(point) & (self.capacity - 1)
    }
    // AbstractWorldExporter drains the ready entries of the long-lived
    // fixups map into a new HashMap, then traverses that map to place them.
    pub(super) fn drain_ready<T>(&mut self, ready: &mut [(Coordinates, T)]) {
        ready.sort_by_key(|&(point, _)| self.bucket(point));
        let mut released = Self::new();
        for &(point, _) in ready.iter() {
            self.remove(point);
            released.insert(point);
        }
        ready.sort_by_key(|&(point, _)| released.bucket(point));
    }
}

pub(crate) fn sort(points: &mut [Coordinates]) {
    sort_with_capacity(points, 16);
}

// HashSet(Collection) starts with a HashMap sized for at least twelve
// entries, with the source key set supplying the insertion order.
pub(crate) fn sort_copy(points: &mut [Coordinates]) {
    let capacity = (points.len().max(12) * 4).div_ceil(3).next_power_of_two();
    sort_with_capacity(points, capacity);
}

// HashSet.readObject sizes its backing map from the serialized count.
// Unlike a default-constructed HashSet this can start below 16 buckets.
pub(crate) fn sort_saved(points: &mut [Coordinates]) {
    let size = (points.len() * 4 / 3).max(1).next_power_of_two();
    sort_with_capacity(points, size);
}

fn sort_with_capacity(points: &mut [Coordinates], capacity: usize) {
    let mut table = Table {
        capacity,
        ..Table::new()
    };
    for &point in points.iter() {
        table.insert(point);
    }
    points.sort_by_key(|&point| table.bucket(point));
}
