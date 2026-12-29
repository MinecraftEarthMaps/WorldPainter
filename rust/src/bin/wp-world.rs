// SPDX-License-Identifier: GPL-3.0-or-later
use std::{env, fs::File, io::BufReader, path::Path};
use wp_slope::world_export::backup::Backup;
use wp_slope::{anvil::Result, export_settings::WorldExportSettings, world_io::World2};
const USAGE: &str = "usage: wp-world PROJECT.world WORLD_DIRECTORY [--backup | --backup-to NEW_BACKUP_PATH] [--threads N] [--timings] [--name NAME] [--no-block-rules] [--materials FILE_OR_DIRECTORY] [--data-pack FILE_OR_DIRECTORY] [--saved-settings | [--dimension ID] [--tile X,Y] [--skip STEP]]
Existing worlds require --backup (timestamped backup) or --backup-to (exact backup path).
Close the existing world before replacement. Backups must be on the same filesystem.
--threads overrides the automatic CPU and memory limit for concurrent regions. Use 1 for serial export.
--timings prints cumulative worker time by stage and layer. Concurrent stages can overlap.
--name sets the Minecraft display name independently of the output directory.
--no-block-rules allows invalid plant foundations and disables block post-processing.
Repeat --materials to supply custom block CSVs instead of the default materials directory.
Repeat --data-pack to supply files or directories containing referenced packs.
Repeat --dimension for multiple dimensions (0 overworld, 1 nether, 2 end).
Repeat --tile for multiple tiles in exactly one dimension.
Repeat --skip for caves, resources, lighting or leaves.";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let input = args.next().ok_or(USAGE)?;
    if input == "--help" || input == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    let output = args.next().ok_or(USAGE)?;
    let mut timings = false;
    let mut saved = false;
    let mut backup = None;
    let mut name = None;
    let mut options = WorldExportSettings::default();
    let mut tiles = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--backup" || arg == "--backup-to" {
            if backup.is_some() {
                return Err("only one backup option may be supplied".into());
            }
            backup = Some(if arg == "--backup" {
                Backup::Automatic
            } else {
                Backup::To(args.next().ok_or(USAGE)?.into())
            });
            continue;
        }
        if arg == "--timings" {
            timings = true;
            continue;
        }
        if arg == "--no-block-rules" {
            options.disable_block_rules = true;
            continue;
        }
        if arg == "--saved-settings" {
            saved = true;
            continue;
        }
        let value = args.next().ok_or(USAGE)?;
        if arg == "--materials" {
            options.materials.push(value.into());
            continue;
        }
        if arg == "--data-pack" {
            options.data_packs.push(value.into());
            continue;
        }
        let value = value.to_str().ok_or(USAGE)?;
        match arg.to_str() {
            Some("--threads") => {
                options.threads = Some(value.parse::<std::num::NonZeroUsize>()?.get())
            }
            Some("--name") => name = Some(value.to_owned()),
            Some("--dimension") => {
                options.dimensions.insert(value.parse()?);
            }
            Some("--tile") => {
                let (x, y) = value.split_once(',').ok_or(USAGE)?;
                tiles.push((x.parse()?, y.parse()?));
            }
            Some("--skip") => {
                options.skip.insert(value.parse()?);
            }
            _ => return Err(USAGE.into()),
        }
    }
    options.select_tiles(tiles);
    if saved
        && !(options.dimensions.is_empty() && options.tiles.is_empty() && options.skip.is_empty())
    {
        return Err("--saved-settings cannot be combined with explicit selections".into());
    }
    eprintln!("Partial WorldPainter port. Layer export and post-processing are incomplete.");
    let world = World2::load_file(BufReader::new(File::open(input)?))?;
    if saved {
        let supplied = options;
        options = world.saved_export_settings()?;
        options.data_packs = supplied.data_packs;
        options.materials = supplied.materials;
        options.threads = supplied.threads;
        options.disable_block_rules = supplied.disable_block_rules;
    }
    for (slot, _) in &world.repaired_terrains {
        eprintln!(
            "Missing CUSTOM_{slot} was replaced with magenta wool and the Plains biome for export."
        );
    }
    let name = name.as_deref().unwrap_or(&world.name);
    let output = Path::new(&output);
    let report = if let Some(backup) = backup {
        let (report, previous) = world.export_with_backup(output, name, &options, &backup)?;
        if let Some(path) = previous {
            eprintln!("Previous world saved to {}", path.display());
        }
        report
    } else {
        world.export_named(output, name, &options)?
    };
    for item in report.pending {
        eprintln!("Incomplete export: {item}");
    }
    for (dim, stats) in report.dimensions {
        println!(
            "Dimension {dim}: {} chunks, {} region bytes, {:.3} s elapsed",
            stats.chunks,
            stats.region_bytes,
            stats.elapsed.as_secs_f64()
        );
        if timings {
            use wp_slope::export::ExportStage;
            println!("  Cumulative worker times (may overlap)");
            for (stage, duration) in stats.timings {
                let label = match stage {
                    ExportStage::Layer(key) => world
                        .layers
                        .iter()
                        .find(|(_, (layer, _))| *layer == key)
                        .map(|(id, _)| format!("Layer {id:?}"))
                        .unwrap_or_else(|| format!("Layer {:?}", key.id)),
                    ExportStage::Terrain => "Terrain".into(),
                    ExportStage::BorderChunks => "Border chunks".into(),
                    ExportStage::PostProcessing => "Post processing".into(),
                    ExportStage::BlockProperties => "Block properties".into(),
                    ExportStage::DiskWriting => "Saving".into(),
                    ExportStage::Fixups => "Fixups".into(),
                };
                println!("  {label} {:.6} s", duration.as_secs_f64());
            }
        }
    }
    println!(
        "Export elapsed {:.3} s (excluding project loading)",
        report.elapsed.as_secs_f64()
    );
    Ok(())
}
