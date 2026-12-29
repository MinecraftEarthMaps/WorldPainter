// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter SuperflatPreset. Keep numeric and named biomes separately
//! because the target Java level formats use different biome registries.
use crate::{
    anvil::Result,
    object_stream::{Handle, Stream},
};
use fastnbt::{nbt, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Preset<'a> {
    pub biome: i32,
    pub name: Option<&'a str>,
    pub layers: Vec<(&'a str, i32)>,
    pub structures: BTreeMap<String, BTreeMap<&'a str, &'a str>>,
    pub features: bool,
    pub lakes: bool,
}

impl<'a> Preset<'a> {
    pub fn load(s: &'a Stream, generator: Handle, version: i32) -> Result<Self> {
        let p = s.reference(generator, "settings");
        if p == Handle::default() {
            let grass = if version <= 1343 {
                "minecraft:grass"
            } else {
                "minecraft:grass_block"
            };
            return Ok(Self {
                biome: 1,
                layers: vec![("minecraft:bedrock", 1), ("minecraft:dirt", 2), (grass, 1)],
                ..Self::default()
            });
        }
        let mut preset = Self {
            biome: s.int(p, "biome", 1),
            name: s.string_field(p, "biomeName"),
            features: s.int(p, "features", 0) != 0,
            lakes: s.int(p, "lakes", 0) != 0,
            ..Self::default()
        };
        for layer in s.list(s.reference(p, "layers"))? {
            preset.layers.push((
                s.string_field(layer, "materialName")
                    .ok_or("missing Superflat layer material")?,
                s.int(layer, "thickness", 1),
            ));
        }
        if version <= 2230 {
            // SuperflatPreset.readObject converts Set<Structure> to a map
            // with an empty parameter compound for each entry.
            let legacy = s.reference(p, "structures");
            let entries = if legacy != Handle::default() {
                s.set_elements(legacy)?
                    .into_iter()
                    .map(|k| (k, Handle::default()))
                    .collect()
            } else {
                s.entries(s.reference(p, "structuresMap"))?
            };
            for (key, map) in entries {
                let name = s
                    .text(key)
                    .ok_or("invalid structure name")?
                    .to_ascii_lowercase();
                let params = preset.structures.entry(name).or_default();
                for (k, v) in s.entries(map)? {
                    params.insert(
                        s.text(k).ok_or("invalid structure key")?,
                        s.text(v).ok_or("invalid structure value")?,
                    );
                }
            }
        }
        Ok(preset)
    }

    // SuperflatPreset.toMinecraft1_12_2
    pub fn legacy_string(&self) -> String {
        let layers = self
            .layers
            .iter()
            .map(|&(block, n)| {
                if n == 1 {
                    block.to_owned()
                } else {
                    format!("{n}*{block}")
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let structures = self
            .structures
            .iter()
            .map(|(key, params)| {
                if params.is_empty() {
                    return key.clone();
                }
                let attrs = params
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("{key}({attrs})")
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("3;{layers};{};{structures}", self.biome)
    }

    // SuperflatPreset.toMinecraft1_15_2 alone narrows thickness to a short.
    pub fn compound(&self) -> Value {
        let biome = self
            .name
            .unwrap_or_else(|| crate::mc115::biome_name(self.biome));
        let layers = self
            .layers
            .iter()
            .map(|&(block, n)| nbt!({"block":block,"height":(n as i16)}))
            .collect::<Vec<_>>();
        nbt!({"biome":biome,"layers":layers,"structures":(&self.structures)})
    }

    pub fn dimension(&self, key: &str) -> Value {
        let biome = self
            .name
            .or_else(|| {
                u8::try_from(self.biome)
                    .ok()
                    .and_then(crate::mc118::modern_id)
            })
            .unwrap_or("minecraft:plains");
        let layers = self
            .layers
            .iter()
            .map(|&(block, height)| nbt!({"block":block,"height":height}))
            .collect::<Vec<_>>();
        nbt!({"type":key,"generator":{"type":"minecraft:flat","settings":{
            "biome":biome,"features":(self.features as i8),"lakes":(self.lakes as i8),"layers":layers,
            "structures":{"stronghold":{},"structures":{}}
        }}})
    }
}
