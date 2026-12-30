// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter.parallelExportRegions and ThreadUtils.chooseThreadCountForExport.
use super::progress::{Pass, Reporter, Update};
use super::*;
use crate::{border::Edges, ceiling::Ceiling, objects::layer::ObjectFixup};

pub(super) fn worker_count(
    regions: usize,
    height: i32,
    ceiling: bool,
    limit: Option<usize>,
) -> usize {
    if regions < 2 {
        return 1;
    }
    if let Some(n) = limit {
        return n.clamp(1, regions);
    }
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    let Ok(mut system) = sysinfo::System::new() else {
        return 1;
    };
    system.refresh_memory();
    let mut available = system.available_memory();
    if let Some(group) = system.cgroup_limits() {
        available = available.min(group.free_memory);
    }
    // Java budgets 250 MB per region. Allow extra space for tall dimensions,
    // light buffers, the inverted world and the coordinator's fixup window.
    let volume = 34 * 34 * 256 * height as u64;
    let bytes = 250_000_000u64.max(volume * if ceiling { 8 } else { 5 });
    let capacity = (available / bytes).saturating_sub(1);
    regions.min(cpus).min(capacity as usize).max(1)
}

pub(super) struct Worker<'a, 'b, 'c> {
    pub factory: WorldPainterChunkFactory<'a>,
    pub palette: NamedPalette,
    pub layers: Vec<Box<dyn SecondPassLayerExporter + 'b>>,
    pub ceiling: Option<Ceiling<'c>>,
    pub ids: Vec<MaterialId>,
}
impl Worker<'_, '_, '_> {
    /// Each worker starts with identical project and object IDs. Only states
    /// created during rendering need translation before sharing a fixup store.
    pub fn translation(&mut self, global: &mut NamedPalette) -> Result<Option<&[MaterialId]>> {
        for i in self.ids.len()..self.palette.state_count() {
            let id = i as MaterialId;
            let mapped = global.translate_from(&self.palette, id)?;
            self.ids.push(mapped);
        }
        Ok(self
            .ids
            .iter()
            .enumerate()
            .any(|(i, &id)| i != id as usize)
            .then_some(self.ids.as_slice()))
    }
}

