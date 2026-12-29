// SPDX-License-Identifier: GPL-3.0-or-later
//! Layer.compareTo. Keep project strings owned by the exporter and borrow them during sorting.
use crate::{
    object_stream::{Handle, Stream},
    tile::{Layer, LayerId},
};
use std::cmp::Ordering;

pub struct LayerOrder<S> {
    pub(crate) index: Option<i32>,
    pub(crate) priority: i32,
    thickness: Option<u32>,
    palette: Option<S>,
    name: S,
}

impl LayerOrder<String> {
    pub(crate) fn load(s: &Stream, h: Handle, priority: i32) -> Self {
        let palette = if s.int(h, "org.pepsoft.worldpainter.layers.CustomLayer#version", 0) < 2 {
            Some("Custom Layers")
        } else {
            s.string_field(h, "palette")
        };
        Self {
            index: s.number(s.reference(h, "index"), "value").map(|n| n as i32),
            priority: s.int(h, "priority", priority),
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
            thickness: None,
            palette: None,
            name,
        }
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
