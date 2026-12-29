// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldExportSettings and World2's legacy export selection.
use crate::{
    anvil::Result,
    export::Coordinates,
    object_stream::{Handle, Stream},
    world_io::{Anchor, World2},
};
use std::{collections::HashSet, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Caves,
    Resources,
    Lighting,
    Leaves,
}
impl FromStr for Step {
    type Err = String;
    fn from_str(value: &str) -> std::result::Result<Self, String> {
        match value.to_ascii_uppercase().as_str() {
            "CAVES" => Ok(Self::Caves),
            "RESOURCES" => Ok(Self::Resources),
            "LIGHTING" => Ok(Self::Lighting),
            "LEAVES" => Ok(Self::Leaves),
            _ => Err(format!("unknown export step {value}")),
        }
    }
}
/// Empty sets mean all dimensions, all tiles, and no skipped steps.
#[derive(Default, Clone, Debug)]
pub struct WorldExportSettings {
    pub dimensions: HashSet<i32>,
    pub tiles: HashSet<Coordinates>,
    pub skip: HashSet<Step>,
    /// Equivalent to org.pepsoft.worldpainter.enforceBlockRules=false.
    pub disable_block_rules: bool,
    /// Maximum simultaneous regions. None uses available memory and CPU count.
    pub threads: Option<usize>,
    /// Local files or directories to search for data packs referenced by the project.
    pub data_packs: Vec<std::path::PathBuf>,
    /// CSV files or directories overriding WorldPainter's materials directory.
    pub materials: Vec<std::path::PathBuf>,
}

