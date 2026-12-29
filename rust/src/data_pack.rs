// SPDX-License-Identifier: GPL-3.0-or-later
//! JavaPlatformProvider.createWorldPainterDataPack and JavaWorldExporter.copyDataPacks.
use crate::{anvil::Result, world_io::World2};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipWriter};

fn height_pack(path: &Path, platform: &str, min: i32, max: i32) -> Result<()> {
    let height = max - min;
    let template=match platform{
        "org.pepsoft.anvil.1.21.11"=>Some((94.1,include_str!("../../WorldPainter/WPCore/src/main/resources/org/pepsoft/worldpainter/datapack/1.21.11/overworld.json"))),
        "org.pepsoft.anvil.26.1"=>Some((101.1,include_str!("../../WorldPainter/WPCore/src/main/resources/org/pepsoft/worldpainter/datapack/26.1/overworld.json"))),
        _=>None,
    };
    let (format, mut descriptor) = if let Some((version, template)) = template {
        let text = template
            .replace("'{'", "{")
            .replace("'}'", "}")
            .replace("{0}", &height.to_string())
            .replace("{1}", &min.to_string());
        (
            json!({"min_format":version,"max_format":version}),
            serde_json::from_str(&text)?,
        )
    } else {
        let light = if platform == "org.pepsoft.anvil.1.20.5" {
            json!({"type":"minecraft:uniform","min_inclusive":0,"max_inclusive":7})
        } else {
            json!({"type":"minecraft:uniform","value":{"min_inclusive":0,"max_inclusive":7}})
        };
        (
            json!({"pack_format":9}),
            json!({
                "ambient_light":0.0,"coordinate_scale":1.0,"default_clock":"minecraft:overworld",
                "has_ceiling":false,"has_ender_dragon_fight":false,"has_skylight":true,
                "height":height,"infiniburn":"#minecraft:infiniburn_overworld",
                "logical_height":height,"min_y":min,"monster_spawn_block_light_limit":0,
                "monster_spawn_light_level":light,"timelines":"minecraft:in_overworld",
                "respawn_anchor_works":false,"has_raids":true,"natural":true,"piglin_safe":false,
                "bed_works":true,"ultrawarm":false,"effects":"#minecraft:overworld"
            }),
        )
    };
    let mut pack = format;
    if platform == "org.pepsoft.anvil.1.17" {
        pack["pack_format"] = json!(7);
        descriptor["infiniburn"] = json!("minecraft:infiniburn_overworld");
        descriptor["effects"] = json!("minecraft:overworld");
    }
    pack["description"] = json!("WorldPainter Settings");
    fs::create_dir_all(path)?;
    let mut zip = ZipWriter::new(File::create_new(path.join("worldpainter.zip"))?);
    zip.start_file("pack.mcmeta", SimpleFileOptions::default())?;
    serde_json::to_writer(&mut zip, &json!({"pack":pack}))?;
    zip.start_file(
        "data/minecraft/dimension_type/overworld.json",
        SimpleFileOptions::default(),
    )?;
    serde_json::to_writer(&mut zip, &descriptor)?;
    zip.finish()?;
    Ok(())
}

impl World2 {
    pub(crate) fn write_data_packs(
        &self,
        dir: &Path,
        limits: (i32, i32),
        options: &crate::export_settings::WorldExportSettings,
        pending: &mut BTreeSet<String>,
    ) -> Result<()> {
        let s = &self.stream;
        let path = dir.join("datapacks");

        let platform = s
            .string_field(s.reference(self.source, "platform"), "id")
            .unwrap_or("org.pepsoft.mcregion");
        let defaults = match platform {
            "org.pepsoft.anvil.1.13" | "org.pepsoft.anvil.1.17" => (0, 256),
            _ => (-64, 320),
        };
        if limits != defaults
            && platform != "org.pepsoft.anvil"
            && platform != "org.pepsoft.mcregion"
        {
            height_pack(&path, platform, limits.0, limits.1)?;
        }
        // Serialized File paths can refer to arbitrary files on the exporting host.
        // Resolve only against files supplied by the caller, including for Windows projects.
        let mut names = BTreeSet::new();
        for file in s.list(s.reference(self.source, "dataPacks"))? {
            let name = s
                .string_field(file, "path")
                .and_then(|p| p.rsplit(['/', '\\']).next())
                .ok_or("missing data pack path")?;
            if !names.insert(name) {
                continue;
            }
            let mut matches = options
                .data_packs
                .iter()
                .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some(name));
            let Some(source) = matches.next() else {
                pending.insert(format!(
                    "missing data pack {name:?}, supply it with --data-pack FILE"
                ));
                continue;
            };
            if matches.next().is_some() {
                return Err(format!("ambiguous data pack {name:?}").into());
            }
            if !source.symlink_metadata()?.is_file() {
                return Err(
                    format!("expected a regular data pack file: {}", source.display()).into(),
                );
            }
            let mut input = File::open(source)?;
            fs::create_dir_all(&path)?;
            let mut output = File::create_new(path.join(source.file_name().unwrap()))?;
            std::io::copy(&mut input, &mut output)?;
        }
        Ok(())
    }
}
