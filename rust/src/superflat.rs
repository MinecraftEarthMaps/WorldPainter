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
        Ok(preset)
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
