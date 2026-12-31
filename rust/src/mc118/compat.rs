// SPDX-License-Identifier: GPL-3.0-or-later
//! Prove the common case at the serialization boundary. Only accept unchanged,
//! audited modern palettes. Legacy, substitutions, modded names, block entities
//! and any later fixup not matching the receipt go to the full application gate.
use fastnbt::Value;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

#[derive(Deserialize)]
struct Registry {
    blocks: HashMap<String, HashMap<String, Vec<String>>>,
    biomes: HashSet<String>,
    bounds: [i64; 4],
    #[serde(skip)]
    root: PathBuf,
}

impl Registry {
    fn block(&self, state: &Value) -> bool {
        let Value::Compound(entry) = state else {
            return false;
        };
        let Some(Value::String(name)) = entry.get("Name") else {
            return false;
        };
        let Some(valid) = self.blocks.get(name) else {
            return false;
        };
        match entry.get("Properties") {
            None => true,
            Some(Value::Compound(props)) => props.iter().all(|(k,v)| {
                matches!(v,Value::String(s) if valid.get(k).is_some_and(|options|options.contains(s)))
            }),
            _=>false,
        }
    }

    fn accepts(&self, tag: &Value, x: i32, z: i32) -> bool {
        let Value::Compound(chunk) = tag else {
            return false;
        };
        if chunk.get("xPos") != Some(&Value::Int(x))
            || chunk.get("zPos") != Some(&Value::Int(z))
            || !matches!(chunk.get("Status"),Some(Value::String(s)) if s=="full")
        {
            return false;
        }
        let Some(Value::List(sections)) = chunk.get("sections") else {
            return false;
        };
        if sections.is_empty() {
            let [left, top, right, bottom] = self.bounds;
            let (x, z) = (i64::from(x) * 16, i64::from(z) * 16);
            return x >= right || x + 16 <= left || z >= bottom || z + 16 <= top;
        }
        let mut biomes = false;
        for section in sections {
            let Value::Compound(fields) = section else {
                return false;
            };
            for key in ["block_states", "biomes"] {
                if key == "biomes" && !fields.contains_key(key) {
                    continue;
                }
                let Some(Value::Compound(group)) = fields.get(key) else {
                    return false;
                };
                let Some(Value::List(palette)) = group.get("palette") else {
                    return false;
                };
                if palette.is_empty() {
                    return false;
                }
                if key == "biomes" {
                    biomes = true;
                    if !palette
                        .iter()
                        .all(|v| matches!(v,Value::String(s) if self.biomes.contains(s)))
                    {
                        return false;
                    }
                } else if !palette.iter().all(|v| self.block(v)) {
                    return false;
                }
            }
        }
        biomes
    }
}

pub(super) struct Receipt {
    registry: &'static Registry,
    coords: (i32, i32),
    records: Mutex<Option<HashMap<usize, u32>>>,
}
impl Receipt {
    pub(super) fn new(coords: (i32, i32)) -> Option<Self> {
        static REGISTRY: OnceLock<Option<Registry>> = OnceLock::new();
        let registry = REGISTRY
            .get_or_init(|| {
                if !crate::world_io::platform::mcem() {
                    return None;
                }
                let root =
                    PathBuf::from(std::env::var_os("MCEM_COMPAT_V1").filter(|s| !s.is_empty())?);
                let mut registry: Registry =
                    serde_json::from_slice(&std::fs::read(root.join("registry.json")).ok()?)
                        .ok()?;
                registry.root = root;
                Some(registry)
            })
            .as_ref()?;
        Some(Self {
            registry,
            coords,
            records: Mutex::new(Some(HashMap::new())),
        })
    }

    pub(super) fn accepts(&self, tag: &Value, c: &super::Chunk) -> bool {
        c.nbt.block_entities.is_empty()
            && (c.x.div_euclid(32), c.z.div_euclid(32)) == self.coords
            && self.registry.accepts(tag, c.x, c.z)
    }

    pub(super) fn record(&self, c: &super::Chunk, bytes: &[u8], valid: bool) {
        let index = (c.x.rem_euclid(32) + 32 * c.z.rem_euclid(32)) as usize;
        let crc = valid.then(|| crc32fast::hash(bytes));
        let mut records = self.records.lock().unwrap();
        if let (Some(records), Some(crc)) = (records.as_mut(), crc) {
            if records.insert(index, crc).is_none() {
                return;
            }
        }
        *records = None;
    }

    pub(super) fn finish(self) {
        let (rx, rz) = self.coords;
        let path = self.registry.root.join(format!("r.{rx}.{rz}.mca.json"));
        // A repeated write must invalidate any earlier proof, even on failure.
        let _ = std::fs::remove_file(&path);
        if let Some(records) = self.records.into_inner().unwrap() {
            if let Ok(data) = serde_json::to_vec(&records) {
                let _ = std::fs::write(path, data);
            }
        }
    }
}
