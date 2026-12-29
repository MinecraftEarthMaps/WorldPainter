// SPDX-License-Identifier: GPL-3.0-or-later
//! JavaPlatformProvider.createWorldPainterDataPack and JavaWorldExporter.copyDataPacks.
use crate::{anvil::Result, world_io::World2};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipWriter};

fn height_pack(path: &Path, version: i32, min: i32, max: i32) -> Result<()> {
    let height = max - min;
    const OVERWORLD_12111: &str = include_str!(
        "../../WorldPainter/WPCore/src/main/resources/org/pepsoft/worldpainter/datapack/1.21.11/overworld.json"
    );
    const OVERWORLD_261: &str = include_str!(
        "../../WorldPainter/WPCore/src/main/resources/org/pepsoft/worldpainter/datapack/26.1/overworld.json"
    );
    let template = match version {
        4671 => Some((94.1, OVERWORLD_12111)),
        crate::world_export::MC_26_1 => Some((101.1, OVERWORLD_261)),
        _ => None,
    };
    let (mut pack, descriptor) = if let Some((format, template)) = template {
        // DataPack.write emits the formatted resource directly as UTF-8.
        let text = template
            .replace("'{'", "{")
            .replace("'}'", "}")
            .replace("{0}", &height.to_string())
            .replace("{1}", &min.to_string());
        (
            json!({"min_format":format,"max_format":format}),
            text.into_bytes(),
        )
    } else {
        let light = if version == 3837 {
            json!({"type":"minecraft:uniform","min_inclusive":0,"max_inclusive":7})
        } else {
            json!({"type":"minecraft:uniform","value":{"min_inclusive":0,"max_inclusive":7}})
        };
        let mut descriptor = json!({
                "ambient_light":0.0,"coordinate_scale":1.0,"default_clock":"minecraft:overworld",
                "has_ceiling":false,"has_ender_dragon_fight":false,"has_skylight":true,
                "height":height,"infiniburn":"#minecraft:infiniburn_overworld",
                "logical_height":height,"min_y":min,"monster_spawn_block_light_limit":0,
                "monster_spawn_light_level":light,"timelines":"minecraft:in_overworld",
                "respawn_anchor_works":false,"has_raids":true,"natural":true,"piglin_safe":false,
                "bed_works":true,"ultrawarm":false,"effects":"#minecraft:overworld"
        });
        if crate::world_io::platform::mcem() {
            // Dimension.createDefault in the bundled WPCore predates these fields.
            let fields = descriptor.as_object_mut().unwrap();
            for field in ["default_clock", "has_ender_dragon_fight", "timelines"] {
                fields.remove(field);
            }
        }
        let format = if version == 2724 {
            descriptor["infiniburn"] = json!("minecraft:infiniburn_overworld");
            descriptor["effects"] = json!("minecraft:overworld");
            7
        } else {
            9
        };
        (
            json!({"pack_format":format}),
            serde_json::to_vec(&descriptor)?,
        )
    };
    pack["description"] = json!("WorldPainter Settings");
    fs::create_dir_all(path)?;
    let mut zip = ZipWriter::new(File::create_new(path.join("worldpainter.zip"))?);
    zip.start_file("pack.mcmeta", SimpleFileOptions::default())?;
    serde_json::to_writer(&mut zip, &json!({"pack":pack}))?;
    zip.start_file(
        "data/minecraft/dimension_type/overworld.json",
        SimpleFileOptions::default(),
    )?;
    zip.write_all(&descriptor)?;
    zip.finish()?;
    Ok(())
}

impl World2 {
    pub(crate) fn write_height_pack(&self, dir: &Path, limits: (i32, i32)) -> Result<()> {
        let path = dir.join("datapacks");
        // JavaLevel.save checks the resolved level data version. Through
        // 1.17 only a nonstandard maximum triggers a height pack.
        let version = self.export_version()?;
        let required = match version {
            0 | 1343 => false,
            2230 | 2724 => limits.1 != 256,
            _ => limits != (-64, 320),
        };
        if required {
            height_pack(&path, version, limits.0, limits.1)?;
        }
        Ok(())
    }

    pub(crate) fn copy_data_packs(
        &self,
        dir: &Path,
        options: &crate::export_settings::WorldExportSettings,
        pending: &mut BTreeSet<String>,
    ) -> Result<()> {
        let s = &self.stream;
        let path = dir.join("datapacks");

        // Serialized File paths can refer to arbitrary files on the exporting host.
        // Resolve only against files supplied by the caller, including for Windows projects.
        let mut names = BTreeSet::new();
        let mut files = BTreeSet::new();
        let mut directories = BTreeSet::new();
        for source in &options.data_packs {
            let metadata = source.symlink_metadata()?;
            if metadata.is_dir() {
                directories.insert(source);
            } else if metadata.is_file() {
                files.insert(source);
            } else {
                return Err(format!(
                    "expected a regular data pack or directory: {}",
                    source.display()
                )
                .into());
            }
        }
        for file in s.list(s.reference(self.source, "dataPacks"))? {
            let name = s
                .string_field(file, "path")
                .and_then(|p| p.rsplit(['/', '\\']).next())
                .ok_or("missing data pack path")?;
            if !names.insert(name) {
                continue;
            }
            // Only join a single normal path component from a project.
            // In particular reject drive prefixes and parent components.
            let mut parts = Path::new(name).components();
            if !matches!(parts.next(), Some(std::path::Component::Normal(_)))
                || parts.next().is_some()
                || name.contains(':')
            {
                return Err(format!("invalid data pack filename {name:?}").into());
            }
            // An explicitly named file takes precedence over directory matches.
            let mut matches = files
                .iter()
                .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some(name))
                .map(|p| p.to_path_buf())
                .collect::<Vec<_>>();
            if matches.is_empty() {
                for directory in &directories {
                    let candidate = directory.join(name);
                    match candidate.symlink_metadata() {
                        Ok(meta) if meta.is_file() => matches.push(candidate),
                        Ok(_) => continue,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            let source = match matches.as_slice() {
                [] => {
                    pending.insert(format!(
                        "missing data pack {name:?}, supply it with --data-pack FILE"
                    ));
                    continue;
                }
                [source] => source,
                _ => return Err(format!("ambiguous data pack {name:?}").into()),
            };
            if !source.symlink_metadata()?.is_file() {
                return Err(
                    format!("expected a regular data pack file: {}", source.display()).into(),
                );
            }
            #[cfg(unix)]
            let mut input = {
                use rustix::fs::{open, Mode, OFlags};
                File::from(open(
                    source,
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?)
            };
            #[cfg(not(unix))]
            let mut input = File::open(source)?;
            fs::create_dir_all(&path)?;
            let mut output = File::create_new(path.join(source.file_name().unwrap()))?;
            std::io::copy(&mut input, &mut output)?;
        }
        Ok(())
    }
}
