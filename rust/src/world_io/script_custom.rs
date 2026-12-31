// SPDX-License-Identifier: GPL-3.0-or-later
//! Editable custom layers with scalar settings and optional pocket material.
use super::{script_combined::CustomSettings, script_material::CoverChanges, *};
use crate::object_stream::Field::{Number, Ref};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Kind {
    TunnelLayer,
    UndergroundPocketsLayer,
    CliffCarver,
    CustomAnnotationLayer,
}

impl Kind {
    pub fn class(self) -> &'static str {
        match self {
            Self::TunnelLayer => super::script_tunnel::CLASS,
            Self::UndergroundPocketsLayer => {
                "org.pepsoft.worldpainter.layers.pockets.UndergroundPocketsLayer"
            }
            Self::CliffCarver => "org.pepsoft.worldpainter.layers.CliffCarver",
            Self::CustomAnnotationLayer => "org.pepsoft.worldpainter.layers.CustomAnnotationLayer",
        }
    }
    pub fn from_class(name: &str) -> Option<Self> {
        [
            Self::UndergroundPocketsLayer,
            Self::TunnelLayer,
            Self::CliffCarver,
            Self::CustomAnnotationLayer,
        ]
        .into_iter()
        .find(|k| k.class() == name)
    }
    pub fn priority(self) -> i64 {
        match self {
            Self::TunnelLayer => 22,
            Self::UndergroundPocketsLayer => 15,
            Self::CliffCarver => 24,
            Self::CustomAnnotationLayer => 65,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pockets {
    terrain: Option<String>,
    frequency: i32,
    min_level: i32,
    max_level: i32,
    scale: i32,
}
#[derive(Serialize, Deserialize)]
pub struct Settings {
    kind: Kind,
    #[serde(flatten)]
    custom: CustomSettings,
    pockets: Option<Pockets>,
}

impl Stream {
    pub fn scalar_layer_settings(&self, h: Handle) -> Option<Settings> {
        let kind = Kind::from_class(self.class_name(h)?)?;
        let pockets = (kind == Kind::UndergroundPocketsLayer).then(|| Pockets {
            terrain: self.string_field(h, "terrain").map(str::to_owned),
            frequency: self.int(h, "frequency", 0),
            min_level: self.int(h, "minLevel", 0),
            max_level: self.int(h, "maxLevel", 0),
            scale: self.int(h, "scale", 0),
        });
        Some(Settings {
            kind,
            custom: self.custom_settings(h),
            pockets,
        })
    }
}

pub enum LayerEdit {
    Cover(CoverChanges),
    Settings(Settings),
    PocketMaterial(Option<Vec<u8>>),
    Pattern(Option<Vec<u8>>),
    Icon(Option<Vec<u8>>),
}

impl World2 {
    pub fn new_scalar_layer(&mut self, kind: Kind, id: &str, name: &str) -> Result<Layer> {
        let size = if kind == Kind::UndergroundPocketsLayer {
            "NIBBLE"
        } else {
            "BIT"
        };
        let (key, h) = self.script_layer_with_id(kind.class(), name, size, id)?;
        self.stream
            .set_field(h, "priority", Number(kind.priority()))?;
        Ok(key)
    }
    pub fn edit_script_layer(&mut self, key: Layer, edit: &LayerEdit) -> Result<()> {
        let h = self.script_layer_handle(key);
        let s = &mut self.stream;
        match edit {
            LayerEdit::Pattern(bytes) | LayerEdit::Icon(bytes) => {
                let img = bytes
                    .as_ref()
                    .map(|b| {
                        s.append_node(Node::PrimitiveArray(b'B', b.clone(), Handle::default()))
                    })
                    .unwrap_or_default();
                if matches!(edit, LayerEdit::Pattern(_)) {
                    s.set_field(h, "storedPattern", Ref(img))?;
                    s.set_field(h, "storedIcon", Ref(Handle::default()))?;
                } else {
                    s.set_field(h, "storedIcon", Ref(img))?;
                }
            }
            LayerEdit::Cover(c) => return self.update_cover(key, c),
            LayerEdit::Settings(settings) => {
                if s.class_name(h) != Some(settings.kind.class()) {
                    return Err("custom layer type mismatch".into());
                }
                s.write_custom_settings(h, &settings.custom)?;
                // These subclasses do not shadow CustomLayer.version.
                s.set_field(h, "version", Number(4))?;
                if let Some(p) = &settings.pockets {
                    let terrain = p
                        .terrain
                        .as_deref()
                        .map(|v| s.text_node(v))
                        .unwrap_or_default();
                    s.set_field(h, "terrain", Ref(terrain))?;
                    for (name, n) in [
                        ("frequency", p.frequency),
                        ("scale", p.scale),
                        ("minLevel", p.min_level),
                        ("maxLevel", p.max_level),
                    ] {
                        s.set_field(h, name, Number(n.into()))?;
                    }
                }
            }
            LayerEdit::PocketMaterial(bytes) => {
                if s.class_name(h) != Some(Kind::UndergroundPocketsLayer.class()) {
                    return Err("expected UndergroundPocketsLayer".into());
                }
                let mixed = if let Some(data) = bytes {
                    s.read_script_mixed(data)?
                } else {
                    Handle::default()
                };
                // readObject would otherwise override the new mixed material.
                s.set_field(h, "material", Ref(Handle::default()))?;
                s.set_field(h, "mixedMaterial", Ref(mixed))?;
            }
        }
        Ok(())
    }
}
