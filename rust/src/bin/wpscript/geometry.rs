// SPDX-License-Identifier: GPL-3.0-or-later
//! Synchronous GeometryUtil callbacks. No host borrow is held while a script
//! visits points, so it can edit a dimension or start another traversal.
use rquickjs::{function::Func, Error, Function, Object, Result};
use std::num::NonZeroI32;
use worldpainter::geometry;

type Visit = std::result::Result<(), Option<Error>>;
fn next(value: Result<bool>) -> Visit {
    match value {
        Ok(true) => Ok(()),
        Ok(false) => Err(None),
        Err(e) => Err(Some(e)),
    }
}
fn completed(result: Visit) -> Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(None) => Ok(false),
        Err(Some(e)) => Err(e),
    }
}

pub fn install(globals: &Object<'_>) -> Result<()> {
    let api = Object::new(globals.ctx().clone())?;
    api.set(
        "circle",
        Func::from(|r: i32, f: Function| {
            completed(geometry::circle(r, |x, y, d| next(f.call((x, y, d)))))
        }),
    )?;
    api.set(
        "disk",
        Func::from(|r: i32, f: Function| {
            completed(geometry::visit_filled_circle(r, |x, y, d| {
                next(f.call((x, y, d)))
            }))
        }),
    )?;
    api.set(
        "clipped",
        Func::from(|r: f32, f: Function| {
            geometry::clipped_circle(r, |x, y, d| f.call::<_, ()>((x, y, d)))
        }),
    )?;
    api.set(
        "sphere",
        Func::from(|r: i32, f: Function| {
            completed(geometry::sphere(r, |[x, y, z], d| {
                next(f.call((x, y, z, d)))
            }))
        }),
    )?;
    api.set(
        "absolute",
        Func::from(|a: f64, b: f64, c: f64, r: f32, f: Function| {
            completed(geometry::absolute_sphere([a, b, c], r, |[x, y, z], d| {
                next(f.call((x, y, z, d)))
            }))
        }),
    )?;
    api.set(
        "line",
        Func::from(|x: i32, y: i32, u: i32, v: i32, every: i32, f: Function| {
            let Some(interval) = NonZeroI32::new(every) else {
                if (x, y) == (u, v) {
                    return f.call::<_, bool>((x, y, 0));
                }
                return Err(rquickjs::Exception::throw_message(
                    f.ctx(),
                    "ArithmeticException: / by zero",
                ));
            };
            completed(geometry::visit_line((x, y), (u, v), interval, |i, j, d| {
                next(f.call((i, j, d)))
            }))
        }),
    )?;
    globals.set("__geometry", api)
}
