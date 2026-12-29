// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter GeometryUtil. Preserve repeated visits on axes and diagonals.
//! Visitors can stop immediately, including when a script callback throws.

fn octants<E>(radius: i32, mut visit: impl FnMut(i32, i32) -> Result<(), E>) -> Result<(), E> {
    let (mut x, mut y, mut error) = (radius, 0, 1i32.wrapping_sub(radius));
    while x >= y {
        visit(x, y)?;
        y += 1;
        if error < 0 {
            error = error.wrapping_add(2 * y + 1);
        } else {
            x -= 1;
            error = error.wrapping_add(2i32.wrapping_mul(y - x + 1));
        }
    }
    Ok(())
}

pub fn circle<E>(
    radius: i32,
    mut visit: impl FnMut(i32, i32, f32) -> Result<(), E>,
) -> Result<(), E> {
    octants(radius, |x, y| {
        for (a, b) in [(x, y), (y, x)]
            .into_iter()
            .take(if x == y { 1 } else { 2 })
        {
            for (i, j) in [(a, b), (-a, b), (-a, -b), (a, -b)] {
                visit(i, j, radius as f32)?;
            }
        }
        Ok(())
    })
}

fn distance(x: i32, y: i32, z: i32) -> f32 {
    let squared = x
        .wrapping_mul(x)
        .wrapping_add(y.wrapping_mul(y))
        .wrapping_add(z.wrapping_mul(z));
    f64::from(squared).sqrt() as f32
}

pub fn visit_filled_circle<E>(
    radius: i32,
    mut visit: impl FnMut(i32, i32, f32) -> Result<(), E>,
) -> Result<(), E> {
    octants(radius, |dx, dy| {
        for (w, h) in [(dx, dy), (dy, dx)]
            .into_iter()
            .take(if dx == 0 { 1 } else { 2 })
        {
            visit(0, -h, h as f32)?;
            if h > 0 {
                visit(0, h, h as f32)?;
            }
            for i in 1..=w {
                let d = distance(i, h, 0);
                visit(-i, -h, d)?;
                visit(-i, h, d)?;
                visit(i, -h, d)?;
                visit(i, h, d)?;
            }
        }
        Ok(())
    })
}

// The float overload clips midpoint rasterisation to the exact radius.
pub fn clipped_circle<E>(
    radius: f32,
    mut visit: impl FnMut(i32, i32, f32) -> Result<(), E>,
) -> Result<(), E> {
    visit_filled_circle(radius.ceil() as i32, |x, y, d| {
        if d <= radius {
            visit(x, y, d)?;
        }
        Ok(())
    })
}

pub(crate) fn filled_circle(radius: i32, mut point: impl FnMut(i32, i32)) {
    let Ok(()) = visit_filled_circle::<std::convert::Infallible>(radius, |x, y, _| {
        point(x, y);
        Ok(())
    });
}

pub fn sphere<E>(
    radius: i32,
    mut visit: impl FnMut([i32; 3], f32) -> Result<(), E>,
) -> Result<(), E> {
    for dz in 0..=radius {
        let squared = radius
            .wrapping_mul(radius)
            .wrapping_sub(dz.wrapping_mul(dz));
        let width = f64::from(squared).sqrt().round() as i32;
        for z in [dz, -dz].into_iter().take(if dz == 0 { 1 } else { 2 }) {
            visit_filled_circle(width, |x, y, _| visit([x, y, z], distance(x, y, z)))?;
        }
    }
    Ok(())
}

pub fn absolute_sphere<E>(
    pos: [f64; 3],
    radius: f32,
    mut visit: impl FnMut([i32; 3], f32) -> Result<(), E>,
) -> Result<(), E> {
    // Java Math.round(double) rounds ties towards positive infinity.
    let center =
        pos.map(|v| (v.floor() as i64).wrapping_add(i64::from(v - v.floor() >= 0.5)) as i32);
    sphere((f64::from(radius).ceil() + 1.) as i32, |delta, _| {
        let actual: [i32; 3] = std::array::from_fn(|i| center[i].wrapping_add(delta[i]));
        let [x, y, z]: [f64; 3] = std::array::from_fn(|i| pos[i] - f64::from(actual[i]));
        let d = (x * x + y * y + z * z).sqrt() as f32;
        if d <= radius {
            visit(actual, d)?;
        }
        Ok(())
    })
}

/// The endpoint is excluded except for a single point. Java accumulates both
/// distance and the minor coordinate in float and truncates coordinates.
pub fn visit_line<E>(
    (x, y): (i32, i32),
    (u, v): (i32, i32),
    every: std::num::NonZeroI32,
    mut visit: impl FnMut(i32, i32, f32) -> Result<(), E>,
) -> Result<(), E> {
    if (x, y) == (u, v) {
        return visit(x, y, 0.);
    }
    let (dx, dy) = (u.wrapping_sub(x), v.wrapping_sub(y));
    let wide = dx.wrapping_abs() > dy.wrapping_abs();
    let (mut a, mut b, major, minor) = if wide {
        (x, y as f32, dx, dy)
    } else {
        (y, x as f32, dy, dx)
    };
    let step = minor as f32 / major.wrapping_abs() as f32;
    let length = f64::from(1. + (1. + step) * (1. + step)).sqrt() as f32;
    let mut d = 0.;
    let every = every.get();
    let mut count = every / 2;
    for _ in 0..major.unsigned_abs() {
        if count.wrapping_rem(every) == 0 {
            if wide {
                visit(a, b as i32, d)?;
            } else {
                visit(b as i32, a, d)?;
            }
        }
        a = a.wrapping_add(major.signum());
        b += step;
        d += length;
        count = count.wrapping_add(1);
    }
    Ok(())
}
