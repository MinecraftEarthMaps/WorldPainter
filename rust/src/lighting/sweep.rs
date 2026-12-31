// SPDX-License-Identifier: GPL-3.0-or-later
//! Conservative per-column bounds for WorldPainter's ordered second pass.
//! Each calculation reads its own cell and the six face neighbours. A cell
//! already evaluated can only change after one of those inputs changes.

#[derive(Clone, Copy)]
pub(super) struct Span {
    pub low: i32,
    pub high: i32,
}

impl Span {
    pub(super) const EMPTY: Self = Self {
        low: i32::MAX,
        high: i32::MIN,
    };

    fn include(&mut self, other: Self) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
    }
}

pub(super) struct Sweep {
    pending: Vec<Span>,
    window: Span,
    new_top: bool,
    new_bottom: bool,
}

impl Sweep {
    pub fn new(columns: usize) -> Self {
        Self {
            pending: vec![Span::EMPTY; columns],
            window: Span::EMPTY,
            new_top: false,
            new_bottom: false,
        }
    }

    pub fn begin(&mut self, low: i32, high: i32) {
        // The first sweep visits the entire box. Later boxes can grow by
        // at most one level on either side of the preceding sweep. Visit
        // these levels even in columns with no changed neighbours.
        if self.window.low > self.window.high {
            self.pending.fill(Span { low, high });
        }
        self.new_bottom = low < self.window.low;
        self.new_top = high > self.window.high;
        self.window = Span { low, high };
    }

    // Allocating a new highest sky section can darken untouched gaps below it.
    // Revisit the rest of this column and all other columns in the window.
    pub fn invalidate(&mut self, scan: &mut ColumnScan) {
        self.pending.fill(self.window);
        scan.range = self.window;
    }

    pub fn column(&mut self, index: usize, cap: i32) -> ColumnScan {
        let mut range = std::mem::replace(&mut self.pending[index], Span::EMPTY);
        let Span { low, high } = self.window;
        range.low = range.low.max(low);
        range.high = range.high.min(high).min(cap);
        let bottom = if self.new_bottom && low <= cap {
            low
        } else {
            i32::MIN
        };
        let cursor = if self.new_top && high <= cap {
            high
        } else if range.high >= range.low {
            range.high
        } else {
            bottom
        };
        ColumnScan {
            range,
            cursor,
            bottom,
            floor: low,
            changes: Span::EMPTY,
        }
    }

    // Later columns see these changes in this sweep. Earlier columns consume
    // them on the next sweep, preserving the order of a full scan.
    pub fn finish(&mut self, index: usize, sides: [usize; 4], changes: Span) {
        for n in sides {
            self.pending[n].include(changes);
        }
        self.pending[index] = Span {
            low: changes.low - 1,
            high: changes.high + 1,
        };
    }
}

pub(super) struct ColumnScan {
    range: Span,
    cursor: i32,
    bottom: i32,
    floor: i32,
    pub changes: Span,
}

impl ColumnScan {
    #[inline]
    pub fn next_level(&mut self) -> Option<i32> {
        let z = self.cursor;
        if z < self.floor {
            return None;
        }
        // Descend through the changed span, skipping any gap between it
        // and the newly entered levels at either end of the window.
        let next = (z - 1).min(self.range.high);
        self.cursor = if next >= self.range.low {
            next
        } else {
            self.bottom.min(z - 1)
        };
        Some(z)
    }

    #[inline]
    pub fn changed(&mut self, z: i32) {
        self.changes.include(Span { low: z, high: z });
        // The block immediately below hasn't had its turn yet.
        self.cursor = z - 1;
    }
}
