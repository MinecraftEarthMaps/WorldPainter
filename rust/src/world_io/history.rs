// SPDX-License-Identifier: GPL-3.0-or-later
//! HistoryEntry and the live World2 history exposed by ScriptingContext.
use super::*;
use crate::object_stream::{
    schema::Graph,
    Field::{Number, Ref},
};
use serde_json::{json, Value};

fn user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default()
}

impl World2 {
    pub fn history_defaults() -> Result<Value> {
        let g = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        Ok(
            json!({"wpVersion":g.s.text(g.get("version")?), "wpBuild":g.s.text(g.get("build")?), "userId":user()}),
        )
    }

    pub fn script_history(&self) -> Result<Vec<Value>> {
        let s = &self.stream;
        let mut values = Vec::new();
        for (index, h) in s
            .list(s.reference(self.source, "history"))?
            .into_iter()
            .enumerate()
        {
            let args = s
                .elements(s.reference(h, "args"))
                .map(|a| {
                    if let Some(text) = s.text(a) {
                        json!(text)
                    } else if let Some(path) = s.string_field(a, "path") {
                        json!({"file":path})
                    } else {
                        json!(s.number(a, "value"))
                    }
                })
                .collect::<Vec<_>>();
            values.push(
                json!({"original":index,"key":s.int(h,"key",0),"timestamp":s.number(h,"timestamp"),
                "wpVersion":s.string_field(h,"wpVersion"),"wpBuild":s.string_field(h,"wpBuild"),
                "userId":s.string_field(h,"userId"),"args":args}),
            );
        }
        Ok(values)
    }

    // HistoryEntry.WORLD_LEGACY_PRE_0_2 and WORLD_LEGACY_PRE_2_0_0
    // are different events even though neither has arguments.
    pub(super) fn init_legacy_history(&mut self, original: bool) -> Result<()> {
        self.init_history(Some(if original { 1 } else { 2 }))
    }

    // HeightMapImporter adds one entry at world creation and another when
    // the height map is applied. Both are visible before the first save.
    pub(super) fn init_history(&mut self, legacy: Option<i64>) -> Result<()> {
        let mut graph = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let now = chrono::Utc::now().timestamp_millis();
        let mut items = vec![];
        if let Some(key) = legacy {
            items.push(graph.history_entry(key, now, vec![])?);
        } else {
            let file = if let Some(path) = self.stream.string_field(self.source, "importFile") {
                let path = graph.text(path);
                graph.file(path)?
            } else {
                Handle::default()
            };
            let surface = graph.text("Surface");
            items.push(
                graph.history_entry(
                    5,
                    self.stream
                        .number(self.source, "importTimestamp")
                        .unwrap_or(now),
                    vec![file],
                )?,
            );
            items.push(graph.history_entry(21, now, vec![surface, file])?);
        }
        let root = graph.list(items)?;
        let history = self.stream.import_graph(&graph.s, root)?;
        self.stream.set_field(self.source, "history", Ref(history))
    }
}

impl Graph {
    fn history_entry(&mut self, key: i64, timestamp: i64, args: Vec<Handle>) -> Result<Handle> {
        let args = if args.is_empty() {
            Handle::default()
        } else {
            self.objects("[Ljava.io.Serializable;", args)?
        };
        let user = self.text(&user());
        self.object(
            "org.pepsoft.worldpainter.history.HistoryEntry",
            &[
                ("key", Number(key)),
                ("timestamp", Number(timestamp)),
                ("wpVersion", Ref(self.get("version")?)),
                ("wpBuild", Ref(self.get("build")?)),
                ("userId", Ref(user)),
                ("args", Ref(args)),
            ],
        )
    }

    pub(super) fn apply_history(&mut self, source: Handle, entries: &[Value]) -> Result<()> {
        let original = self.s.list(self.s.reference(source, "history"))?;
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            if let Some(index) = entry.as_u64() {
                // Retain all original types and references, including arguments
                // from plugins that are unknown to the scripting bindings.
                items.push(
                    *original
                        .get(index as usize)
                        .ok_or("invalid history reference")?,
                );
                continue;
            }
            let mut args = vec![];
            for value in entry["args"]
                .as_array()
                .ok_or("missing history arguments")?
            {
                args.push(if let Some(path) = value["file"].as_str() {
                    let path = self.text(path);
                    self.file(path)?
                } else if let Some(text) = value.as_str() {
                    self.text(text)
                } else if let Some(n) = value.as_i64() {
                    self.object(
                        "java.lang.Integer",
                        &[("value", Number(i32::try_from(n)?.into()))],
                    )?
                } else if value.is_null() {
                    Handle::default()
                } else {
                    return Err("unsupported HistoryEntry argument".into());
                });
            }
            let h = self.history_entry(
                entry["key"].as_i64().ok_or("missing history key")?,
                entry["timestamp"]
                    .as_i64()
                    .ok_or("missing history timestamp")?,
                args,
            )?;
            for field in ["wpVersion", "wpBuild", "userId"] {
                let v = entry[field]
                    .as_str()
                    .map(|v| self.text(v))
                    .unwrap_or_default();
                self.s.set_field(h, field, Ref(v))?;
            }
            items.push(h);
        }
        let list = self.list(items)?;
        self.s.set_field(source, "history", Ref(list))
    }
}
