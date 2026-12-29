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
    world_export::LayerScope,
    world_io::{Anchor, World2},
};
use shape::{Column, Shape};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};
type First = Vec<Box<dyn FirstPassLayerExporter>>;
type Second = Vec<Box<dyn SecondPassLayerExporter>>;
// TunnelLayer.readObject predates negative build heights. In those
// projects a zero flood level meant the tunnel was dry.
fn flood_level(s: &Stream, h: Handle) -> i32 {
    let level = s.int(h, "floodLevel", i32::MIN);
    if s.int(h, "wpVersion", 0) < 1 && level == 0 {
        i32::MIN
    } else {
        level
    }
}
#[derive(Clone)]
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
pub(crate) fn load(
    w: &World2,
    anchor: &Anchor,
    d: &Dimension,
    p: &mut NamedPalette,
    pending: &mut BTreeSet<String>,
    used: &mut BTreeSet<Anchor>,
    options: &crate::export_settings::WorldExportSettings,
) -> Result<(First, Second)> {
    Loader {
        w,
        p,
        pending,
        used,
        options,
        selection: (!options.tiles.is_empty()).then_some(&options.tiles),
        floors: BTreeMap::new(),
        active: BTreeSet::new(),
    }
    .layers(anchor, d, LayerScope::Main)
}

struct Loader<'a> {
    w: &'a World2,
    p: &'a mut NamedPalette,
    pending: &'a mut BTreeSet<String>,
    used: &'a mut BTreeSet<Anchor>,
    options: &'a crate::export_settings::WorldExportSettings,
    selection: Option<&'a HashSet<crate::export::Coordinates>>,
    floors: BTreeMap<Anchor, Arc<Dimension>>,
    active: BTreeSet<Anchor>,
}
impl Loader<'_> {
    fn layers(
        &mut self,
        anchor: &Anchor,
        d: &Dimension,
        scope: LayerScope,
    ) -> Result<(First, Second)> {
        // A floor may be reused by siblings, but cannot contain itself.
        if !self.active.insert(anchor.clone()) {
            return Err(format!("recursive tunnel floor dimension {anchor:?}").into());
        }
        let w = self.w;
        let s = &w.stream;
        let version = w.export_version()?;
        let mut layers = w
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h) == Some("org.pepsoft.worldpainter.layers.tunnel.TunnelLayer")
                    && scope.includes_custom(s, h)
                    && d.has_layer(l)
            })
            .collect::<Vec<_>>();
        layers.sort_by_key(|&(layer, _)| layer);
        // Resolve all owners before constructing exporters. A floor may
        // serve several tunnel masks in the same parent dimension.
        let mut owners = BTreeMap::<Anchor, BTreeSet<Layer>>::new();
        let mut resolved = Vec::new();
        for (layer, h) in layers {
            let floating =
                s.int(h, "wpVersion", 0) >= 4 && s.string_field(h, "mode") == Some("FLOATING");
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
                let project = w.dimensions.get_key_value(&a);
                if project.is_some() {
                    self.used.insert(a.clone());
                    owners.entry(a).or_default().insert(layer);
                } else {
                    let name = s.string_field(h, "name").unwrap_or("unnamed");
                    self.pending
                        .insert(format!("missing floor dimension for {name}"));
                    if floating {
                        continue;
                    }
                }
                project
            } else {
                None
            };
            resolved.push((layer, h, floating, custom));
        }
        for (key, masks) in &owners {
            if self.active.contains(key) {
                return Err(format!("recursive tunnel floor dimension {key:?}").into());
            }
            let project = &w.dimensions[key];
            let floor = match self.floors.entry(key.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(Arc::new(
                    w.expand_selected(&project.dimension, self.selection)?
                        .into_owned(),
                )),
            };
            crate::master::HeightMapTileFactory::complete_floor(
                w,
                project,
                Arc::make_mut(floor),
                d,
                masks,
                self.pending,
            )?;
        }
        let mut first: First = vec![];
        let mut second: Second = vec![];
        for (layer, h, floating, custom) in resolved {
            let decorations =
                decoration::Decorations::load(w, d, h, custom.is_some(), self.p, self.pending)?;
            let prepared = custom.map(|(key, _)| Arc::clone(&self.floors[key]));
            let biome_names = (version >= 2860).then(|| {
                let source = custom.map_or_else(|| &w.dimensions[anchor], |(_, floor)| floor);
                &source.custom_biomes
            });
            let shape = Arc::new(Shape::load(
                w,
                d,
                layer,
                h,
                prepared,
                biome_names,
                floating,
            )?);
            let (mut floor_first, features) = if let Some((floor_anchor, project)) = custom {
                let floor = shape.custom.as_deref().expect("prepared floor");
                let scope = if floating {
                    LayerScope::FloatingFloor
                } else {
                    LayerScope::CaveFloor
                };
                // World export step exclusions apply to the main layer set.
                // TunnelLayerExporter and FloatingLayerExporter build their
                // own lists without applying the Resources exclusion.
                let mut first =
                    w.first_layers(floor, project.source, self.p, false, self.pending, scope)?;
                let mut second =
                    w.feature_layers(floor, project.source, self.p, self.options, scope)?;
                let (nested_first, nested_second) = self.layers(floor_anchor, floor, scope)?;
                first.extend(nested_first);
                second.extend(nested_second);
                first.sort_by(|a, b| a.order().compare(b.order()));
                second.sort_by(|a, b| a.order().compare(b.order()));
                (first, second)
            } else {
                (vec![], vec![])
            };
            let carve = if floating {
                first.push(Box::new(floating::Floating::new(
                    shape.clone(),
                    std::mem::take(&mut floor_first),
                    s,
                    h,
                    // FloatingLayerExporter checks the chunk capability.
                    // MC115AnvilChunk stores 3D cells even on the 2D platform.
                    version >= 2230,
                )));
                None
            } else {
                Some(carve::Carve::load(
                    s,
                    h,
                    d.seed(),
                    custom.is_some(),
                    version,
                    self.p,
                )?)
            };
            second.push(Box::new(Tunnel {
                shape,
                decorations,
                first: floor_first,
                features,
                carve,
            }));
        }
        self.active.remove(anchor);
        Ok((first, second))
    }
}
impl SecondPassLayerExporter for Tunnel {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(self.shape.layer)
    }
    fn priority(&self) -> i32 {
        self.shape.order.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.shape.order.index
    }
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        self.shape.order.view()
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
