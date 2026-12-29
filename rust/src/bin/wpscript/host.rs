// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::BufReader,
    path::Path,
};
use wp_slope::{
    anvil::Result,
    export_settings::WorldExportSettings,
    object_stream::Stream,
    tile::POPULATE,
    world_export::backup::Backup,
    world_io::{Anchor, World2},
};

#[derive(Default)]
pub struct Host {
    worlds: Vec<World2>,
    bitmaps: Vec<super::bitmap::Bitmap>,
    configs: Vec<Stream>,
    selected: Option<usize>,
}
fn index(v: &Value) -> Result<usize> {
    Ok(v.as_u64().ok_or("invalid scripting handle")?.try_into()?)
}
fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| "string argument required".into())
}
pub(super) fn reader(file: &str) -> Result<BufReader<File>> {
    Ok(BufReader::new(
        File::open(file).map_err(|e| format!("{file}: {e}"))?,
    ))
}
impl Host {
    pub fn invoke(&mut self, request: &str) -> Result<Value> {
        let a: Value = serde_json::from_str(request)?;
        let op = string(&a[0])?;
        match op {
            "heightMap" => {
                let file = string(&a[1])?;
                let image = super::bitmap::Bitmap::load(file, a[2].as_u64().map(|n| n as usize))?;
                let result = json!({"index":self.bitmaps.len(),"width":image.width,"height":image.height,"bitDepth":image.bits,"name":Path::new(file).file_name().and_then(|s|s.to_str())});
                self.bitmaps.push(image);
                Ok(result)
            }
            "sample" => {
                let image = self
                    .bitmaps
                    .get(index(&a[1])?)
                    .ok_or("unknown height map")?;
                Ok(json!(image.sample(
                    a[2].as_f64().ok_or("invalid x")? as i32,
                    a[3].as_f64().ok_or("invalid y")? as i32
                )))
            }
            "getenv" => Ok(json!(env::var(string(&a[1])?).ok())),
            "isFile" => Ok(json!(Path::new(string(&a[1])?).is_file())),
            "canonical" => Ok(json!(fs::canonicalize(string(&a[1])?)?)),
            "readString" => Ok(json!(fs::read_to_string(string(&a[1])?)?)),
            "config" => {
                let s = Stream::read(reader(string(&a[1])?)?)?;
                let &root = s.roots.first().ok_or("empty configuration")?;
                if s.class_name(root) != Some("org.pepsoft.worldpainter.Configuration") {
                    return Err("not a WorldPainter configuration".into());
                }
                let defaults = s.reference(root, "defaultTerrainAndLayerSettings");
                let result = json!({"index":self.configs.len(),"subsurface":s.text(s.reference(defaults,"subsurfaceMaterial"))});
                self.configs.push(s);
                Ok(result)
            }
            "selectConfig" => {
                let id = index(&a[1])?;
                if id >= self.configs.len() {
                    return Err("unknown configuration".into());
                }
                self.selected = Some(id);
                Ok(Value::Null)
            }
            "getWorld" => {
                let world = World2::load_file(reader(string(&a[1])?)?)?;
                let result = json!({"index":self.worlds.len(),"name":world.name});
                self.worlds.push(world);
                Ok(result)
            }
            "exportWorld" => {
                let world = self.worlds.get(index(&a[1])?).ok_or("unknown world")?;
                let dir = Path::new(string(&a[2])?);
                if !dir.is_dir() {
                    return Err(format!("{} is not a directory", dir.display()).into());
                }
                let name = world
                    .name
                    .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
                if matches!(name.as_str(), "" | "." | "..") {
                    return Err("invalid world name".into());
                }
                let settings = WorldExportSettings {
                    threads: env::var("WP_THREADS").ok().map(|s| s.parse()).transpose()?,
                    ..world.saved_export_settings()?
                };
                if settings.threads == Some(0) {
                    return Err("invalid WP_THREADS".into());
                }
                let (report, backup) = world.export_with_backup(
                    &dir.join(name),
                    &world.name,
                    &settings,
                    &Backup::Automatic,
                )?;
                if let Some(path) = backup {
                    eprintln!("Backup {}", path.display())
                }
                for pending in report.pending {
                    eprintln!("Incomplete export: {pending}")
                }
                Ok(Value::Null)
            }
            "dimension" => {
                let world = self.worlds.get_mut(index(&a[1])?).ok_or("unknown world")?;
                let id = i32::try_from(a[2].as_i64().ok_or("invalid dimension")?)?;
                if !(-3..=2).contains(&id) {
                    return Ok(Value::Null);
                }
                let anchor = Anchor {
                    dim: if id < 0 { -id - 1 } else { id },
                    role: "DETAIL".into(),
                    invert: id < 0,
                    id: 0,
                };
                let Some(project) = world.dimensions.get_mut(&anchor) else {
                    return Ok(Value::Null);
                };
                let d = &mut project.dimension;
                match string(&a[3])? {
                    "exists" => return Ok(json!(true)),
                    "getSeed" => return Ok(json!(d.seed().to_string())),
                    "getMinecraftSeed" => return Ok(json!(project.minecraft_seed.to_string())),
                    "setMinecraftSeed" => project.minecraft_seed = string(&a[4])?.parse()?,
                    "isPopulate" => return Ok(json!(d.populate)),
                    "setPopulate" => d.populate = a[4].as_bool().ok_or("boolean required")?,
                    "clearPopulate" => {
                        let coords: Vec<_> = d.tiles().map(|t| (t.x, t.y)).collect();
                        for (x, y) in coords {
                            d.ensure_tile(x, y).clear_layer(POPULATE);
                        }
                    }
                    _ => return Err("unknown dimension method".into()),
                }
                Ok(Value::Null)
            }
            _ => Err(format!("unsupported scripting operation {op}").into()),
        }
    }
}
