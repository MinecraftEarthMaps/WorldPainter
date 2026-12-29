// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter's direct Dimension getters/setters. Terrain.ordinal() is the
//! storage order, separate from MappingOp's palette indices.
use serde_json::{json, Value};
use wp_slope::{
    anvil::Result,
    dimension::Dimension,
    tile::{DataSize, Layer},
    world_io::World2,
};

pub fn biome(name: &str, world: Option<&World2>) -> Result<u8> {
    for line in include_str!("biomes.tsv").lines() {
        let mut parts = line.split('\t');
        let id = parts.next().unwrap();
        if parts.any(|v| v.eq_ignore_ascii_case(name)) {
            return Ok(id.parse()?);
        }
    }
    if let Some(w) = world {
        for d in w.dimensions.values() {
            if let Some((&id, _)) = d
                .custom_biomes
                .iter()
                .find(|(_, v)| v.to_lowercase() == name.to_lowercase())
            {
                return Ok(id);
            }
        }
    }
    Err(format!("No biome found with name or ID \"{name}\"").into())
}

fn int(v: &Value) -> Result<i32> {
    Ok(v.as_i64().ok_or("integer required")?.try_into()?)
}
fn real(v: &Value) -> Result<f32> {
    Ok(v.as_f64().ok_or("number required")? as f32)
}
fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or_else(|| "boolean required".into())
}

pub fn extent(d: &Dimension) -> Value {
    let (mut lx, mut hx, mut ly, mut hy) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let mut count = 0usize;
    for t in d.tiles() {
        lx = lx.min(t.x);
        hx = hx.max(t.x);
        ly = ly.min(t.y);
        hy = hy.max(t.y);
        count += 1;
    }
    json!({"lowestX":lx,"highestX":hx,"lowestY":ly,"highestY":hy,"width":if count==0 {0}else{hx-lx+1},"height":if count==0 {0}else{hy-ly+1},"tileCount":count})
}
pub fn ranges(d: &Dimension) -> Value {
    let (min, max) = d.build_limits();
    let max_raw = (max - min - 1) * 256;
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    'all: for tile in d.tiles() {
        for y in 0..128 {
            for x in 0..128 {
                let n = tile.raw_height(x, y);
                lo = lo.min(n);
                hi = hi.max(n);
                if lo <= 0 && hi >= max_raw {
                    hi = max_raw;
                    break 'all;
                }
            }
        }
    }
    let heights = [lo, hi].map(|n| n as f32 / 256. + min as f32);
    json!({"raw":[lo,hi],"height":heights.map(f64::from),"integer":heights.map(|z|(f64::from(z)+0.5).floor() as i32)})
}

pub fn cell(d: &mut Dimension, method: &str, a: &Value) -> Result<Value> {
    let (x, y) = (int(&a[4])?, int(&a[5])?);
    let arg = &a[6];
    Ok(match method {
        "getIntHeightAt" => json!(d.int_height_at(x, y).unwrap_or(int(arg)?)),
        "getRawHeightAt" => json!(d.at(x, y).map_or(i32::MIN, |(t, u, v)| t.raw_height(u, v))),
        "getHeightAt" => json!(f64::from(d.height_at(x, y))),
        "getWaterLevelAt" => json!(d.water_at(x, y).unwrap_or(i32::MIN)),
        "getTerrainAt" => json!(d.terrain_at(x, y).map(|v| v.0)),
        "getSlope" => json!(f64::from(d.slope(x, y))),
        "getAutoBiome" => {
            let b = d.auto_biome(x, y, 255);
            json!(if b == 255 { int(arg)? } else { i32::from(b) })
        }
        "getFloodedCount" => json!(d.flooded_count(x, y, int(arg)?, flag(&a[7])?)),
        "isTilePresent" => json!(d.tile(x, y).is_some()),
        "setWaterLevelAt" | "setHeightAt" | "setRawHeightAt" | "setTerrainAt" => {
            if let Some((t, u, v)) = d.at_mut(x, y) {
                match method {
                    "setWaterLevelAt" => t.set_water_level(u, v, int(arg)?),
                    "setHeightAt" => t.set_height(u, v, real(arg)?),
                    "setRawHeightAt" => t.set_raw_height(u, v, int(arg)?),
                    _ => {
                        let ordinal = u8::try_from(int(arg)?)?;
                        if ordinal > wp_slope::terrain::Terrain::PALE_MOSS.0 {
                            return Err("unknown terrain ordinal".into());
                        }
                        t.set_terrain(u, v, ordinal);
                    }
                }
            }
            Value::Null
        }
        _ => return Err(format!("unknown dimension method {method}").into()),
    })
}

pub fn layer(d: &mut Dimension, l: Layer, method: &str, a: &Value) -> Result<Value> {
    let (x, y) = (int(&a[5])?, int(&a[6])?);
    let arg = &a[7];
    let bit = matches!(l.size, DataSize::Bit | DataSize::BitPerChunk);
    Ok(match method {
        "getBitLayerValueAt" => json!(bit && d.value(l, x, y) != 0),
        "getLayerValueAt" => json!(if bit { l.default } else { d.value(l, x, y) }),
        "getBitLayerCount" => json!(d.bit_count(l, x, y, int(arg)?)),
        "getDistanceToEdge" => json!(f64::from(d.distance_to_edge(l, x, y, real(arg)?))),
        "setBitLayerValueAt" if bit => {
            d.set_value(l, x, y, flag(arg)?.into());
            Value::Null
        }
        "setLayerValueAt" if !bit => {
            let n = u8::try_from(int(arg)?)?;
            if l.size == DataSize::Nibble && n > 15 {
                return Err("invalid nibble value".into());
            }
            d.set_value(l, x, y, n);
            Value::Null
        }
        _ => return Err("incorrect access method for layer data size".into()),
    })
}
