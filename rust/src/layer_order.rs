// SPDX-License-Identifier: GPL-3.0-or-later
//! Layer.compareTo. Keep project strings owned by the exporter and borrow them during sorting.
use crate::{
    object_stream::{Handle, Stream},
    tile::{Layer, LayerId},
};
use std::cmp::Ordering;

/// Tile.getLayers appends the bit-layer map after the numeric map, then
/// sorts stably. Keep that encounter order for layers that compare equal.
#[derive(Clone, Copy, Default)]
pub(crate) struct LayerOrigin {
    pub tile: u8,
    pub bits: bool,
    pub mask: u32,
}

impl LayerOrigin {
    pub fn order(self, hash: u32) -> (u8, bool, u32) {
        (self.tile, self.bits, hash & self.mask)
    }
}

#[derive(Clone)]
pub struct LayerOrder<S> {
    pub(crate) index: Option<i32>,
    pub(crate) priority: i32,
    // Layer.hashCode uses the persistent id, even when the layer is renamed.
    id_hash: Option<u32>,
    thickness: Option<u32>,
    palette: Option<S>,
    pub(crate) name: S,
}

impl LayerOrder<String> {
    pub(crate) fn load(s: &Stream, h: Handle, priority: i32) -> Self {
        let palette = if s.custom_layer_version(h) < 2 {
            Some("Custom Layers")
        } else {
            s.string_field(h, "palette")
        };
        Self {
            index: s.number(s.reference(h, "index"), "value").map(|n| n as i32),
            priority: s.int(h, "priority", priority),
            id_hash: s.layer_id(h).ok().map(crate::object_stream::string_hash),
            thickness: (s.class_name(h)
                == Some("org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer"))
            .then(|| s.int(h, "thickness", 1).unsigned_abs().max(1)),
            palette: palette.map(str::to_owned),
            name: s.string_field(h, "name").unwrap_or_default().to_owned(),
        }
    }
    pub(crate) fn view(&self) -> LayerOrder<&str> {
        LayerOrder {
            index: self.index,
            priority: self.priority,
            id_hash: self.id_hash,
            thickness: self.thickness,
            palette: self.palette.as_deref(),
            name: &self.name,
        }
    }
}

impl LayerOrder<&str> {
    pub(crate) fn builtin(priority: i32, index: Option<i32>, layer: Option<Layer>) -> Self {
        let name = match layer.map(|l| l.id) {
            Some(LayerId::Builtin(id)) => id,
            _ => "",
        };
        Self {
            index,
            priority,
            id_hash: None,
            thickness: None,
            palette: None,
            name,
        }
    }
    pub(crate) fn spread(&self) -> u32 {
        let hash = self
            .id_hash
            .unwrap_or_else(|| crate::object_stream::string_hash(self.name));
        hash ^ (hash >> 16)
    }
    pub(crate) fn compare(self, other: Self) -> Ordering {
        match (self.index, other.index) {
            (Some(a), Some(b)) => return a.cmp(&b),
            (Some(_), None) => return Ordering::Less,
            (None, Some(_)) => return Ordering::Greater,
            _ => {}
        }
        self.priority
            .cmp(&other.priority)
            .then_with(|| match (self.thickness, other.thickness) {
                (Some(a), Some(b)) => b.cmp(&a),
                _ => Ordering::Equal,
            })
            .then_with(|| match (self.palette, other.palette) {
                (Some(a), Some(b)) => a.encode_utf16().cmp(b.encode_utf16()),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                _ => Ordering::Equal,
            })
            .then_with(|| self.name.encode_utf16().cmp(other.name.encode_utf16()))
    }
}

