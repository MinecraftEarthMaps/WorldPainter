// SPDX-License-Identifier: GPL-3.0-or-later
//! Mutable WorldExportSettings exposed to wpscript. Store updates in the
//! World2 graph so direct exports and subsequent project saves see one state.
use super::*;
use crate::object_stream::{
    schema::Graph,
    Field::{Number, Ref},
    Stream,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    dimensions: Option<Vec<i32>>,
    tiles: Option<Vec<Coordinates>>,
    steps: Option<Vec<String>>,
    #[serde(default)]
    hash_tiles: bool,
    #[serde(default)]
    immutable: bool,
}
impl WorldExportSettings {
    /// An exporter can be constructed with its own live selection. Never
    /// install that override on the world or persist it to the project.
    pub fn from_script(value: &Value) -> Result<Self> {
        let selection: Selection = serde_json::from_value(value.clone())?;
        let mut settings = Self::default();
        if let Some(dimensions) = selection.dimensions {
            settings.explicit_dimensions = true;
            settings.dimensions.extend(dimensions);
        }
        if let Some(tiles) = selection.tiles {
            settings.explicit_tiles = true;
            for point in tiles {
                if settings.tiles.insert(point) {
                    settings.tile_order.push(point);
                }
            }
            if selection.hash_tiles {
                crate::export::point_order::sort(&mut settings.tile_order);
            }
        }
        for step in selection.steps.into_iter().flatten() {
            settings.skip.insert(step.parse()?);
        }
        Ok(settings)
    }
}

impl Selection {
    fn encode(self, s: &mut Stream) -> Result<Handle> {
        let mut graph = Graph::new(&Stream::empty(), Vec::new(), &HashSet::new())?;
        let root;
        if self.immutable {
            root = graph.get("exportEverything")?;
        } else {
            let mut dims = Handle::default();
            let mut tiles = Handle::default();
            let mut steps = Handle::default();
            if let Some(values) = self.dimensions {
                let mut items = Vec::with_capacity(values.len());
                for n in values {
                    items.push(graph.object("java.lang.Integer", &[("value", Number(n.into()))])?);
                }
                dims = graph.ordered_set(items)?;
            }
            if let Some(mut values) = self.tiles {
                if self.hash_tiles {
                    crate::export::point_order::sort(&mut values);
                }
                let mut items = Vec::with_capacity(values.len());
                for (x, y) in values {
                    items.push(graph.object(
                        "java.awt.Point",
                        &[("x", Number(x.into())), ("y", Number(y.into()))],
                    )?);
                }
                tiles = graph.ordered_set(items)?;
            }
            if let Some(values) = self.steps {
                let mut items = Vec::with_capacity(values.len());
                for name in values {
                    name.parse::<Step>()?;
                    items.push(graph.get(&format!("step.{name}"))?);
                }
                steps = graph.ordered_set(items)?;
            }
            root = graph.object(
                "org.pepsoft.worldpainter.exporting.WorldExportSettings",
                &[
                    ("dimensionsToExport", Ref(dims)),
                    ("tilesToExport", Ref(tiles)),
                    ("stepsToSkip", Ref(steps)),
                ],
            )?;
        }
        s.import_graph(&graph.s, root)
    }
}

impl World2 {
    pub fn script_data_packs(&self) -> Result<Option<Vec<&str>>> {
        let s = &self.stream;
        let list = s.reference(self.source, "dataPacks");
        if list == Handle::default() {
            return Ok(None);
        }
        s.list(list)?
            .into_iter()
            .map(|file| {
                s.string_field(file, "path")
                    .ok_or_else(|| "missing data pack path".into())
            })
            .collect::<Result<Vec<_>>>()
            .map(Some)
    }

    pub fn set_script_data_packs(&mut self, paths: Option<Vec<String>>) -> Result<()> {
        let list = if let Some(paths) = paths {
            let mut graph = Graph::new(&Stream::empty(), Vec::new(), &HashSet::new())?;
            let mut files = Vec::with_capacity(paths.len());
            for path in paths {
                let text = graph.text(&path);
                files.push(graph.file(text)?);
            }
            let root = graph.list(files)?;
            self.stream.import_graph(&graph.s, root)?
        } else {
            Handle::default()
        };
        self.stream.set_field(self.source, "dataPacks", Ref(list))
    }

    pub fn script_export_settings(&self) -> Result<Value> {
        let s = &self.stream;
        let h = s.reference(self.source, "exportSettings");
        let opts = self.saved_export_settings()?;
        let legacy = s.int(self.source, "wpVersion", 0) < 11 && !s.legacy_world(self.source) && {
            let old = self.selection(self.source, s.int(self.source, "wpVersion", 0))?;
            !old.dimensions.is_empty() || !old.tiles.is_empty()
        };
        if !legacy && (h == Handle::default() || s.legacy_world(self.source)) {
            return Ok(Value::Null);
        }
        let dimensions = if legacy {
            let mut ids = opts.dimensions.into_iter().collect::<Vec<_>>();
            ids.sort_unstable();
            (!ids.is_empty()).then_some(ids)
        } else if opts.explicit_dimensions {
            Some(
                s.set_elements(s.reference(h, "dimensionsToExport"))?
                    .into_iter()
                    .map(|n| s.int(n, "value", 0))
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        let tiles = (opts.explicit_tiles || !opts.tile_order.is_empty()).then_some(opts.tile_order);
        let steps = s.reference(h, "stepsToSkip");
        let skipped = if !legacy && steps != Handle::default() {
            Some(
                s.set_elements(steps)?
                    .into_iter()
                    .filter_map(|v| s.text(v))
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        Ok(
            json!({"dimensions":dimensions,"tiles":tiles,"steps":skipped,
            "immutable":!legacy && s.class_name(h)==Some("org.pepsoft.worldpainter.exporting.WorldExportSettings$1")}),
        )
    }

    pub fn set_script_export_settings(&mut self, value: &Value) -> Result<()> {
        let s = &mut self.stream;
        let settings = match serde_json::from_value::<Option<Selection>>(value.clone())? {
            None => Handle::default(),
            Some(sel) => sel.encode(s)?,
        };
        if s.int(self.source, "wpVersion", 0) < 11 {
            // World2.readObject retires both legacy selections before a
            // script can replace or clear the current selection.
            for key in ["dimensionsToExport", "tilesToExport"] {
                s.set_field(self.source, key, Ref(Handle::default()))?;
            }
        }
        s.set_field(self.source, "exportSettings", Ref(settings))
    }
}