pub(super) struct Plan<'a> {
    pub selection: Option<&'a HashSet<Coordinates>>,
    pub edges: &'a Edges,
    pub walls: &'a BTreeSet<Coordinates>,
    pub ceiling_edges: Option<&'a Edges>,
    pub post: Option<&'a crate::post_process::PostProcessor>,
    pub properties: Option<&'a crate::lighting::BlockPropertiesCalculator>,
}
pub(super) struct Rendered {
    pub region: Region,
    pub stats: ExportStats,
    pub jobs: Vec<ObjectFixup>,
}
impl Plan<'_> {
    pub fn render(
        &self,
        (rx, rz): Coordinates,
        factory: &mut WorldPainterChunkFactory<'_>,
        palette: &mut NamedPalette,
        layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
        mut ceiling: Option<&mut Ceiling<'_>>,
        report: Reporter<'_>,
    ) -> Result<Rendered> {
        let Self {
            selection,
            edges,
            walls,
            ceiling_edges,
            post,
            properties,
        } = *self;
        if let Some(out) = report.observer {
            out.send(Update::Start(report.index, (rx, rz), ceiling.is_some()))?;
        }
        let upper = ceiling.as_ref().map(|c| c.factory.dimension);
        let mut stats = ExportStats::default();
        let mut jobs = Vec::new();
        let mut region = Region::new((rx, rz));
        let origin = |r: i32| {
            r.checked_mul(32)
                .filter(|&v| v > i32::MIN && v <= i32::MAX - 32)
                .ok_or("region margin overflow")
        };
        let (ox, oz) = (origin(rx)?, origin(rz)?);

        // Large objects can reach past the default one-chunk border. Limit the
        // expanded pass to present tiles and retain chunk X/Y iteration order.
        let mut candidates = Vec::new();
        let x0 = ox.saturating_sub(1);
        let z0 = oz.saturating_sub(1);
        let x1 = (ox + 31).saturating_add(1);
        let z1 = (oz + 31).saturating_add(1);
        let view = factory.dimension.region_view([x0, z0], [x1, z1]);
        let dimension = view.as_ref();
        let extra = |set: &BTreeSet<Coordinates>| {
            set.range((x0 >> 3, i32::MIN)..=(x1 >> 3, i32::MAX))
                .copied()
                .filter(|&(_, y)| (z0 >> 3..=z1 >> 3).contains(&y))
                .collect::<Vec<_>>()
        };
        for (a, b) in std::iter::once(dimension)
            .chain(upper)
            .flat_map(|d| d.tiles_in([x0 >> 3, z0 >> 3], [x1 >> 3, z1 >> 3]))
            .map(|t| (t.x, t.y))
            .chain(extra(&edges.tiles))
            .chain(extra(&walls))
        {
            let (tx, tz) = (a * 8, b * 8);
            if selection.is_some_and(|s| !s.contains(&(a, b))) {
                continue;
            }
            for x in x0.max(tx)..=x1.min(tx + 7) {
                for z in z0.max(tz)..=z1.min(tz + 7) {
                    candidates.push((x, z));
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        report.message(Pass::Terrain, "Generating landscape")?;
        let mut count = 0;
        let offset = |x, z| (x - x0) * 34 + (z - z0);
        for &(x, z) in &candidates {
            report.chunks(Pass::Terrain, &mut count, offset(x, z))?;
            let chunk = create_chunk(
                factory,
                dimension,
                x,
                z,
                palette,
                edges,
                region.owns(x, z).then_some(&mut stats),
            )?;
            if let Some(chunk) = chunk {
                if region.owns(x, z) {
                    stats.chunks += 1;
                    stats.land_area += u64::from(chunk.land_area);
                    stats.water_area += u64::from(chunk.water_area);
                    stats.surface_area += 256;
                }
                region.chunks.insert((x, z), chunk);
            }
        }
        report.chunks(Pass::Terrain, &mut count, 1156)?;
        // AbstractWorldExporter.exportRegion runs features for either pass,
        // but returns the surface pass's chunksGenerated flag to the saver.
        let save_region = stats.chunks != 0;
        let mut ceiling_generated = false;
        if let (Some(c), Some(edges)) = (ceiling.as_mut(), ceiling_edges) {
            report.message(Pass::Ceiling, "Generating ceiling")?;
            count = 0;
            for (x, z) in candidates {
                report.chunks(Pass::Ceiling, &mut count, offset(x, z))?;
                let d = c.factory.dimension;
                let chunk = create_chunk(
                    &mut c.factory,
                    d,
                    x,
                    z,
                    &mut c.palette,
                    edges,
                    region.owns(x, z).then_some(&mut stats),
                )?;
                if let Some(chunk) = chunk {
                    if region.owns(x, z) {
                        ceiling_generated = true;
                        if save_region && !region.chunks.contains_key(&(x, z)) {
                            stats.chunks += 1;
                        }
                    }
                    c.merge(&mut region, palette, chunk, dimension.bottomless)?;
                }
            }
            report.chunks(Pass::Ceiling, &mut count, 1156)?;
        }
        if save_region || ceiling_generated {
            let mut active = region.active_exporters(dimension, factory, layers);
            report.layers(false, &mut active, |layer, stage| {
                stats.render_layer(layer, stage, dimension, &mut region, palette)?;
                // Keep all carve fixups ahead of addFeatures fixups.
                layer.take_objects(&mut jobs);
                Ok(())
            })?;
            if let Some(c) = ceiling.as_mut() {
                c.features_with_stats(&mut region, palette, &mut stats, report)?;
            }

            if let Some(post) = post {
                let start = Instant::now();
                post.apply_observed(&mut region, palette, report)?;
                stats.record(ExportStage::PostProcessing, start.elapsed());
            }
            if let Some(calc) = properties {
                let start = Instant::now();
                calc.calculate_observed(&mut region, palette, report)?;
                stats.record(ExportStage::BlockProperties, start.elapsed());
            }
        }
        report.fraction(Pass::Region, 1.)?;
        Ok(Rendered {
            region,
            stats,
            jobs,
        })
    }
}

/// MC Earth Maps delays cross-region work until all owner chunks are staged.
/// Claim the next region as soon as an owner is written. Never queue live
/// regions: at most one is held per worker, even if the first region is slow.
/// Only compact stats and deferred jobs return to the coordinator.
pub(super) fn render_queue(
    pool: &rayon::ThreadPool,
    plan: &Plan<'_>,
    workers: &mut [Worker<'_, '_, '_>],
    order: &[Coordinates],
    palette: &mut NamedPalette,
    staged: Option<&mut store::Store>,
    write: &FileWriter<'_>,
    progress: &mut dyn FnMut(f32) -> Result<()>,
) -> Result<Vec<Rendered>> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Mutex,
    };
    let next = AtomicUsize::new(0);
    let profile = std::env::var("MCEM_EXPORT_PROFILE").as_deref() == Ok("1");
    let clock = Instant::now();
    let global = Mutex::new(palette);
    let resident = matches!(staged, Some(store::Store::Resident(_)));
    let store = staged.map(Mutex::new);
    let run = |worker: &mut Worker<'_, '_, '_>, index: usize| -> Result<Rendered> {
        let coords = order[index];
        let mut result = plan.render(
            coords,
            &mut worker.factory,
            &mut worker.palette,
            &mut worker.layers,
            worker.ceiling.as_mut(),
            Reporter {
                observer: None,
                index,
            },
        )?;
        let mut region = std::mem::replace(&mut result.region, Region::new(coords));
        if result.stats.chunks != 0 {
            let start = Instant::now();
            if let Some(store) = &store {
                // Material numbers belong to a worker. Intern the actual
                // states once, before another worker can use those chunks.
                let ids = worker.translation(&mut global.lock().unwrap())?;
                let encoded = store::Store::prepare(region, ids, resident)?;
                store.lock().unwrap().commit(encoded)?;
            } else {
                write(&mut region, &worker.palette)?;
            }
            result
                .stats
                .record(ExportStage::DiskWriting, start.elapsed());
        }
        Ok(result)
    };
    // Keep callbacks on the caller. Dropping the receiver on cancellation
    // stops workers after their current regions without blocking a sender.
    let mut results: Vec<_> = (0..order.len()).map(|_| None).collect();
    pool.in_place_scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel();
        for (slot, worker) in workers.iter_mut().enumerate() {
            let (next, run, tx) = (&next, &run, tx.clone());
            scope.spawn(move |_| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(pos) = order.get(index) else { break };
                let start = clock.elapsed();
                let result = run(worker, index).map_err(|err| format!("region {pos:?}: {err}"));
                if profile {
                    eprintln!(
                        "=== Region {index} slot {slot} start {:.4} finish {:.4}",
                        start.as_secs_f64(),
                        clock.elapsed().as_secs_f64()
                    );
                }
                let failed = result.is_err();
                if tx.send((index, result)).is_err() || failed {
                    break;
                }
            });
        }
        drop(tx);
        for done in 1..=order.len() {
            let (index, result) = rx.recv()?;
            results[index] = Some(result?);
            if done < order.len() {
                progress(done as f32 / order.len() as f32)?;
            }
        }
        Ok(())
    })?;
    Ok(results.into_iter().map(Option::unwrap).collect())
}

// As in AbstractWorldExporter.firstPass, exclude the one-chunk margin.
fn create_chunk(
    factory: &mut WorldPainterChunkFactory<'_>,
    dimension: &Dimension,
    x: i32,
    z: i32,
    palette: &mut NamedPalette,
    edges: &Edges,
    mut stats: Option<&mut ExportStats>,
) -> Result<Option<Chunk>> {
    if let Some(c) = factory.create_chunk_in(dimension, x, z, palette, stats.as_deref_mut())? {
        return Ok(Some(c));
    }
    let start = Instant::now();
    let chunk = edges.create(factory, dimension, x, z, palette)?;
    if let (Some(stats), Some(_)) = (stats, &chunk) {
        stats.record(ExportStage::BorderChunks, start.elapsed());
    }
    Ok(chunk)
}
