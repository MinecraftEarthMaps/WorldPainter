// SPDX-License-Identifier: GPL-3.0-or-later
//! CustomBiome is ordered dimension metadata. Only IDs representable in a
//! tile's byte layer can participate in the chunk export lookup.
use super::*;
use crate::object_stream::Field::{Number, Ref};

pub struct CustomBiome {
    pub id: i32,
    pub name: String,
    pub colour: i32,
    pub pattern: Option<Vec<u8>>,
}

impl World2 {
    pub fn set_custom_biomes(
        &mut self,
        anchor: &Anchor,
        biomes: Option<Vec<CustomBiome>>,
    ) -> Result<()> {
        let project = self.dimensions.get_mut(anchor).ok_or("missing dimension")?;
        let s = &mut self.stream;
        let mut names = HashMap::new();
        let list = if let Some(biomes) = biomes {
            let mut values = Vec::with_capacity(biomes.len());
            for biome in biomes {
                let name = s.text_node(&biome.name);
                if let Ok(id) = u8::try_from(biome.id) {
                    names.insert(id, biome.name);
                }
                let pattern = biome
                    .pattern
                    .map(|bytes| {
                        s.append_node(Node::PrimitiveArray(b'B', bytes, Handle::default()))
                    })
                    .unwrap_or_default();
                values.push(s.object(
                    "org.pepsoft.worldpainter.biomeschemes.CustomBiome",
                    &[
                        ("id", Number(biome.id.into())),
                        ("name", Ref(name)),
                        ("colour", Number(biome.colour.into())),
                        ("storedPattern", Ref(pattern)),
                    ],
                ));
            }
            s.append_node(Node::Objects(values, Handle::default()))
        } else {
            Handle::default()
        };
        s.set_field(project.source, "customBiomes", Ref(list))?;
        project.custom_biomes = names;
        Ok(())
    }
}
