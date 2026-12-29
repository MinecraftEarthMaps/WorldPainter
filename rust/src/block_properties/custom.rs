// SPDX-License-Identifier: GPL-3.0-or-later
//! MaterialImporter CSV definitions, scoped to a native export.
use super::{matches_selector, Properties};
use crate::anvil::Result;
use std::{collections::HashMap, fs, path::Path};

#[derive(Default)]
pub struct CustomMaterials {
    specs: HashMap<String, Vec<(String, Properties)>>,
    entities: HashMap<String, Vec<String>>,
}

impl CustomMaterials {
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
            let props = Properties {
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
