// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in DefaultPlugin platforms. Regenerate with tools/platform-catalog.sh.
use crate::anvil::Result;
use serde::Deserialize;
use std::sync::OnceLock;

pub const CATALOG: &str = include_str!("platforms.json");

// A ScriptingTool process has one DefaultPlugin registry. MC Earth Maps
// ships its own WPCore, including the import seed and exporter patches.
// Select it before initialising the registry or the serialization schema.
static MCEM: OnceLock<bool> = OnceLock::new();
pub const MCEM_VERSION: &str = "2.26.1-SNAPSHOT";
pub const MCEM_BUILD: &str = "20260521145555";
pub const MCEM_PLATFORM: &str = "org.pepsoft.anvil.1.20.5";
pub(crate) const MCEM_NAME: &str = "Minecraft 1.20.5 or later";

pub fn select_mcem() {
    MCEM.set(true).expect("WorldPainter already initialised");
}

pub fn mcem() -> bool {
    *MCEM.get_or_init(|| false)
}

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
            let mut catalog: Catalog =
                serde_json::from_str(CATALOG).expect("invalid built-in platform definitions");
            if mcem() {
                let end = catalog
                    .platforms
                    .iter()
                    .position(|p| p.id == MCEM_PLATFORM)
                    .expect("missing MC Earth Maps default platform");
                catalog.platforms.truncate(end + 1);
                catalog.platforms[end].display_name = MCEM_NAME.into();
            }
            catalog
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
