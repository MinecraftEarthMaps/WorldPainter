// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter SuperflatPreset. Keep numeric and named biomes separately
//! because the target Java level formats use different biome registries.
use crate::{anvil::Result, object_stream::Handle};
use fastnbt::{nbt, Value};
use std::collections::BTreeMap;

#[derive(Default, serde::Serialize)]
pub(crate) struct Preset<'a> {
    pub biome: i32,
    pub name: Option<&'a str>,
    pub layers: Vec<(&'a str, i32)>,
    pub structures: BTreeMap<String, BTreeMap<&'a str, &'a str>>,
    pub features: bool,
    pub lakes: bool,
}

impl<'a> Preset<'a> {
    // SuperflatPreset.fromMinecraft1_12_2. Invalid options cause
    // MapGenerator.fromLegacySettings to use the platform default.
    pub(crate) fn from_v3(value: &'a str) -> Option<Self> {
        let mut fields = value.trim_end_matches(';').split(';');
        if fields.next()? != "3" {
            return None;
        }
        let layers = fields.next()?;
        let mut preset = Self {
            biome: fields.next()?.parse().ok()?,
            ..Self::default()
        };
        for layer in layers.trim_end_matches(',').split(',') {
            let (name, thickness) = match layer.split_once('*') {
                Some((n, name)) => (name, n.parse().ok()?),
                None => (layer, 1),
            };
            preset.layers.push((name, thickness));
        }
        if let Some(structures) = fields.next() {
            for part in structures.trim_end_matches(',').split(',') {
                let mut params = BTreeMap::new();
                let key = if let Some((key, attrs)) = part.split_once('(') {
                    for pair in attrs.strip_suffix(')')?.trim_end_matches(' ').split(' ') {
                        let (name, value) = pair.split_once('=')?;
                        params.insert(name, value);
                    }
                    key
                } else {
                    part
                };
                let key = key.to_ascii_lowercase();
                if !matches!(
                    key.as_str(),
                    "village"
                        | "biome_1"
                        | "decoration"
                        | "stronghold"
                        | "mineshaft"
                        | "lake"
                        | "lava_lake"
                        | "dungeon"
                        | "oceanmonument"
                        | "desert_pyramid"
                        | "fortress"
                        | "mansion"
                        | "endcity"
                        | "pillager_outpost"
                        | "ruined_portal"
                        | "bastion_remnant"
                ) {
                    return None;
                }
                preset.structures.insert(key, params);
            }
        }
        preset.features = preset.structures.contains_key("decoration");
        preset.lakes =
            preset.structures.contains_key("lake") || preset.structures.contains_key("lava_lake");
        Some(preset)
    }

    pub fn load(
        world: &'a crate::world_io::World2,
        generator: Handle,
        version: i32,
    ) -> Result<Self> {
        let s = &world.stream;
        // Before version 7 World2 first consumed valid options into the
        // deprecated superflatPreset field. Version 9 migrates generatorOptions
        // directly, so only versions 7 and 8 retain the original string.
        if generator == Handle::default() && (7..9).contains(&s.int(world.source, "wpVersion", 0)) {
            if let Some(preset) = s
                .string_field(world.source, "generatorOptions")
                .and_then(Self::from_v3)
            {
                return Ok(preset);
            }
        }
        if s.reference(generator, "settings") == Handle::default() {
            return Ok(Self::default_for(version));
        }
        Self::read(s, generator, version <= 2230)
    }

    pub(crate) fn default_for(version: i32) -> Self {
        let grass = if version <= 1343 {
            "minecraft:grass"
        } else {
            "minecraft:grass_block"
        };
        Self {
            biome: 1,
            layers: vec![("minecraft:bedrock", 1), ("minecraft:dirt", 2), (grass, 1)],
            ..Self::default()
        }
    }

    pub(crate) fn read(
        s: &'a crate::object_stream::Stream,
        generator: Handle,
        include_structures: bool,
    ) -> Result<Self> {
        let p = s.reference(generator, "settings");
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
        if include_structures {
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
        let settings = self.modern_settings();
        nbt!({"type":key,"generator":{"type":"minecraft:flat","settings":settings}})
    }

    pub fn modern_settings(&self) -> Value {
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
        nbt!({
            "biome":biome,"features":(self.features as i8),"lakes":(self.lakes as i8),"layers":layers,
            "structures":{"stronghold":{},"structures":{}}
        })
    }
}
