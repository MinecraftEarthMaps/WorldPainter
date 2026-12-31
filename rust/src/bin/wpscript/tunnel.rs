// SPDX-License-Identifier: GPL-3.0-or-later
//! Drive the native tunnel passes against a script-supplied MinecraftWorld.
use rquickjs::{function::Func, Function, Object, Result};
use worldpainter::TunnelColumn;

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set(
        "__modernBiome",
        Func::from(|id: u8| worldpainter::mc118::modern_id(id)),
    )?;
    globals.set("__tunnelColumn", Func::from(run))
}

fn run(
    api: Object<'_>,
    x: i32,
    y: i32,
    floor: i32,
    roof: i32,
    lower: bool,
    upper: bool,
) -> Result<()> {
    let column = TunnelColumn {
        x,
        y,
        floor,
        roof,
        lower,
        upper,
    };
    let start: Function = api.get("start")?;
    let set: Function = api.get("set")?;
    if api.get::<_, bool>("lining")? {
        column.lining(
            api.get("walls")?,
            |a, b| start.call((a, b)),
            |a, b, z, face| set.call((a, b, z, face)),
        )
    } else {
        column.excavate(
            start.call((x, y))?,
            api.get("min")?,
            api.get("flood")?,
            |z, wet, bottom| set.call((x, y, z, wet, bottom)),
        )
    }
}
