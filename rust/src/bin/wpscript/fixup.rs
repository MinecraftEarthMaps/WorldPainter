// SPDX-License-Identifier: GPL-3.0-or-later
//! Run the region exporter's bounded post-processing and dirty light passes
//! over script-provided worlds. Only changed cells are written back.
use fastnbt::Value;
use rquickjs::{function::Func, Exception, Function, Object, Result};
use wp_slope::{
    chunk_factory::Chunk, export::Region, lighting::BlockPropertiesCalculator,
    materials::NamedPalette, post_process::PostProcessor,
};

fn processor(api: &Object<'_>) -> Result<PostProcessor> {
    let modes: [String; 5] = api
        .get::<_, Vec<String>>("modes")?
        .try_into()
        .map_err(|_| Exception::throw_message(api.ctx(), "Invalid post-processing modes"))?;
    Ok(PostProcessor::from_settings(
        modes.each_ref().map(String::as_str),
        api.get("flowWater")?,
        api.get("flowLava")?,
        api.get("persistent")?,
        api.get("removePlants")?,
    ))
}

// Hold one column at a time. Commit edits before reading the next one so
// neighbouring fire checks and progress receivers see the live world.
fn process_columns(api: Object<'_>) -> Result<()> {
    let fail = |msg: &str| Exception::throw_message(api.ctx(), msg);
    let post = processor(&api)?;
    let mut palette = NamedPalette::for_platform(api.get("version")?);
    let min: i32 = api.get("min")?;
    let max: i32 = api.get("max")?;
    let [x0, y0, low]: [i32; 3] = api
        .get::<_, Vec<i32>>("lo")?
        .try_into()
        .map_err(|_| fail("Invalid lower bounds"))?;
    let [x1, y1, high]: [i32; 3] = api
        .get::<_, Vec<i32>>("hi")?
        .try_into()
        .map_err(|_| fail("Invalid upper bounds"))?;
    let read: Function = api.get("read")?;
    let lookup: Function = api.get("lookup")?;
    let write: Function = api.get("write")?;
    let progress: Function = api.get("progress")?;
    let mut ids = Vec::new();
    let mut column = Vec::new();
    let mut edits = Vec::new();
    for x in x0..=x1 {
        for y in y0..=y1 {
            let Some(data): Option<Object> = read.call((x, y))? else {
                continue;
            };
            let samples: Vec<usize> = data.get("samples")?;
            let isolated: Vec<i32> = data.get("isolated")?;
            let top: i32 = data.get("top")?;
            if samples.len() as i64 > i64::from(max) - i64::from(min) {
                return Err(fail("Invalid column height"));
            }
            column.clear();
            for key in samples {
                if key == ids.len() {
                    let row: Object = lookup.call((key,))?;
                    let state: String = row.get("state")?;
                    ids.push(
                        palette
                            .script_material(&state, row.get("index")?)
                            .map_err(|e| fail(&e.to_string()))?,
                    );
                }
                column.push(
                    *ids.get(key)
                        .ok_or_else(|| fail("Unknown column material"))?,
                );
            }
            edits.clear();
            let result = post.script_column(
                &mut palette,
                &mut column,
                min,
                [low, high.min(top)],
                &isolated,
                &mut edits,
            );
            for &(i, id) in &edits {
                write.call::<_, ()>((
                    x,
                    y,
                    min + i as i32,
                    palette.state(id),
                    palette.script_index(id),
                ))?;
            }
            result.map_err(|e| fail(&e.to_string()))?;
        }
        progress.call::<_, ()>((x,))?;
    }
    Ok(())
}

