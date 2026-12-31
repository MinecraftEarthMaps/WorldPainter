// SPDX-License-Identifier: GPL-3.0-or-later
//! MaterialImporter CSV definitions, scoped to a native export.
use super::{matches_selector, Properties};
use crate::anvil::Result;
use std::{
    collections::BTreeSet,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct CustomMaterials {
    specs: HashMap<String, Vec<(String, Properties)>>,
    entities: HashMap<String, Vec<String>>,
}

fn config_dir() -> Option<PathBuf> {
    let snapshot = crate::is_snapshot();
    let app = if snapshot {
        "WorldPainter [SNAPSHOT]"
    } else {
        "WorldPainter"
    };
    let env = |name| {
        std::env::var_os(name)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        if let Some(base) = env("APPDATA") {
            return Some(base.join(app));
        }
    }
    let home = env("HOME").or_else(|| env("USERPROFILE"))?;
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Application Support").join(app));
    }
    let name = if snapshot {
        "worldpainter-snapshot"
    } else {
        "worldpainter"
    };
    let old = home.join(format!(".{name}"));
    Some(if old.is_dir() {
        old
    } else {
        env("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local/share"))
            .join(name)
    })
}

/// Material.PropertyDescriptor.fromString and MaterialImporter's unique key check.
fn descriptors(fields: Option<&str>) -> Result<BTreeSet<&str>> {
    let mut keys = BTreeSet::new();
    if let Some(fields) = fields {
        for descriptor in fields.trim_end_matches(',').split(',') {
            let (key, kind) = descriptor
                .split_once(':')
                .ok_or("missing material property type")?;
            if !keys.insert(key) {
                return Err(format!("duplicate material property {key}").into());
            }
            if kind == "b" {
                continue;
            }
            if let Some(range) = kind.strip_prefix("i[").and_then(|v| v.strip_suffix(']')) {
                let (min, max) = range
                    .split_once('-')
                    .ok_or("missing integer property range")?;
                min.parse::<i32>()?;
                max.parse::<i32>()?;
            } else if !(kind.starts_with("e[") && kind.ends_with(']')) {
                return Err(format!("invalid material property {descriptor}").into());
            }
        }
    }
    Ok(keys)
}

impl CustomMaterials {
    pub(crate) fn load(sources: &[PathBuf], pending: &mut BTreeSet<String>) -> Result<Self> {
        let mut result = Self::default();
        let defaults;
        let sources = if sources.is_empty() {
            let Some(dir) = config_dir()
                .map(|p| p.join("materials"))
                .filter(|p| p.is_dir())
            else {
                return Ok(result);
            };
            defaults = [dir];
            &defaults[..]
        } else {
            sources
        };
        let mut files = BTreeSet::new();
        for source in sources {
            if source.is_dir() {
                for entry in fs::read_dir(source)? {
                    let path = entry?.path();
                    if path.is_file()
                        && path
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
                    {
                        files.insert(path);
                    }
                }
            } else if source.is_file() {
                files.insert(source.clone());
            } else {
                return Err(format!("missing material source {}", source.display()).into());
            }
        }
        for file in files {
            if let Err(e) = result.import(&file) {
                pending.insert(format!("custom materials {}: {e}", file.display()));
            }
        }
        Ok(result)
    }

