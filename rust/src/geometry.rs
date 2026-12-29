// SPDX-License-Identifier: GPL-3.0-or-later
//! GeometryUtil.visitFilledCircle traversal.
pub(crate) fn filled_circle(width: i32, mut point: impl FnMut(i32, i32)) {
    let (mut dx, mut dy, mut error) = (width, 0, 1 - width);
    while dx >= dy {
        for (w, h) in [(dx, dy), (dy, dx)]
            .into_iter()
            .take(if dx == 0 { 1 } else { 2 })
        {
            point(0, -h);
            if h > 0 {
                point(0, h);
            }
            for i in 1..=w {
                point(-i, -h);
                point(-i, h);
                point(i, -h);
                point(i, h);
            }
        }
        dy += 1;
        if error < 0 {
            error += 2 * dy + 1;
        } else {
            dx -= 1;
            error += 2 * (dy - dx + 1);
        }
    }
}
