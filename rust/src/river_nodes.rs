// SPDX-License-Identifier: GPL-3.0-or-later
//! RiverGenerator and RiverNode traversal. The script host applies returned
//! edits through Dimension to preserve listeners, snapshots and undo.
use crate::{geometry::filled_circle, random::Random};
type Point = (i32, i32);

pub fn sources(seed: i64, (x, y): Point) -> Vec<Point> {
    let seed = seed
        .wrapping_add(x.wrapping_mul(65537) as i64)
        .wrapping_add(y as i64);
    let mut rng = Random::new(seed);
    let mut sources = Vec::new();
    for u in 0..128 {
        for v in 0..128 {
            if rng.bounded(1000) == 0 {
                sources.push(((x << 7) | u, (y << 7) | v));
            }
        }
    }
    sources
}

// GeometryUtil.visitCircle visits axes twice and diagonals once. The first
// strictly lower candidate wins ties, so preserve octant order.
pub fn rings() -> Vec<Vec<Point>> {
    [3, 5, 7, 9]
        .into_iter()
        .map(|r| {
            let mut ring = Vec::new();
            let (mut x, mut y, mut error) = (r, 0, 1 - r);
            while x >= y {
                ring.extend([(x, y), (-x, y), (-x, -y), (x, -y)]);
                if x != y {
                    ring.extend([(y, x), (-y, x), (-y, -x), (y, -x)]);
                }
                y += 1;
                if error < 0 {
                    error += 2 * y + 1;
                } else {
                    x -= 1;
                    error += 2 * (y - x + 1);
                }
            }
            ring
        })
        .collect()
}

// GeometryUtil.visitLine excludes the endpoint except for a single point.
// Accumulate in f32 and truncate toward zero, including negative coordinates.
fn line((x, y): Point, (u, v): Point, mut visit: impl FnMut(i32, i32)) {
    if (x, y) == (u, v) {
        visit(x, y);
        return;
    }
    let (dx, dy) = (u.wrapping_sub(x), v.wrapping_sub(y));
    let wide = dx.unsigned_abs() > dy.unsigned_abs();
    let (mut a, mut b, major, minor) = if wide {
        (x, y as f32, dx, dy)
    } else {
        (y, x as f32, dy, dx)
    };
    let step = minor as f32 / major.unsigned_abs() as f32;
    for _ in 0..major.unsigned_abs() {
        if wide {
            visit(a, b as i32)
        } else {
            visit(b as i32, a)
        }
        a = a.wrapping_add(major.signum());
        b += step;
    }
}

pub fn segment(a: Point, b: Point, area: i32, carve: bool) -> crate::anvil::Result<Vec<Point>> {
    let d = (area as f64).sqrt().round() as i32;
    let r = d / 2;
    let mut out = Vec::new();
    // Bound host transfers for malformed project data.
    let length = a.0.abs_diff(b.0).max(a.1.abs_diff(b.1)).max(1);
    if u64::from(length) * (d.max(1) as u64).pow(2) > 1 << 20 {
        return Err("oversized river segment".into());
    }
    let wide = a.0.abs_diff(b.0) > a.1.abs_diff(b.1);
    if carve {
        line(a, b, |x, y| {
            let mut add = |i, j| out.push((x.wrapping_add(i), y.wrapping_add(j)));
            match d {
                1 => {
                    add(0, 0);
                    add(wide as i32, (!wide) as i32);
                }
                2 => {
                    for i in 0..2 {
                        for j in 0..2 {
                            add(i, j)
                        }
                    }
                }
                _ => filled_circle(r - 1, add),
            }
        });
    } else if d > 1 {
        for i in -r..d - r {
            for j in -r..d - r {
                if i != 0 || j != 0 {
                    let shift = |(x, y): Point| (x.wrapping_add(i), y.wrapping_add(j));
                    line(shift(a), shift(b), |x, y| out.push((x, y)));
                }
            }
        }
    } else {
        line(a, b, |x, y| out.push((x, y)));
    }
    Ok(out)
}
