// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in DefaultPlugin platforms. Regenerate with tools/platform-catalog.sh.
use crate::anvil::Result;
use serde::Deserialize;
use std::sync::OnceLock;

pub const CATALOG: &str = include_str!("platforms.json");

#[derive(Deserialize)]
struct Catalog {
    platforms: Vec<Platform>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Platform {
    id: String,
    pub supported_generators: Vec<String>,
    pub display_name: String,
    pub min_heights: Vec<i32>,
    pub max_heights: Vec<i32>,
    pub min_z: i32,
    pub standard_max_height: i32,
    pub min_min_height: i32,
    pub max_min_height: i32,
    pub min_max_height: i32,
    pub max_max_height: i32,
    attributes: Attributes,
}

#[derive(Deserialize)]
struct Attributes {
    // MCRegion predates Minecraft data versions.
    #[serde(rename = "org.pepsoft.exportDataVersion", default)]
    export_version: i32,
}

impl Platform {
    pub fn get(id: &str) -> Result<&'static Self> {
        static BUILTINS: OnceLock<Catalog> = OnceLock::new();
        let catalog = BUILTINS.get_or_init(|| {
            serde_json::from_str(CATALOG).expect("invalid built-in platform definitions")
        });
        catalog
            .platforms
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Unknown platform {id}").into())
    }
    pub fn export_version(&self) -> i32 {
        self.attributes.export_version
    }
}
