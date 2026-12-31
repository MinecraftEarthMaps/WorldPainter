// SPDX-License-Identifier: GPL-3.0-or-later
use rquickjs::{function::Func, BigInt, Function, Object, Result};
use worldpainter::chunk_factory::{ColumnBlock, TerrainColumn, TerrainLevel};

fn nano_time(ctx: rquickjs::Ctx<'_>) -> Result<BigInt<'_>> {
    BigInt::from_i64(ctx, worldpainter::random::nano_time() as i64)
}

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set(
        "__caneField",
        Func::from(|seed: BigInt| {
            let noise =
                worldpainter::perlin::PerlinNoise::new(seed.to_i64()?.wrapping_add(127411424));
            Ok::<_, rquickjs::Error>(Func::from(move |x: i32, y: i32| {
                worldpainter::chunk_factory::sugar_cane_field(&noise, x, y)
            }))
        }),
    )?;
    globals.set("__nanoTime", Func::from(nano_time))?;
    globals.set("__createTerrain", Func::from(create))?;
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
                double_slab,
            } => match level {
                TerrainLevel::Integer(i) => {
                    write.call::<_, ()>((z, i, surface, false, double_slab))?
                }
                TerrainLevel::Float(f) => {
                    write.call::<_, ()>((z, f, surface, true, double_slab))?
                }
            },
        }
    }
    Ok(())
}

/// WorldPainterChunkFactory.createChunk(Tile,...). The supplied tile can be
/// translated, so its world origin is independent of the destination chunk.
fn create(api: Object<'_>) -> Result<Vec<i32>> {
    let min: i32 = api.get("min")?;
    let max: i32 = api.get("max")?;
    let ox: i32 = api.get("ox")?;
    let oy: i32 = api.get("oy")?;
    let x0: i32 = api.get("x0")?;
    let y0: i32 = api.get("y0")?;
    if api.get::<_, bool>("volume")? {
        let underground: Option<i32> = api.get("underground")?;
        let prevalent: Function = api.get("prevalent")?;
        let biome: Function = api.get("biome")?;
        let column: Function = api.get("biomeColumn")?;
        let boundary: Function = api.get("boundary")?;
        for i in (0..16).step_by(4) {
            for j in (0..16).step_by(4) {
                let id: i32 = prevalent.call(((x0 | i) >> 2, (y0 | j) >> 2))?;
                if let Some(below) = underground {
                    // WPCore re-reads the first square after each biome lookup.
                    // Accessors on a script-provided dimension may have side effects.
                    let mut lowest = i32::MAX;
                    for dx in 0..4 {
                        for dy in 0..4 {
                            lowest = lowest
                                .min(boundary.call((x0.wrapping_add(dx), y0.wrapping_add(dy)))?);
                        }
                    }
                    let split = lowest / 4 * 4;
                    for z in (min..split).step_by(4) {
                        biome.call::<_, ()>((i, j, z, below))?;
                    }
                    for z in (split..max).step_by(4) {
                        biome.call::<_, ()>((i, j, z, id))?;
                    }
                } else {
                    column.call::<_, ()>((i, j, id))?;
                }
            }
        }
    }
    let sample: Function = api.get("sample")?;
    let finish: Function = api.get("finish")?;
    let roof = api.get::<_, bool>("roof")?;
    let mut land = 0;
    let mut water = 0;
    for i in 0..16 {
        for j in 0..16 {
            let column: Option<Vec<i32>> = sample.call((i, j, ox + i, oy + j, x0 + i, y0 + j))?;
            let height = if let Some(pair) = column {
                let [h, w] = pair[..] else {
                    return Err(rquickjs::Error::new_from_js("array", "height and water"));
                };
                if w > h {
                    water += 1;
                } else {
                    land += 1;
                }
                h.max(w).saturating_add(1).min(max - 1)
            } else {
                min
            };
            finish.call::<_, ()>((i, j, if roof { max - 1 } else { height }))?;
        }
    }
    Ok(vec![land, water])
}