fn finish(api: Object<'_>) -> Result<()> {
    let fail = |msg: &str| Exception::throw_message(api.ctx(), msg);
    let min: i32 = api.get("min")?;
    let max: i32 = api.get("max")?;
    let len = max
        .checked_sub(min)
        .filter(|&n| n > 0)
        .ok_or_else(|| fail("Invalid world height"))? as usize;
    let lo: [i32; 3] = api
        .get::<_, Vec<i32>>("lo")?
        .try_into()
        .map_err(|_| fail("Invalid fixup lo"))?;
    let hi: [i32; 3] = api
        .get::<_, Vec<i32>>("hi")?
        .try_into()
        .map_err(|_| fail("Invalid fixup hi"))?;
    if lo.iter().zip(hi).any(|(&a, b)| a > b) {
        return Ok(());
    }
    let version = api.get("version")?;
    let post = processor(&api)?;
    let calc = BlockPropertiesCalculator::for_fixup(
        version,
        api.get("sky")?,
        api.get("block")?,
        api.get("distance")?,
        api.get("removeLeaves")?,
    );
    let mut palette = NamedPalette::for_platform(version);
    let mut region = Region::new((lo[0] >> 9, lo[1] >> 9));
    let read: Function = api.get("read")?;
    let lookup: Function = api.get("lookup")?;
    let write: Function = api.get("write")?;
    let mark: Function = api.get("mark")?;
    let mut ids = Vec::new();
    let mut before = Vec::new();
    let [x0, y0] = [lo[0], lo[1]].map(|n| n.saturating_sub(1) >> 4);
    let [x1, y1] = [hi[0], hi[1]].map(|n| n.saturating_add(1) >> 4);
    // Propagation visits the complete dirty chunks. Load one read-only
    // neighbouring column on each side for incoming light and leaf distance.
    let ([left, top], [right, bottom]) = if calc.is_some() {
        (
            [x0, y0].map(|v| (v << 4).saturating_sub(1)),
            [x1, y1].map(|v| (v << 4).saturating_add(16)),
        )
    } else {
        (
            [lo[0], lo[1]].map(|v| v.saturating_sub(1)),
            [hi[0], hi[1]].map(|v| v.saturating_add(1)),
        )
    };
    for cx in (left >> 4)..=(right >> 4) {
        for cy in (top >> 4)..=(bottom >> 4) {
            let mut chunk = Chunk {
                x: cx,
                z: cy,
                min,
                max,
                columns: vec![Vec::new(); 256],
                heights: [min; 256],
                biomes: Vec::new(),
                terrain_populated: false,
                nbt: Default::default(),
                land_area: 0,
                water_area: 0,
            };
            for dx in 0..16 {
                let x = cx * 16 + dx;
                for dy in 0..16 {
                    let y = cy * 16 + dy;
                    if x < left || x > right || y < top || y > bottom {
                        continue;
                    }
                    let samples: Vec<u32> = read.call((x, y))?;
                    if samples.len() != len {
                        return Err(fail("Incomplete world column"));
                    }
                    let mut column = Vec::with_capacity(len);
                    let mut previous = Vec::with_capacity(len);
                    for (i, sample) in samples.into_iter().enumerate() {
                        let key = (sample >> 8) as usize;
                        if key == ids.len() {
                            let row: Object = lookup.call((key,))?;
                            let state: String = row.get("state")?;
                            ids.push(
                                palette
                                    .script_material(&state, row.get("index")?)
                                    .map_err(|e| fail(&e.to_string()))?,
                            );
                        }
                        let id = *ids.get(key).ok_or_else(|| fail("Invalid material index"))?;
                        column.push(id);
                        if calc.is_some() {
                            chunk.import_light((x, y, min + i as i32), sample as u8);
                        }
                        previous.push((id, sample as u8));
                    }
                    chunk.columns[(dx + 16 * dy) as usize] = column;
                    before.push((x, y, previous));
                }
            }
            region.chunks.insert((cx, cy), chunk);
        }
    }
    if api.get::<_, bool>("enabled")? {
        post.after_object(&mut region, &mut palette, lo, hi)
            .map_err(|e| fail(&e.to_string()))?;
    }
    if let Some(calc) = &calc {
        calc.after_object(&mut region, &mut palette, [x0, y0, x1, y1], lo[2], hi[2])
            .map_err(|e| fail(&e.to_string()))?;
    }
    for (x, y, column) in before {
        for (i, (old, light)) in column.into_iter().enumerate() {
            let z = min + i as i32;
            let Some(id) = region.block(x, y, z) else {
                continue;
            };
            let next = if calc.is_some() {
                region.packed_light((x, y, z))
            } else {
                light
            };
            if id != old || light != next {
                let state = (id != old).then(|| palette.state(id));
                write.call::<_, ()>((x, y, z, state, palette.script_index(id), light, next))?;
            }
        }
    }
    for c in region.chunks.values() {
        for tick in &c.nbt.fluid_ticks {
            if let Value::Compound(map) = tick {
                if let (Some(Value::Int(x)), Some(Value::Int(y)), Some(Value::Int(z))) =
                    (map.get("x"), map.get("z"), map.get("y"))
                {
                    mark.call::<_, ()>((*x, *y, *z))?;
                }
            }
        }
    }
    Ok(())
}
pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__postProcessColumns", Func::from(process_columns))?;
    globals.set("__finishFixup", Func::from(finish))
}
