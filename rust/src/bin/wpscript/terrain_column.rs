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
    let clock = std::time::Instant::now();
    globals.set(
        "__nanoTime",
        Func::from(move || clock.elapsed().as_nanos() as i64),
    )?;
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
                precise,
                double_slab,
            } => write.call::<_, ()>((z, level, surface, precise, double_slab))?,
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
        // Java samples the same first 4x4 square for every biome cell.
        let mut split = min;
        if underground.is_some() {
            let boundary: Function = api.get("boundary")?;
            let mut lowest = i32::MAX;
            for i in 0..4 {
                for j in 0..4 {
                    lowest = lowest.min(boundary.call((x0 + i, y0 + j))?);
                }
            }
            split = (lowest / 4 * 4).clamp(min, max);
        }
        for i in (0..16).step_by(4) {
            for j in (0..16).step_by(4) {
                let id: i32 = prevalent.call(((x0 + i) >> 2, (y0 + j) >> 2))?;
                for z in (min..max).step_by(4) {
                    let b = if z < split {
                        underground.unwrap_or(id)
                    } else {
                        id
                    };
                    biome.call::<_, ()>((i, j, z, b))?;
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
