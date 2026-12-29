// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter's direct Dimension getters/setters. Terrain.ordinal() is the
//! storage order, separate from MappingOp's palette indices.
use serde_json::{json, Value};
use wp_slope::{
    anvil::Result,
    dimension::{infer_biome, BiomeInput, Dimension, Realm},
    tile::{DataSize, Layer, LayerId, Tile},
    world_io::World2,
};

// Snapshot tiles acquire undo buffers lazily. Call the tile's accessors
// only as needed, outside any borrow of Host, using the native classifier.
pub fn install(globals: &rquickjs::Object<'_>) -> rquickjs::Result<()> {
    use rquickjs::{function::Func, Function};
    globals.set(
        "__snapshotBiome",
        Func::from(|read: Function, default: i32| {
            infer_biome(Realm::Normal, default, |input| -> rquickjs::Result<i32> {
                let name = match input {
                    BiomeInput::Layer(l) => match l.id {
                        LayerId::Builtin("Deciduous") => "DeciduousForest",
                        LayerId::Builtin("Pine") => "PineForest",
                        LayerId::Builtin("Swamp") => "SwampLand",
                        LayerId::Builtin(name) => name,
                        LayerId::Project(_) => unreachable!(),
                    },
                    BiomeInput::WaterLevel => "water",
                    BiomeInput::Height => "height",
                    BiomeInput::WaterTerrain => "waterTerrain",
                    BiomeInput::TerrainBiome => "terrainBiome",
                };
                read.call((name,))
            })
        }),
    )
}

