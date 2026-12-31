// SPDX-License-Identifier: GPL-3.0-or-later
//! Script callbacks use the same reflection and biome limits as region export.
use rquickjs::{function::Func, prelude::List, Function, Object, Result};
use worldpainter::ceiling::Reflection;

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set(
        "__reflection",
        Func::from(|min: i32, max: i32, delta: i32| {
            let view = Reflection::new(min, max, delta);
            List((
                view.axis,
                Func::from(move |height: i32| view.reflect(height)),
                Func::from(move |cell: i32, named: bool, write: bool| {
                    view.biome(cell, named, write)
                }),
                Func::from(move |top: Option<i32>, occupied: Function| -> Result<i32> {
                    view.highest(top, |height| occupied.call((height,)))
                }),
            ))
        }),
    )
}
