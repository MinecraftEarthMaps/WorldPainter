// SPDX-License-Identifier: GPL-3.0-or-later
//! Resolve filter handles once per MappingOp. A combined filter can read
//! another dimension while the destination is being edited.
use super::{assets::LayerAsset, mapping::anchor};
use serde::Deserialize;
use std::collections::BTreeMap;
use worldpainter::{
    anvil::Result,
    dimension::{Dimension, TerrainBiomes},
    script_filter::{FilterSource, ScriptFilter},
    world_io::{Anchor, World2},
};

#[derive(Clone, Deserialize)]
pub struct Source {
    #[serde(flatten)]
    anchor: Anchor,
    loose: Option<usize>,
}

#[derive(Deserialize)]
pub struct Spec {
    steps: Vec<(String, Option<i32>, Option<usize>)>,
    dimension: Option<(usize, Source)>,
}

struct Stage<'a>(ScriptFilter, Option<&'a Dimension>);

pub struct Chain<'a>(Vec<Stage<'a>>, &'a TerrainBiomes);
type Key = (usize, Anchor);
impl<'a> Chain<'a> {
    pub fn prepare(
        specs: &[Spec],
        target: Option<(usize, i32)>,
        biomes: &'a TerrainBiomes,
        worlds: &'a mut [World2],
        loose: impl Fn(usize, usize, &Anchor) -> Result<&'a Dimension>,
        layers: &mut Vec<LayerAsset>,
    ) -> Result<(Self, Option<&'a mut Dimension>)> {
        let key = |(world, id)| -> Result<Key> { Ok((world, anchor(id)?)) };
        let dest = target.map(key).transpose()?;
        let mut stages = Vec::with_capacity(specs.len());
        let mut sources = Vec::new();
        for Spec { steps, dimension } in specs {
            if steps.is_empty() {
                continue;
            }
            // MappingOp binds only top-level DefaultFilter instances.
            // A nested selector retains its own setDimension binding.
            let (id, dim) = dimension.clone().ok_or("filter has no dimension")?;
            let mut filter = ScriptFilter::default();
            for (name, n, i) in steps {
                let layer = match i {
                    Some(i) => Some(LayerAsset::bind(layers, *i, id, worlds)?),
                    None => None,
                };
                filter.push(name, *n, layer)?;
            }
            worlds.get(id).ok_or("unknown filter world")?;
            // A detached source can share its anchor with the mapping
            // target, but never shares its buffers.
            if let Some(slot) = dim.loose {
                stages.push(Stage(filter, Some(loose(slot, id, &dim.anchor)?)));
                continue;
            }
            let source = (id, dim.anchor);
            if Some(&source) != dest.as_ref() {
                sources.push((stages.len(), source));
            }
            stages.push(Stage(filter, None));
        }
        if sources.is_empty() {
            let destination = dest.and_then(|(wi, a)| {
                worlds
                    .get_mut(wi)?
                    .dimensions
                    .get_mut(&a)
                    .map(|p| &mut p.dimension)
            });
            return Ok((Self(stages, biomes), destination));
        }
        // Split disjoint borrows. Filters reading the destination must see
        // earlier writes in the same x-major traversal, never a snapshot.
        let mut destination = None;
        let mut others = BTreeMap::new();
        for (wi, w) in worlds.iter_mut().enumerate() {
            for (a, p) in &mut w.dimensions {
                if dest.as_ref().is_some_and(|(i, k)| *i == wi && k == a) {
                    destination = Some(&mut p.dimension);
                } else {
                    others.insert((wi, a.clone()), &p.dimension);
                }
            }
        }
        for (i, source) in sources {
            let Stage(_, d) = &mut stages[i];
            *d = Some(*others.get(&source).ok_or("missing filter dimension")?);
        }
        Ok((Self(stages, biomes), destination))
    }