impl Stream {
    pub(crate) fn set_elements(&self, mut h: Handle) -> Result<Vec<Handle>> {
        for _ in 0..32 {
            match self.class_name(h) {
                Some("java.util.Collections$SingletonSet") => {
                    return Ok(vec![self.reference(h, "element")])
                }
                Some(
                    "java.util.Collections$UnmodifiableSet"
                    | "java.util.Collections$SynchronizedSet"
                    | "java.util.Collections$UnmodifiableSortedSet",
                ) => h = self.reference(h, "c"),
                Some(
                    "java.util.EnumSet$SerializationProxy"
                    | "com.google.common.collect.ImmutableSet$SerializedForm",
                ) => h = self.reference(h, "elements"),
                Some("java.util.TreeSet") => return Ok(self.elements(h).skip(1).collect()),
                Some("java.util.Collections$EmptySet") => return Ok(vec![]),
                Some("java.util.HashSet" | "java.util.LinkedHashSet" | "java.util.CollSer") => {
                    return Ok(self.elements(h).collect())
                }
                None if h == Handle::default()
                    || matches!(self.node(h), crate::object_stream::Node::Objects(_)) =>
                {
                    return Ok(self.elements(h).collect())
                }
                other => return Err(format!("unsupported serialized set {other:?}").into()),
            }
        }
        Err("cyclic set wrapper".into())
    }
}
impl World2 {
    pub fn saved_export_settings(&self) -> Result<WorldExportSettings> {
        let s = &self.stream;
        // WorldIO migrates the original World into a new World2 without
        // transferring export selections.
        if s.legacy_world(self.source) {
            return Ok(WorldExportSettings::default());
        }
        let version = s.int(self.source, "wpVersion", 0);
        if version < 11 {
            let old = self.selection(self.source, version)?;
            // World2.readObject replaces exportSettings only when the
            // legacy selection is nonempty, dropping any saved skip flags.
            if !old.tiles.is_empty() || !old.dimensions.is_empty() {
                return Ok(old);
            }
        }
        let settings = s.reference(self.source, "exportSettings");
        let mut out = self.selection(settings, 11)?;
        for item in s.set_elements(s.reference(settings, "stepsToSkip"))? {
            out.skip
                .insert(s.text(item).ok_or("invalid saved export step")?.parse()?);
        }
        Ok(out)
    }
    fn selection(&self, src: Handle, version: i32) -> Result<WorldExportSettings> {
        let s = &self.stream;
        let mut out = WorldExportSettings::default();
        let tiles = s.reference(src, "tilesToExport");
        if version < 5 {
            // A non-null empty tile set still selects dimensionToExport.
            if tiles != Handle::default() {
                out.dimensions.insert(s.int(src, "dimensionToExport", 0));
            }
        } else {
            for item in s.set_elements(s.reference(src, "dimensionsToExport"))? {
                out.dimensions.insert(
                    s.number(item, "value")
                        .ok_or("invalid saved dimension")?
                        .try_into()?,
                );
            }
        }
        for item in s.set_elements(tiles)? {
            let coord = |field| {
                s.number(item, field)
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or("invalid saved tile")
            };
            out.tiles.insert((coord("x")?, coord("y")?));
        }
        Ok(out)
    }
}
impl WorldExportSettings {
    pub fn includes(&self, dim: i32) -> bool {
        self.dimensions.is_empty() || self.dimensions.contains(&dim)
    }
    pub fn skips(&self, step: Step) -> bool {
        self.skip.contains(&step)
    }
    pub(crate) fn validate(&self, w: &World2) -> Result<()> {
        if !self.tiles.is_empty() && self.dimensions.len() != 1 {
            return Err("tile selection requires exactly one dimension".into());
        }
        for &dim in &self.dimensions {
            if !w.dimensions.contains_key(&Anchor {
                dim,
                role: "DETAIL".into(),
                id: 0,
                invert: false,
            }) {
                return Err(format!("missing detail dimension {dim}").into());
            }
        }
        if self
            .tiles
            .iter()
            .any(|&(x, y)| [x, y].iter().any(|n| !(-16777216..=16777215).contains(n)))
        {
            return Err("tile outside block coordinate range".into());
        }
        Ok(())
    }
    pub(crate) fn spawn(&self, w: &World2) -> [i32; 3] {
        let mut pos = w.spawn;
        let relocated = !self.tiles.is_empty() && !self.tiles.contains(&(pos[0] >> 7, pos[1] >> 7));
        if relocated {
            for i in 0..2 {
                let coords = self.tiles.iter().map(|&(x, y)| if i == 0 { x } else { y });
                let low = coords.clone().min().unwrap() * 128;
                let high = coords.max().unwrap() * 128 + 127;
                pos[i] = low.wrapping_add(high) / 2;
            }
        }
        let [x, z] = pos;
        let y = w
            .spawn_levels(x, z, relocated)
            .map_or(i32::MIN, |(land, water)| land.max(water))
            + 1;
        [x, y, z]
    }
}
impl World2 {
    pub(crate) fn spawn_levels(&self, x: i32, z: i32, relocated: bool) -> Option<(i32, i32)> {
        let s = &self.stream;
        let h = s.reference(self.source, "spawnPointDimension");
        let explicit = !relocated && h != Handle::default();
        let anchor = if explicit {
            Anchor {
                dim: s.int(h, "dim", 0),
                role: s.string_field(h, "role").unwrap_or("DETAIL").into(),
                invert: s.int(h, "invert", 0) != 0,
                id: s.int(h, "id", 0),
            }
        } else {
            Anchor {
                dim: 0,
                role: "DETAIL".into(),
                id: 0,
                invert: false,
            }
        };
        let mut cell = self
            .dimensions
            .get(&anchor)
            .and_then(|d| d.dimension.at(x, z));
        if !explicit && cell.is_none_or(|(t, u, v)| t.bit(crate::tile::NOT_PRESENT, u, v)) {
            cell = self
                .master(0)
                .and_then(|m| m.dimension.at(x >> 4, z >> 4))
                .or(cell);
        }
        cell.map(|(t, u, v)| (t.int_height(u, v), t.water_level(u, v)))
    }
}
