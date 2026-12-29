// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore TunnelLayerExporter and FloatingLayerExporter.
mod carve;
pub(crate) mod decoration;
mod floating;
mod shape;
use crate::{
    anvil::Result,
    chunk_factory::{
        Chunk, ColumnMode, FirstPassLayerExporter, TerrainPalette, WorldPainterChunkFactory,
    },
    dimension::{Dimension, Realm},
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    mixed_material::MixedMaterial,
    object_stream::{Handle, Stream},
    random::Random,
    tile::{Layer, Tile, BIOME, FLOOD_WITH_LAVA, VOID},
    world_io::{Anchor, ProjectDimension, World2},
};
use shape::{Column, Shape};
use std::{collections::BTreeSet, sync::Arc};
type First = Vec<Box<dyn FirstPassLayerExporter>>;
type Second = Vec<Box<dyn SecondPassLayerExporter>>;
struct Tunnel {
    shape: Arc<Shape>,
    first: First,
    features: Second,
    carve: Option<carve::Carve>,
    decorations: decoration::Decorations,
}
fn biome(d: &Dimension, x: i32, y: i32) -> u8 {
    let id = d.value(BIOME, x, y);
    if id == 255 {
        d.auto_biome(
            x,
            y,
            match d.realm {
                Realm::Normal => 1,
                Realm::Nether => 8,
                Realm::End => 9,
            },
        )
    } else {
        id
    }
}
fn set_biome(c: &mut Chunk, x: i32, y: i32, z: i32, id: u8) {
    if (c.min..c.max).contains(&z) {
        c.biomes[((z >> 2) - (c.min >> 2)) as usize][((x & 15) / 4 + (y & 12)) as usize] = id;
    }
}
pub(crate) fn load(
    w: &World2,
    anchor: &Anchor,
    d: &Dimension,
    p: &mut NamedPalette,
    pending: &mut BTreeSet<String>,
    used: &mut BTreeSet<Anchor>,
    skip_resources: bool,
) -> Result<(First, Second)> {
    let s = &w.stream;
    let mut layers = w
        .layers
        .values()
        .copied()
        .filter(|&(l, h)| {
            s.class_name(h) == Some("org.pepsoft.worldpainter.layers.tunnel.TunnelLayer")
                && s.exports_custom_layer(h)
                && d.has_layer(l)
        })
        .collect::<Vec<_>>();
    layers.sort_by_key(|&(_, h)| {
        let pal = s.string_field(h, "palette");
        (pal.is_none(), pal, s.string_field(h, "name"))
    });
    let mut first: First = vec![];
    let mut second: Second = vec![];
    for (layer, h) in layers {
        let floating = s.string_field(h, "mode") == Some("FLOATING");
        let name = s.string_field(h, "name").unwrap_or("unnamed");
        let custom = if floating || s.string_field(h, "floorMode") == Some("CUSTOM_DIMENSION") {
            let a = Anchor {
                role: if floating {
                    "FLOATING_FLOOR"
                } else {
                    "CAVE_FLOOR"
                }
                .into(),
                id: s.int(s.reference(h, "floorDimensionId"), "value", -1),
                ..anchor.clone()
            };
            let project = w.dimensions.get(&a);
            if project.is_some() {
                used.insert(a);
            } else {
                pending.insert(format!("missing floor dimension for {name}"));
                if floating {
                    continue;
                }
            }
            project
        } else {
            None
        };
        if floating && s.string_field(h, "bottomEdgeShape") == Some("SMOOTH") {
            pending.insert(format!("{name} uses provisional smooth floating edges"));
        }
        let decorations = decoration::Decorations::load(w, d, h, custom.is_some(), p, pending)?;
        let shape = Arc::new(Shape::load(w, d, layer, h, custom)?);
        let (mut floor_first, features) = if let Some(project) = custom {
            let floor = &project.dimension;
            (
                w.first_layers(floor, project.source, p, skip_resources)?,
                w.feature_layers(floor, project.source, p, false)?,
            )
        } else {
            (vec![], vec![])
        };
        let carve = if floating {
            first.push(Box::new(floating::Floating::new(
                shape.clone(),
                std::mem::take(&mut floor_first),
                s,
                h,
            )));
            None
        } else {
            Some(carve::Carve::load(s, h, d.seed(), custom.is_some(), p)?)
        };
        second.push(Box::new(Tunnel {
            shape,
            decorations,
            first: floor_first,
            features,
            carve,
        }));
    }
    Ok((first, second))
}
impl SecondPassLayerExporter for Tunnel {
    fn priority(&self) -> i32 {
        self.shape.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.shape.index
    }
    fn margin(&self) -> i32 {
        self.features
            .iter()
            .map(|l| l.margin())
            .max()
            .unwrap_or(1)
            .max(self.decorations.margin())
    }
    fn supports(&self, s: Stage) -> bool {
        s == Stage::AddFeatures || self.carve.is_some()
    }
    fn render(
        &mut self,
        stage: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        if stage == Stage::Carve {
            if let Some(carve) = &mut self.carve {
                carve.apply(&self.shape, &mut self.first, d, r, p)?;
            }
        }
        if let Some(floor) = &self.shape.custom {
            for l in self.features.iter_mut().filter(|l| l.supports(stage)) {
                l.render(stage, floor, r, p)?;
            }
        }
        if stage == Stage::AddFeatures {
            self.decorations.apply(&self.shape, d, r, p)?;
        }
        Ok(())
    }
    fn finish(&mut self, _: &Dimension, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        if let Some(floor) = &self.shape.custom {
            for l in &mut self.features {
                l.finish(floor, r, p)?;
            }
        }
        self.decorations.finish(r, p)
    }
    fn after_fixups(&mut self, _: &Dimension, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        if let Some(floor) = &self.shape.custom {
            for l in &mut self.features {
                l.after_fixups(floor, r, p)?;
            }
        }
        Ok(())
    }
    fn defers_objects(&self) -> bool {
        self.decorations.defers_objects() || self.features.iter().any(|l| l.defers_objects())
    }
    fn take_objects(&mut self, out: &mut Vec<crate::objects::layer::ObjectFixup>) {
        for l in &mut self.features {
            l.take_objects(out);
        }
        self.decorations.take_objects(out);
    }
    fn discard_fixups(&mut self) {
        self.decorations.discard();
        for l in &mut self.features {
            l.discard_fixups();
        }
    }
}