    /// Like MaterialImporter, retain rows preceding a malformed definition.
    pub fn import(&mut self, path: &Path) -> Result<()> {
        let mut csv = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(fs::File::open(path)?);
        let headers = csv.headers()?.clone();
        for row in csv.records() {
            let row = row?;
            let get = |key: &str| {
                headers
                    .iter()
                    .position(|s| s == key)
                    .and_then(|i| row.get(i))
                    .filter(|v| !v.is_empty())
            };
            let name = get("name").ok_or("missing material name")?;
            let (namespace, simple) = name
                .split_once(':')
                .ok_or("expected a namespaced material")?;
            if namespace.is_empty() || simple.is_empty() {
                return Err("empty material namespace or name".into());
            }
            let key = name.strip_prefix("minecraft:").unwrap_or(name);
            let flag = |k, default| get(k).map_or(default, |v| v.eq_ignore_ascii_case("true"));
            let light = |k, default| -> Result<u8> {
                let v = get(k).map(str::parse).transpose()?.unwrap_or(default);
                if v > 15 {
                    return Err(format!("invalid {k} for {name}").into());
                }
                Ok(v)
            };
            let guessed = Properties::guess(name);
            let plant = !name.ends_with("_block")
                && !guessed.tree_related
                && [
                    "leaf",
                    "vine",
                    "fungus",
                    "roots",
                    "azalea",
                    "flowering",
                    "lichen",
                    "stem",
                    "blossom",
                ]
                .iter()
                .any(|word| name.contains(word));
            let insubstantial = flag("insubstantial", plant);
            let tree = flag("treeRelated", guessed.tree_related);
            let vegetation = flag("vegetation", !tree && plant);
            let natural = vegetation
                || tree
                || ((plant || guessed.tree_related) && !name.contains("stripped"));
            if let Some(colour) = get("colour") {
                u32::from_str_radix(colour, 16)?;
            }
            let keys = descriptors(get("properties"))?;
            let props = Properties {
                waterloggable: keys.contains("waterlogged"),
                snowy: keys.contains("snowy").then_some(false),
                vertical: get("vertical_orientation_scheme").and_then(|v| {
                    match v.to_ascii_lowercase().as_str() {
                        "none" => Some("none"),
                        "half" => Some("half"),
                        "up" => Some("up"),
                        "up_down" => Some("up_down"),
                        "type" => Some("type"),
                        "vertical_direction" => Some("vertical_direction"),
                        _ => None,
                    }
                }),
                horizontal: get("horizontal_orientation_schemes").map(|v| {
                    match v.trim().to_ascii_lowercase().as_str() {
                        "cardinal_directions" => "north",
                        "axis" => "axis",
                        "facing" => "facing",
                        "facing_asym" => "facing_asym",
                        "rotation" => "rotation",
                        "shape" => "shape",
                        "stair_corner" => "stair_corner",
                        "type" => "type",
                        "hinge" => "hinge",
                        // An explicit but unrecognised scheme also suppresses inference in Material.
                        _ => "none",
                    }
                }),
                opacity: light("opacity", guessed.opacity)?,
                receives_light: flag(
                    "receivesLight",
                    guessed.receives_light
                        || matches!(name, "minecraft:dirt_path" | "minecraft:grass_path"),
                ),
                insubstantial,
                // MaterialImporter reads the same column for both flags.
                very_insubstantial: flag("insubstantial", insubstantial || name.contains("leaves")),
                resource: flag("resource", guessed.resource),
                tile_entity: flag("tileEntity", false),
                tree_related: tree,
                vegetation,
                block_light: light("blockLight", 0)?,
                natural: flag("natural", natural),
                watery: flag("watery", false),
                ..Default::default()
            };
            if props.tile_entity {
                let id = get("tileEntityId").ok_or("missing tileEntityId")?;
                self.entities.entry(id.into()).or_default().push(key.into());
            }
            self.specs
                .entry(key.into())
                .or_default()
                .push((get("discriminator").unwrap_or("").into(), props));
        }
        Ok(())
    }

    pub fn resolve(&self, state: &str) -> Properties {
        Properties::resolve_with(state, Some(self))
    }

    pub(super) fn lookup(&self, name: &str, fields: &str, builtin: bool) -> Option<Properties> {
        let rows = self.specs.get(name)?;
        rows.iter()
            .find(|(selector, _)| {
                (!builtin && rows.len() == 1) || matches_selector(selector, fields)
            })
            .map(|r| r.1)
    }

    pub fn entity_blocks(&self, id: &str) -> Option<&[String]> {
        self.entities.get(id).map(Vec::as_slice)
    }
}