    // Only selectors bound to the mapping destination can use this tile.
    pub fn required_grid<'t>(&self, tile: &'t worldpainter::tile::Tile) -> Option<(&'t [u8], u8)> {
        self.0.iter().find_map(|stage| match stage {
            Stage(filter, None) => filter.required_grid(tile),
            _ => None,
        })
    }

    pub fn needs_target_slopes(&self) -> bool {
        self.0
            .iter()
            .any(|s| matches!(s, Stage(f, None) if f.needs_slope()))
    }

    pub fn strength(
        &self,
        target: Option<FilterSource<'_>>,
        x: i32,
        y: i32,
        mut strength: f32,
    ) -> f32 {
        if strength <= 0.0 {
            return 0.0;
        }
        for Stage(filter, d) in &self.0 {
            let Some(source) = d.map(FilterSource::Dimension).or(target) else {
                return 0.0;
            };
            strength = filter.modify_at(source, x, y, strength, self.1);
            if strength <= 0.0 {
                return 0.0;
            }
        }
        strength
    }
}

// Virtual dimensions (e.g. ScaledDimension) have no stored dimension ID.
// Query their accessors lazily, without borrowing the host across a callback.
use rquickjs::{function::Func, Exception, Function, Object, Result as JsResult};
use worldpainter::{
    script_filter::FilterCell,
    terrain::Terrain,
    tile::{DataSize, Layer, LayerId, ANNOTATIONS, BIOME},
};

struct ViewCell<'js>(Function<'js>);
impl FilterCell for ViewCell<'_> {
    type Error = rquickjs::Error;

    fn terrain(&self) -> JsResult<Option<Terrain>> {
        Ok(self.0.call::<_, Option<u8>>(("terrain",))?.map(Terrain))
    }
    fn value(&self, layer: Layer) -> JsResult<u8> {
        let name = match layer.id {
            LayerId::Builtin(name) => name,
            LayerId::Project(_) => "layer",
        };
        self.0.call(("value", name))
    }
    fn water(&self) -> JsResult<i32> {
        self.0.call(("water",))
    }
    fn height(&self) -> JsResult<i32> {
        self.0.call(("height",))
    }
    fn auto_biome(&self) -> JsResult<i32> {
        self.0.call(("autoBiome",))
    }
    fn slope(&self) -> JsResult<f32> {
        self.0.call(("slope",))
    }
}

// Compile a single selector or the selection/height/slope portion of a
// DefaultFilter. The script holds the actual layer and supplies its value.
fn view_filter(json: &str, kind: &str) -> Result<ScriptFilter> {
    let steps: Vec<(String, Option<i32>, Option<usize>)> = serde_json::from_str(json)?;
    let layer = match kind {
        "Biome" => Some(BIOME),
        "Annotations" => Some(ANNOTATIONS),
        "" => None,
        size => Some(Layer::project(
            0,
            "layer",
            match size {
                "BIT" => DataSize::Bit,
                "BIT_PER_CHUNK" => DataSize::BitPerChunk,
                "NIBBLE" => DataSize::Nibble,
                _ => DataSize::Byte,
            },
            0,
        )),
    };
    let mut filter = ScriptFilter::default();
    for (name, value, _) in steps {
        filter.push(&name, value, layer)?;
    }
    Ok(filter)
}

// DefaultFilter.toString prints the single-precision gradient, not degrees.
fn gradient_label(degrees: i32) -> String {
    let slope = ScriptFilter::gradient(degrees);
    if slope == 0.0 || (0.001..1e7).contains(&slope.abs()) {
        return format!("{slope:?}");
    }
    let text = format!("{slope:E}");
    match text.split_once('E') {
        Some((mantissa, power)) if !mantissa.contains('.') => format!("{mantissa}.0E{power}"),
        _ => text,
    }
}

pub fn install(globals: &Object<'_>) -> JsResult<()> {
    globals.set("__gradientLabel", Func::from(gradient_label))?;
    globals.set(
        "__viewFilter",
        Func::from(|ctx: rquickjs::Ctx, json: String, kind: String| {
            let filter = view_filter(&json, &kind)
                .map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
            Ok::<_, rquickjs::Error>(Func::from(move |read: Function, strength: f32| {
                filter.modify_cell(&ViewCell(read), strength)
            }))
        }),
    )
}