pub fn biome(name: &str, world: Option<&World2>) -> Result<i32> {
    for line in include_str!("biomes.tsv").lines() {
        let mut parts = line.split('\t');
        let id = parts.next().unwrap();
        if parts.any(|v| v.eq_ignore_ascii_case(name)) {
            return Ok(id.parse()?);
        }
    }
    if let Some(w) = world {
        for d in w.dimensions.values() {
            let s = &w.stream;
            for h in s.list(s.reference(d.source, "customBiomes"))? {
                if s.text(s.reference(h, "name"))
                    .is_some_and(|v| v.to_lowercase() == name.to_lowercase())
                {
                    return Ok(s.number(h, "id").ok_or("missing biome id")?.try_into()?);
                }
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
    height_ranges(d.tiles(), d.build_limits())
}

fn height_ranges<'a>(tiles: impl Iterator<Item = &'a Tile>, (min, max): (i32, i32)) -> Value {
    let max_raw = (max - min - 1) * 256;
    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
    'all: for tile in tiles {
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

pub fn terrain_set<'a>(tiles: impl Iterator<Item = &'a Tile>) -> Value {
    let mut seen = [false; 256];
    for tile in tiles {
        for &ordinal in tile.terrain_ordinals() {
            seen[ordinal as usize] = true;
        }
    }
    json!(seen
        .iter()
        .enumerate()
        .filter_map(|(i, &present)| present.then_some(i))
        .collect::<Vec<_>>())
}

pub fn cell(
    d: &mut Dimension,
    method: &str,
    a: &Value,
    biomes: &wp_slope::dimension::TerrainBiomes,
) -> Result<Value> {
    let (x, y) = (int(&a[4])?, int(&a[5])?);
    let arg = &a[6];
    Ok(match method {
        "getIntHeightAt" => json!(d.int_height_at(x, y).unwrap_or(int(arg)?)),
        "getRawHeightAt" => json!(d.at(x, y).map_or(i32::MIN, |(t, u, v)| t.raw_height(u, v))),
        "getHeightAt" => json!(f64::from(d.height_at(x, y))),
        "getWaterLevelAt" => json!(d.water_at(x, y).unwrap_or(i32::MIN)),
        "getTerrainAt" => json!(d.terrain_at(x, y).map(|v| v.0)),
        "getSlope" => json!(f64::from(d.slope(x, y))),
        "getTopLayerDepth" => json!(d.top_layer.depth(x, y, int(arg)?)),
        "isBorderTile" => json!(d.border.is_border_tile(d, x, y)),
        "tileTerrains" => terrain_set(d.tile(x, y).into_iter()),
        "tileAutoBiome" | "tilePrevalentBiome" => {
            let (u, v, default, dim): (i32, i32, i32, i32) = serde_json::from_value(arg.clone())?;
            let realm = match dim {
                1 => Realm::Nether,
                2 => Realm::End,
                _ => Realm::Normal,
            };
            let t = d.tile(x, y).ok_or("missing biome tile")?;
            if method == "tileAutoBiome" {
                if !(0..128).contains(&u) || !(0..128).contains(&v) {
                    return Err("Invalid tile coordinate".into());
                }
                json!(Dimension::classify_biome(
                    realm, biomes, t, u as usize, v as usize, default
                ))
            } else {
                json!(
                    Dimension::prevalent_in_tile(realm, biomes, t, u, v, default)
                        .map_err(|id| format!("ArrayIndexOutOfBoundsException: biome {id}"))?
                )
            }
        }
        "getMostPrevalentBiome" => json!(d
            .prevalent_biome_id(x, y, int(arg)?, biomes)
            .map_err(|id| format!("ArrayIndexOutOfBoundsException: biome {id}"))?),
        "getAutoBiome" => json!(d.auto_biome_id(x, y, int(arg)?, biomes)),
        "getFloodedCount" => json!(d.flooded_count(x, y, int(arg)?, flag(&a[7])?)),
        "tileLimits" => json!(d.tile(x, y).ok_or("missing tile")?.build_limits()),
        "tileSetLimits" => {
            let (min, max, transform): (i32, i32, Option<(f32, i32)>) =
                serde_json::from_value(arg.clone())?;
            if d.tile(x, y).is_none() {
                return Err("missing tile".into());
            }
            let tile = d.ensure_tile(x, y);
            let changed = tile.build_limits() != (min, max) || transform.is_some();
            tile.set_min_max_height(min, max, transform)?;
            Value::Bool(changed)
        }
        "tileRanges" => {
            let tile = d.tile(x, y).ok_or("missing tile")?;
            height_ranges(std::iter::once(tile), tile.build_limits())
        }
        "tileHighestWater" => {
            let tile = d.tile(x, y).ok_or("missing tile")?;
            json!((0..128 * 128)
                .map(|i| tile.water_level(i & 127, i >> 7))
                .max())
        }
        "isTilePresent" => json!(d.tile(x, y).is_some()),
        "setHeightAt" | "setRawHeightAt" | "setTerrainAt" | "setWaterLevelAt" => {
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
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        _ => return Err(format!("unknown dimension method {method}").into()),
    })
}

pub fn layer(d: &mut Dimension, l: Layer, method: &str, a: &Value) -> Result<Value> {
    let (x, y) = (int(&a[5])?, int(&a[6])?);
    let arg = &a[7];
    let bit = matches!(l.size, DataSize::Bit | DataSize::BitPerChunk);
    Ok(match method {
        "tileHasLayer" => json!(d
            .tile(x, y)
            .is_some_and(|t| t.layers().any(|item| item == l))),
        "tileClearLayer" | "tileFillBits" => {
            if d.tile(x, y).is_none() {
                return Err("missing tile".into());
            }
            let tile = d.ensure_tile(x, y);
            if method == "tileClearLayer" {
                if !tile.layers().any(|key| key == l) {
                    return Ok(Value::Bool(false));
                }
                tile.clear_layer(l);
            } else if bit {
                let step = if l.size == DataSize::BitPerChunk {
                    16
                } else {
                    1
                };
                for v in (0..128).step_by(step) {
                    for u in (0..128).step_by(step) {
                        tile.set_value(l, u, v, 1);
                    }
                }
            } else {
                return Err("Layer is not bit sized".into());
            }
            Value::Bool(true)
        }
        "getBitLayerValueAt" => json!(bit && d.value(l, x, y) != 0),
        "getLayerValueAt" => json!(if bit { l.default } else { d.value(l, x, y) }),
        "getBitLayerCount" if bit => json!(d.bit_count(l, x, y, int(arg)?)),
        "getDistanceToEdge" if bit => json!(f64::from(d.distance_to_edge(l, x, y, real(arg)?))),
        "setBitLayerValueAt" | "setLayerValueAt" if bit == (method == "setBitLayerValueAt") => {
            let Some((tile, u, v)) = d.at_mut(x, y) else {
                return Ok(Value::Bool(false));
            };
            let n = if bit {
                u8::from(flag(arg)?)
            } else {
                u8::try_from(int(arg)?)?
            };
            if l.size == DataSize::Nibble && n > 15 {
                return Err("invalid nibble value".into());
            }
            Value::Bool(tile.write_layer_value(l, u, v, n))
        }
        _ => return Err("incorrect access method for layer data size".into()),
    })
}
