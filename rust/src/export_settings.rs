// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldExportSettings and World2's legacy export selection.
mod scripting;
use crate::{
    anvil::Result,
    export::Coordinates,
    object_stream::Handle,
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
/// A default selection includes everything. Java can also supply a non-null
/// set with zero members, distinct from an unrestricted (null) selection.
#[derive(Default, Clone, Debug)]
pub struct WorldExportSettings {
    pub dimensions: HashSet<i32>,
    pub explicit_dimensions: bool,
    pub explicit_tiles: bool,
    pub tiles: HashSet<Coordinates>,
    /// Iteration order of a saved tile selection. Ignored if membership changes.
    pub tile_order: Vec<Coordinates>,
    pub skip: HashSet<Step>,
    /// Equivalent to org.pepsoft.worldpainter.enforceBlockRules=false.
    pub disable_block_rules: bool,
    /// Runtime override from org.pepsoft.worldpainter.supportSand=false.
    pub leave_sand_floating: bool,
    /// Maximum simultaneous regions. None uses available memory and CPU count.
    pub threads: Option<usize>,
    /// MC Earth Maps runtime policy. Never stored in World2.exportSettings.
    pub global_fixups: bool,
    /// Only set for scripts that provide a progress receiver.
    pub observer: Option<crate::export::progress::Observer>,
    /// Local files or directories to search for data packs referenced by the project.
    pub data_packs: Vec<std::path::PathBuf>,
    /// CSV files or directories overriding WorldPainter's materials directory.
    pub materials: Vec<std::path::PathBuf>,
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
        out.explicit_dimensions = s.reference(settings, "dimensionsToExport") != Handle::default();
        out.explicit_tiles = s.reference(settings, "tilesToExport") != Handle::default();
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
            let point = (coord("x")?, coord("y")?);
            if out.tiles.insert(point) {
                out.tile_order.push(point);
            }
        }
        if s.class_name(s.collection_store(tiles)?) == Some("java.util.HashSet") {
            crate::export::point_order::sort_saved(&mut out.tile_order);
        }
        Ok(out)
    }
}
impl WorldExportSettings {
    /// Construct the same iteration order as adding points to a Java HashSet.
    pub fn select_tiles(&mut self, tiles: impl IntoIterator<Item = Coordinates>) {
        self.explicit_tiles = false;
        self.tiles.clear();
        self.tile_order = tiles
            .into_iter()
            .filter(|&p| self.tiles.insert(p))
            .collect();
        crate::export::point_order::sort(&mut self.tile_order);
    }
    pub(crate) fn selected_tiles(&self) -> Option<crate::export::TileSelection<'_>> {
        if !self.explicit_tiles && self.tiles.is_empty() {
            return None;
        }
        if self.tile_order.len() == self.tiles.len()
            && self.tile_order.iter().copied().collect::<HashSet<_>>() == self.tiles
        {
            Some(crate::export::TileSelection {
                keys: &self.tiles,
                order: self.tile_order.as_slice().into(),
            })
        } else {
            Some(crate::export::TileSelection::from_set(&self.tiles))
        }
    }
    pub fn includes(&self, dim: i32) -> bool {
        (!self.explicit_dimensions && self.dimensions.is_empty()) || self.dimensions.contains(&dim)
    }
    pub fn skips(&self, step: Step) -> bool {
        self.skip.contains(&step)
    }
    pub(crate) fn validate(&self, w: &World2) -> Result<()> {
        if (self.explicit_tiles || !self.tiles.is_empty()) && self.dimensions.len() != 1 {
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
        let relocated = (self.explicit_tiles || !self.tiles.is_empty())
            && !self.tiles.contains(&(pos[0] >> 7, pos[1] >> 7));
        if relocated && self.tiles.is_empty() {
            // Java starts with MAX_VALUE and MIN_VALUE, whose sum is -1.
            pos = [0, 0];
        } else if relocated {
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