impl crate::world_io::World2 {
    /// Dimension.getAllLayers and Tile.getLayers. Expand containers on request
    /// without painting their children or changing the original tile data.
    pub fn script_layers(
        &self,
        layers: impl Iterator<Item = Layer>,
        expand: bool,
    ) -> crate::anvil::Result<Vec<Layer>> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut pending = layers.collect::<BTreeSet<_>>();
        let mut visited = BTreeSet::new();
        let mut ordered = Vec::new();
        let mut custom = BTreeMap::new();
        while let Some(layer) = pending.pop_first() {
            if !visited.insert(layer) {
                continue;
            }
            if let LayerId::Project(_) = layer.id {
                let h = self.script_layer_handle(layer);
                if expand
                    && self.stream.class_name(h)
                        == Some("org.pepsoft.worldpainter.layers.CombinedLayer")
                {
                    for child in self.stream.list(self.stream.reference(h, "layers"))? {
                        let id = self.stream.layer_id(child)?;
                        if let Some(&(key, _)) = self.layers.get(id) {
                            pending.insert(key);
                        }
                    }
                    continue;
                }
                custom.insert(layer, LayerOrder::load(&self.stream, h, 0));
            }
            ordered.push(layer);
        }
        let order = |layer: Layer| {
            custom
                .get(&layer)
                .map(LayerOrder::view)
                .unwrap_or_else(|| LayerOrder::builtin(layer.script_priority(), None, Some(layer)))
        };
        ordered.sort_by(|&a, &b| order(a).compare(order(b)));
        Ok(ordered)
    }

    pub fn script_layer_handle(&self, layer: Layer) -> Handle {
        self.layers
            .values()
            .find(|(key, _)| *key == layer)
            .map(|&(_, h)| h)
            .unwrap_or_default()
    }
}
impl Layer {
    pub fn script_priority(self) -> i32 {
        use crate::tile::*;
        match self {
            RESOURCES => 10,
            CAVERNS => 20,
            CHASMS => 21,
            CAVES => 23,
            RIVER => 25,
            DECIDUOUS => 40,
            PINE => 41,
            SWAMP => 42,
            JUNGLE => 43,
            FROST => 60,
            ANNOTATIONS => 65,
            BIOME => 70,
            GARDEN_CATEGORY => 80,
            SELECTION_BLOCK | SELECTION_CHUNK => 85,
            READ_ONLY => 90,
            NOT_PRESENT | NOT_PRESENT_BLOCK => 91,
            _ => 0,
        }
    }
}

impl crate::world_io::World2 {
    // Dimension.readObject restores missing painted layers once, before a
    // script can edit the palette independently of the tile data.
    pub fn restore_script_palettes(&mut self) -> crate::anvil::Result<()> {
        for project in self.dimensions.values() {
            let h = project.source;
            let s = &self.stream;
            let mut handles = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for handle in s.list(s.reference(h, "customLayers"))? {
                let key = crate::world_io::layer(s, handle, &mut self.layers)?;
                if seen.insert(key) {
                    handles.push(self.script_layer_handle(key));
                }
            }
            for key in project.dimension.tiles().flat_map(|t| t.layers()) {
                if matches!(key.id, LayerId::Project(_)) && seen.insert(key) {
                    handles.push(self.script_layer_handle(key));
                }
            }
            Self::replace_palette(&mut self.stream, h, handles)?;
        }
        crate::combined::register_children(&self.stream, &mut self.layers)
    }

    pub fn set_script_palette(
        &mut self,
        source: Handle,
        keys: &[Layer],
    ) -> crate::anvil::Result<()> {
        let mut handles = Vec::with_capacity(keys.len());
        for &key in keys {
            let h = self.script_layer_handle(key);
            if !matches!(key.id, LayerId::Project(_)) || h == Handle::default() {
                return Err("expected a custom layer".into());
            }
            handles.push(h);
        }
        Self::replace_palette(&mut self.stream, source, handles)?;
        self.stream.set_field(
            source,
            "scriptPalette",
            crate::object_stream::Field::Number(1),
        )
    }

    fn replace_palette(
        stream: &mut Stream,
        source: Handle,
        handles: Vec<Handle>,
    ) -> crate::anvil::Result<()> {
        use crate::object_stream::{Field, Node};
        let list = stream.append_node(Node::Objects(handles, Handle::default()));
        stream.set_field(source, "customLayers", Field::Ref(list))
    }

    pub fn script_palette(&self, source: Handle, expand: bool) -> crate::anvil::Result<Vec<Layer>> {
        let s = &self.stream;
        let mut keys = Vec::new();
        for handle in s.list(s.reference(source, "customLayers"))? {
            let id = s.layer_id(handle)?;
            keys.push(self.layers.get(id).ok_or("missing custom layer")?.0);
        }
        if !expand {
            return Ok(keys);
        }
        // Keep non-container entries in list order. Append unique members
        // after them, excluding built-ins from the custom layer list.
        let members = self.script_layers(keys.iter().copied(), true)?;
        keys.retain(|k| members.contains(k));
        for key in members {
            if matches!(key.id, LayerId::Project(_)) && !keys.contains(&key) {
                keys.push(key);
            }
        }
        Ok(keys)
    }
}
