// SPDX-License-Identifier: GPL-3.0-or-later
//! ExportWorldOp and direct JavaWorldExporter calls share the native writer.
use super::*;
use std::path::PathBuf;
use worldpainter::{
    export::{
        progress::{Observer, Update},
        ExportStage,
    },
    world_export::ExportReport,
};

struct ExportResult {
    path: PathBuf,
    dimension: Option<i32>,
    report: ExportReport,
}

impl Host {
    pub(super) fn export_world(&mut self, a: &Value) -> Result<Value> {
        let wi = index(&a[1])?;
        let world = self.worlds.get(wi).ok_or("unknown world")?;
        let packs = self.script_packs.get(&wi).cloned().unwrap_or_default();
        let result = Self::render_export(world, a, packs, None)?;
        Ok(self.export_result(wi, result, a[3]["stats"] == true))
    }

    pub(crate) fn observed_export(
        host: &RefCell<Self>,
        request: String,
        callback: rquickjs::Function<'_>,
    ) -> rquickjs::Result<String> {
        let fail = |msg: &str| rquickjs::Exception::throw_message(callback.ctx(), msg);
        let a: Value =
            serde_json::from_str(&request).map_err(|_| fail("invalid export request"))?;
        let wi = index(&a[1]).map_err(|_| fail("invalid world"))?;
        let (world, packs) = {
            let state = host.borrow();
            let world = state.worlds.get(wi).ok_or_else(|| fail("unknown world"))?;
            (
                world.export_snapshot(),
                state.script_packs.get(&wi).cloned().unwrap_or_default(),
            )
        };
        // Only the script thread may touch QuickJS. Workers wait for
        // acknowledgement before continuing, including before committing
        // a staged replacement. Dropping the receiver cancels all workers.
        let mut thrown = None;
        let (observer, events) = Observer::channel();
        let result = std::thread::scope(|scope| {
            let job = scope.spawn(move || {
                Self::render_export(&world, &a, packs, Some(observer))
                    .map_err(|err| err.to_string())
            });
            for (event, ack) in events {
                let message = serde_json::to_string(&event).expect("serializable progress update");
                if let Err(err) = callback.call::<_, ()>((message,)) {
                    thrown = Some(err);
                    break;
                }
                let _ = ack.send(());
            }
            job.join()
                .unwrap_or_else(|_| Err("export worker panicked".into()))
        });
        if let Some(err) = thrown {
            return Err(err);
        }
        let result = result.map_err(|e| fail(&e.to_string()))?;
        Ok(host
            .borrow_mut()
            .export_result(wi, result, true)
            .to_string())
    }

    fn render_export(
        world: &World2,
        a: &Value,
        data_packs: Vec<PathBuf>,
        observer: Option<Observer>,
    ) -> Result<ExportResult> {
        let dir = Path::new(string(&a[2])?);
        let request = &a[3];
        if !dir.is_dir() {
            return Err(format!(
                "Directory {} does not exist or is not a directory",
                dir.display()
            )
            .into());
        }
        let name = string(&request["name"])?;
        let folder = super::super::export::directory_name(name);
        if matches!(folder.as_str(), "" | "." | "..") {
            return Err("invalid world name".into());
        }
        let path = dir.join(folder);
        let settings = WorldExportSettings {
            observer,
            global_fixups: std::env::var("WP_GLOBAL_FIXUPS").as_deref() == Ok("1"),
            disable_block_rules: request["disableBlockRules"] == true,
            leave_sand_floating: request["leaveSandFloating"] == true,
            threads: request["threads"]
                .as_str()
                .map(str::parse::<i32>)
                .transpose()?
                .map(|n| n.max(1) as usize),
            data_packs,
            ..if request["selection"].is_null() {
                world.saved_export_settings()?
            } else {
                WorldExportSettings::from_script(&request["selection"])?
            }
        };
        let progress = &mut |id, fraction| {
            if let Some(out) = &settings.observer {
                if fraction == 0. || fraction == 1. {
                    out.send(Update::Dimension(id, fraction))?;
                }
            }
            Ok(())
        };
        let report = if let Some(backup) = request["backup"].as_str() {
            let (report, previous) = world.export_with_backup_progress(
                &path,
                name,
                &settings,
                &Backup::To(backup.into()),
                progress,
            )?;
            if let Some(path) = previous {
                eprintln!("Backup {}", path.display());
            }
            report
        } else {
            if path.is_dir() {
                return Err("Directory already exists and no backup directory specified".into());
            }
            world.export_named_progress(&path, name, &settings, progress)?
        };
        for pending in &report.pending {
            eprintln!("Incomplete export: {pending}")
        }
        let dimension = if settings.explicit_tiles || !settings.tiles.is_empty() {
            settings.dimensions.iter().next().copied()
        } else {
            None
        };
        Ok(ExportResult {
            path,
            dimension,
            report,
        })
    }
    fn export_result(
        &mut self,
        wi: usize,
        ExportResult {
            path,
            dimension,
            report,
        }: ExportResult,
        include_stats: bool,
    ) -> Value {
        let world = &self.worlds[wi];
        let mut stats = Vec::new();
        if include_stats {
            for (dim, data) in report.dimensions {
                let mut timings = Vec::new();
                for (stage, duration) in data.timings {
                    let key = match stage {
                        ExportStage::Terrain => json!("TERRAIN_GENERATION"),
                        ExportStage::BorderChunks => json!("BORDER_CHUNKS"),
                        ExportStage::PostProcessing => json!("POST_PROCESSING"),
                        ExportStage::BlockProperties => json!("BLOCK_PROPERTIES"),
                        ExportStage::DiskWriting => json!("DISK_WRITING"),
                        ExportStage::Fixups => json!("FIXUPS"),
                        ExportStage::Layer(layer) => {
                            layer_info(world, wi, layer, &mut self.layers, &mut self.material_refs)
                        }
                    };
                    timings.push(json!([key, duration.as_nanos().to_string()]));
                }
                // JavaWorldExporter does not populate Stats.size. Keep
                // region_bytes on the native report only.
                stats.push(json!([dim,{
                    "surfaceArea":data.surface_area, "landArea":data.land_area,
                    "waterArea":data.water_area, "size":0,
                    "time":data.elapsed.as_millis(), "timings":timings
                }]));
            }
        }
        json!({"path":path,"dimension":dimension,"stats":stats})
    }
}
