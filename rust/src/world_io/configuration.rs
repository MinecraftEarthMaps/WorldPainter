// SPDX-License-Identifier: GPL-3.0-or-later
//! Configuration fields copied by HeightMapImporter when creating a World2.
//! Keep the original stream for the generator, theme and custom layer graphs.
use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportDefaults {
    pub platform: String,
    pub max_height: i32,
    pub world_file_backups: i32,
    pub game_type: String,
    pub allow_cheats: bool,
    pub map_features: bool,
    pub create_goodies_chest: bool,
    pub resources_minimum_level: i32,
    pub grid_enabled: bool,
    pub grid_size: i32,
    pub contours_enabled: bool,
    pub contour_separation: i32,
    pub subsurface_material: String,
    pub top_layer_min_depth: i32,
    pub top_layer_variation: i32,
    pub bottomless: bool,
    pub populate: bool,
    pub border_size: i32,
    pub border: Option<String>,
    pub wall_type: Option<String>,
    pub roof_type: Option<String>,
}

impl ImportDefaults {
    pub fn read(s: &Stream) -> Self {
        let h = s.roots.first().copied().unwrap_or_default();
        let d = s.reference(h, "defaultTerrainAndLayerSettings");
        let (current, latest) = if platform::mcem() {
            (25, platform::MCEM_PLATFORM)
        } else {
            (27, "org.pepsoft.anvil.26.1")
        };
        let version = s.int(h, "version", current);
        let platform = match version {
            ..15 => Some("org.pepsoft.anvil"),
            15..17 => s.string_field(s.reference(h, "defaultPlatform"), "id"),
            _ => s.string_field(h, "defaultPlatformId"),
        };
        let platform = match platform {
            Some("org.pepsoft.anvil") if version < 19 => "org.pepsoft.anvil.1.13",
            Some("org.pepsoft.anvil.1.21.11") if current >= 27 && version < 27 => latest,
            _ => platform.unwrap_or(latest),
        };
        let game = if version < 14 {
            ["SURVIVAL", "CREATIVE", "ADVENTURE", "HARDCORE"]
                .get(s.int(h, "defaultGameType", 0) as usize)
                .copied()
        } else {
            s.string_field(h, "defaultGameTypeObj")
        };
        Self {
            platform: platform.into(),
            max_height: s.int(h, "defaultMaxHeight", 320),
            world_file_backups: if version < 1 {
                3
            } else {
                s.int(h, "worldFileBackups", 3)
            },
            game_type: game.unwrap_or("SURVIVAL").into(),
            allow_cheats: s.int(h, "defaultAllowCheats", 0) != 0,
            map_features: s.int(h, "defaultMapFeatures", 1) != 0,
            create_goodies_chest: s.int(h, "defaultCreateGoodiesChest", 1) != 0,
            resources_minimum_level: if version < 22 {
                8
            } else {
                s.int(h, "defaultResourcesMinimumLevel", 8)
            },
            grid_enabled: s.int(h, "defaultGridEnabled", 0) != 0,
            grid_size: s.int(h, "defaultGridSize", 128),
            contours_enabled: s.int(h, "defaultContoursEnabled", 1) != 0,
            contour_separation: s.int(h, "defaultContourSeparation", 10),
            subsurface_material: s
                .string_field(d, "subsurfaceMaterial")
                .unwrap_or("STONE_MIX")
                .into(),
            top_layer_min_depth: s.int(d, "topLayerMinDepth", 3),
            top_layer_variation: s.int(d, "topLayerVariation", 4),
            bottomless: s.int(d, "bottomless", 0) != 0,
            populate: s.int(d, "populate", 0) != 0,
            border_size: crate::border::Border::configured_size(s, d),
            border: s.string_field(d, "border").map(str::to_owned),
            wall_type: crate::border::Border::wall_type(s, d).map(str::to_owned),
            roof_type: s.roof_type(d).map(str::to_owned),
        }
    }
}
impl Default for ImportDefaults {
    fn default() -> Self {
        Self::read(&Stream::empty())
    }
}
