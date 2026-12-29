// SPDX-License-Identifier: GPL-3.0-or-later
use rquickjs::{function::Func, BigInt, Function, Object, Result};
use wp_slope::chunk_factory::{ColumnBlock, TerrainColumn};

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set(
        "__caneField",
        Func::from(|seed: BigInt| {
            let noise = wp_slope::perlin::PerlinNoise::new(seed.to_i64()?.wrapping_add(127411424));
            Ok::<_, rquickjs::Error>(Func::from(move |x: i32, y: i32| {
                wp_slope::chunk_factory::sugar_cane_field(&noise, x, y)
            }))
        }),
    )?;
    globals.set("__terrainColumn", Func::from(render))
}

fn render(api: Object<'_>, top: bool, write: Function<'_>) -> Result<()> {
    let column = TerrainColumn {
        base: api.get("base")?,
        boundary: api.get("boundary")?,
        max: api.get("max")?,
        height: api.get("height")?,
        surface: api.get("surface")?,
        water: api.get("water")?,
        offset: api.get("offset")?,
    };
    for (z, block) in column.blocks(top) {
        match block {
            ColumnBlock::Fluid => write.call::<_, ()>((z,))?,
            ColumnBlock::Terrain {
                level,
                surface,
                precise,
                double_slab,
            } => write.call::<_, ()>((z, level, surface, precise, double_slab))?,
        }
    }
    Ok(())
}
