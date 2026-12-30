// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter region scheduling and landscape passes.
mod fixups;
mod parallel;
mod placement;
pub(crate) mod point_order;
pub mod progress;
mod store;
use crate::{
    anvil::{self, Result},
    chunk_factory::{Chunk, MaterialId, TerrainPalette, WorldPainterChunkFactory},
    dimension::Dimension,
    materials::NamedPalette,
    tile::Layer,
};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
    time::{Duration, Instant},
};

pub type Coordinates = (i32, i32);

/// Iterate a sorted, sparse set of chunks in world X then world Y order.
/// Each item covers one local X and all sixteen local Y positions.
pub(crate) fn column_strips(
    keys: &[Coordinates],
) -> impl Iterator<Item = (Coordinates, usize)> + '_ {
    keys.chunk_by(|a, b| a.0 == b.0)
        .flat_map(|row| (0..16).flat_map(move |dx| row.iter().map(move |&key| (key, dx))))
}

// InvertedWorld reads through the original region. Store only writes in
// roof coordinates so later decorations can see newly interned states too.
struct InvertedWorld {
    axis: i32,
    materials: Vec<MaterialId>,
    writes: std::collections::HashMap<[i32; 3], MaterialId>,
}
impl InvertedWorld {
    fn extend(&mut self, palette: &mut NamedPalette) -> Result<()> {
        for i in self.materials.len()..palette.state_count() {
            let id = i as MaterialId;
            let inverted = match crate::ceiling::inversion(
                palette.state(id),
                palette.numbered(),
                palette.properties(id).vertical,
            ) {
                Some(state) => palette.by_identity(&state)?,
                None => id,
            };
            self.materials.push(palette.stored(inverted));
        }
        Ok(())
    }
}
pub struct Region {
    inverted: Option<Box<InvertedWorld>>,
    pub coords: Coordinates,
    /// WorldPainter XY anchors and inclusive bounds for objects placed during fixups.
    pub object_fixups: Vec<([i32; 2], [i32; 4])>,
    /// Absolute chunk coordinates including the one-chunk margin for neighbouring features.
    pub chunks: BTreeMap<Coordinates, Chunk>,
}
impl Region {
    pub fn new(coords: Coordinates) -> Self {
        Self {
            coords,
            chunks: BTreeMap::new(),
            object_fixups: Vec::new(),
            inverted: None,
        }
    }
    pub(crate) fn inverted_view(
        &mut self,
        axis: i32,
        p: &mut NamedPalette,
        render: impl FnOnce(&mut Self, &mut NamedPalette) -> Result<()>,
    ) -> Result<()> {
        let mut view = Box::new(InvertedWorld {
            axis,
            materials: Vec::new(),
            writes: Default::default(),
        });
        view.extend(p)?;
        self.inverted = Some(view);
        let result = render(self, p);
        let mut view = self.inverted.take().unwrap();
        result?;
        view.extend(p)?;
        for ([x, y, z], id) in view.writes {
            self.set_block(x, y, axis - z, view.materials[id as usize]);
        }
        Ok(())
    }
    /// WorldPainter uses horizontal X/Y coordinates and vertical Z.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<MaterialId> {
        let c = self.chunks.get(&(x >> 4, y >> 4))?;
        if !(c.min..c.max).contains(&z) {
            return None;
        }
        let read = |height| c.material((x & 15) as usize, height, (y & 15) as usize);
        Some(if let Some(view) = &self.inverted {
            view.writes
                .get(&[x, y, z])
                .copied()
                .unwrap_or_else(|| view.materials[read(view.axis - z) as usize])
        } else {
            read(z)
        })
    }
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: MaterialId) {
        if let Some(c) = self.chunks.get_mut(&(x >> 4, y >> 4)) {
            if let Some(view) = &mut self.inverted {
                if (c.min..c.max).contains(&z)
                    && (c.min..c.write_limit()).contains(&(view.axis - z))
                {
                    let old = view.writes.insert([x, y, z], id);
                    if id == 0 && old.is_some_and(|v| v != 0) {
                        c.nbt.mark_removed_block(c.min, view.axis - z);
                    }
                }
            } else if (c.min..c.write_limit()).contains(&z) {
                let block =
                    &mut c.columns[((x & 15) + 16 * (y & 15)) as usize][(z - c.min) as usize];
                c.nbt.replace_block(c.min, z, block, id);
            }
        }
    }
    // InvertedWorld.addTileEntity uses the reflection axis itself as
    // its upper bound. A tunnel roof may wrap an already inverted ceiling.
    pub(crate) fn accepts_tile_entity(&self, target: Coordinates, mut height: i32) -> bool {
        if let Some(view) = &self.inverted {
            if height > view.axis {
                return false;
            }
            height = view.axis - height;
        }
        self.chunks.get(&target).is_some_and(|c| {
            c.nbt
                .ceiling
                .as_ref()
                .is_none_or(|v| height <= v.reflection.axis)
        })
    }
    pub fn owns(&self, x: i32, z: i32) -> bool {
        (x >> 5, z >> 5) == self.coords
    }
    /// AbstractWorldExporter.getExportersForRegion considers all tiles in
    /// the surrounding ring, even for a partial export. The caller supplies
    /// the flattened dimension so master-only tiles contribute their layers.
    pub(crate) fn active_exporters<'a, 'b>(
        &self,
        d: &Dimension,
        factory: &WorldPainterChunkFactory<'_>,
        layers: &'a mut [Box<dyn SecondPassLayerExporter + 'b>],
    ) -> Vec<&'a mut (dyn SecondPassLayerExporter + 'b)> {
        use crate::object_stream::map_mask;
        let present = d.region_layers(self.coords);
        let mut active: Vec<_> = layers
            .iter_mut()
            .filter(|l| {
                l.required_layer()
                    .is_none_or(|key| present.contains_key(&key))
            })
            .map(Box::as_mut)
            .collect();

        // AbstractWorldExporter inserts allLayers (HashSet) into a HashMap
        // of both first- and second-pass exporters. Collections.sort retains
        // the keySet traversal for ties, including ForestFloor's index 1001.
        // The synthetic goodies chest is not an entry in that map.
        let all_mask = map_mask(present.len());
        let first = factory
            .exporters
            .iter()
            .filter(|e| e.apply_everywhere() || present.contains_key(&e.layer()))
            .count();
        let second = active.iter().filter(|e| e.timing_layer().is_some()).count();
        let exporters_mask = map_mask(first + second);
        for group in active.chunk_by_mut(|a, b| a.order().compare(b.order()).is_eq()) {
            if group.len() > 1 {
                group.sort_by_key(|e| {
                    let hash = e.timing_layer().map_or(0, |l| l.spread());
                    let origin = e
                        .timing_layer()
                        .and_then(|l| present.get(&l))
                        .copied()
                        .unwrap_or_default();
                    (hash & exporters_mask, hash & all_mask, origin)
                });
            }
        }
        active
    }
    /// Encode a bounded strip in parallel, then feed the Anvil writer in
    /// its original z-major order (including holes in partial regions).
    pub(crate) fn write_parallel(
        &self,
        dir: &Path,
        seconds: u32,
        encode: impl Fn(&Chunk) -> Result<Vec<u8>> + Sync,
    ) -> Result<()> {
        if rayon::current_thread_index().is_none() || rayon::current_num_threads() < 2 {
            return self.write(dir, seconds, encode);
        }
        let (rx, rz) = self.coords;
        let mut strip = Vec::new().into_iter();
        anvil::sparse_region(dir, [rx, rz], seconds, |x, z| {
            if strip.len() == 0 {
                strip = (0..64)
                    .into_par_iter()
                    .with_min_len(4)
                    .map(|offset| {
                        let key = (x + offset % 32, z + offset / 32);
                        self.chunks
                            .get(&key)
                            .map(&encode)
                            .transpose()
                            .map_err(|e| e.to_string())
                    })
                    .collect::<Vec<_>>()
                    .into_iter();
            }
            Ok(strip.next().expect("nonempty strip")?)
        })
    }

    pub fn write(
        &self,
        dir: &Path,
        seconds: u32,
        mut encode: impl FnMut(&Chunk) -> Result<Vec<u8>>,
    ) -> Result<()> {
        let (rx, rz) = self.coords;
        anvil::sparse_region(dir, [rx, rz], seconds, |x, z| {
            self.chunks.get(&(x, z)).map(&mut encode).transpose()
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Carve,
    AddFeatures,
}
dyn_clone::clone_trait_object!(SecondPassLayerExporter);
pub trait SecondPassLayerExporter: dyn_clone::DynClone + Send {
    /// None for minimum layers and unconditional passes such as the spawn chest.
    fn required_layer(&self) -> Option<Layer> {
        None
    }
    /// Minimum layers still contribute to the same layer's statistics.
    fn timing_layer(&self) -> Option<Layer> {
        self.required_layer()
    }
    fn priority(&self) -> i32;
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        crate::layer_order::LayerOrder::builtin(
            self.priority(),
            self.export_index(),
            self.required_layer(),
        )
    }
    fn export_index(&self) -> Option<i32> {
        None
    }
    fn defers_objects(&self) -> bool {
        false
    }
    fn take_objects(&mut self, _: &mut Vec<crate::objects::layer::ObjectFixup>) {}
    fn discard_fixups(&mut self) {}
    fn after_fixups(&mut self, _: &Dimension, _: &mut Region, _: &mut NamedPalette) -> Result<()> {
        Ok(())
    }
    fn supports(&self, stage: Stage) -> bool;
    fn render(
        &mut self,
        stage: Stage,
        dimension: &Dimension,
        region: &mut Region,
        palette: &mut NamedPalette,
    ) -> Result<()>;
}

/// ChunkFactory.Stats keys. Timings sum worker durations and may overlap.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ExportStage {
    Terrain,
    Layer(Layer),
    BorderChunks,
    PostProcessing,
    BlockProperties,
    DiskWriting,
    Fixups,
}

#[derive(Default)]
pub struct ExportStats {
    /// Wall time, including setup and all outstanding writes.
    pub elapsed: Duration,
    pub timings: BTreeMap<ExportStage, Duration>,
    /// Combined lengths of the dimension's region and entity files.
    pub region_bytes: u64,
    pub chunks: u64,
    pub land_area: u64,
    pub water_area: u64,
    pub surface_area: u64,
}

impl ExportStats {
    pub(crate) fn record(&mut self, stage: ExportStage, duration: Duration) {
        *self.timings.entry(stage).or_default() += duration;
    }

    pub(crate) fn render_layer(
        &mut self,
        layer: &mut dyn SecondPassLayerExporter,
        stage: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let start = Instant::now();
        layer.render(stage, d, r, p)?;
        if let Some(key) = layer.timing_layer() {
            self.record(ExportStage::Layer(key), start.elapsed());
        }
        Ok(())
    }
}

pub(crate) struct TileSelection<'a> {
    pub keys: &'a HashSet<Coordinates>,
    pub order: std::borrow::Cow<'a, [Coordinates]>,
}
impl<'a> TileSelection<'a> {
    pub(crate) fn from_set(keys: &'a HashSet<Coordinates>) -> Self {
        // Low-level callers may only have an unordered Rust set. Use a
        // stable tie-break when no insertion order has been supplied.
        let mut order: Vec<_> = keys.iter().copied().collect();
        order.sort_unstable();
        point_order::sort(&mut order);
        Self {
            keys,
            order: order.into(),
        }
    }
}

pub fn regions(d: &Dimension, selection: Option<&HashSet<Coordinates>>) -> Vec<Coordinates> {
    let edges = crate::border::Edges::new(d, selection.is_none());
    region_order(
        d,
        None,
        selection.map(TileSelection::from_set).as_ref(),
        &edges,
        &edges.walls(d),
    )
}
fn region_order(
    d: &Dimension,
    ceiling: Option<&Dimension>,
    selection: Option<&TileSelection>,
    edges: &crate::border::Edges,
    walls: &BTreeSet<Coordinates>,
) -> Vec<Coordinates> {
    let region = |(x, y): Coordinates| (x >> 2, y >> 2);
    // AbstractWorldExporter schedules selected tiles directly, including empty
    // neighbours. Avoid expanding all master tiles for a partial export.
    let targets: HashSet<_> = if let Some(tiles) = selection {
        tiles.order.iter().copied().map(region).collect()
    } else {
        d.coords()
            .chain(ceiling.into_iter().flat_map(|c| c.coords()))
            .chain(edges.tiles.iter().chain(walls).copied())
            .map(region)
            .collect()
    };
    let mut regions: Vec<_> = targets.into_iter().collect();
    if let Some(first) = regions.iter().map(|p| p.1).min() {
        if regions.len() > 1 && regions.iter().all(|p| p.1 == first) {
            // A single row is traversed directly as a Java HashSet. Rebuild
            // insertion order for colliding regions from the source tile sets.
            let mut seen = HashSet::new();
            regions.clear();
            let mut add = |tiles: &[Coordinates], radius: i32| {
                for &(x, y) in tiles {
                    for dx in -radius..=radius {
                        for dy in -radius..=radius {
                            let key = region((x + dx, y + dy));
                            if seen.insert(key) {
                                regions.push(key);
                            }
                        }
                    }
                }
            };
            if let Some(tiles) = selection {
                add(&tiles.order, 0);
            } else {
                // A scaled master tile spans at least four region rows.
                add(&d.ordered_tiles(), d.border.export_radius());
                if let Some(upper) = ceiling {
                    add(&upper.ordered_tiles(), 0);
                }
            }
            point_order::sort(&mut regions);
            return regions;
        }
        // Interleave the first two rows so neighbouring regions are ready for fixups.
        regions.sort_unstable_by_key(|&(x, z)| {
            if z <= first + 1 {
                (first, x, z)
            } else {
                (z, x, z)
            }
        });
    }
    regions
}

pub fn export_regions(
    factory: &mut WorldPainterChunkFactory<'_>,
    selection: Option<&HashSet<Coordinates>>,
    palette: &mut NamedPalette,
    layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
    save: impl FnMut(&mut Region, &mut NamedPalette) -> Result<()>,
) -> Result<ExportStats> {
    export_with_ceiling(factory, selection, palette, layers, None, save)
}
pub fn export_with_ceiling(
    factory: &mut WorldPainterChunkFactory<'_>,
    selection: Option<&HashSet<Coordinates>>,
    palette: &mut NamedPalette,
    layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
    ceiling: Option<&mut crate::ceiling::Ceiling<'_>>,
    mut save: impl FnMut(&mut Region, &mut NamedPalette) -> Result<()>,
) -> Result<ExportStats> {
    export_pipeline(
        factory,
        selection.map(TileSelection::from_set).as_ref(),
        palette,
        layers,
        ceiling,
        None,
        None,
        Some(1),
        false,
        None,
        &mut |_| Ok(()),
        Output::Callback(&mut save),
    )
}

type FileWriter<'a> = dyn Fn(&mut Region, &NamedPalette) -> Result<()> + Sync + 'a;
pub(crate) enum Output<'a> {
    Callback(&'a mut dyn FnMut(&mut Region, &mut NamedPalette) -> Result<()>),
    Files(&'a FileWriter<'a>),
}
impl Output<'_> {
    fn write(&mut self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        match self {
            Self::Callback(save) => save(r, p),
            Self::Files(save) => save(r, p),
        }
    }
}
pub(crate) fn export_pipeline(
    factory: &mut WorldPainterChunkFactory<'_>,
    selection: Option<&TileSelection>,
    palette: &mut NamedPalette,
    layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
    mut ceiling: Option<&mut crate::ceiling::Ceiling<'_>>,
    post: Option<&crate::post_process::PostProcessor>,
    properties: Option<&crate::lighting::BlockPropertiesCalculator>,
    threads: Option<usize>,
    global_fixups: bool,
    observer: Option<&progress::Observer>,
    progress: &mut dyn FnMut(f32) -> Result<()>,
    mut output: Output<'_>,
) -> Result<ExportStats> {
    let started = Instant::now();
    let properties = properties.filter(|p| p.enabled());
    let mut stats = ExportStats::default();
    layers.sort_by(|a, b| a.order().compare(b.order()));
    if let Some(c) = ceiling.as_mut() {
        let (min, max) = factory.dimension.build_limits();
        if c.factory.dimension.build_limits() != (min, max) || c.height <= min || c.height > max {
            return Err("incompatible ceiling build limits".into());
        }
        c.layers.sort_by(|a, b| a.order().compare(b.order()));
    }
    let upper = ceiling.as_ref().map(|c| c.factory.dimension);
    let ceiling_edges = upper.map(|d| crate::border::Edges::ceiling(d, selection.is_none()));
    let edges = crate::border::Edges::new(factory.dimension, selection.is_none());
    let walls = edges.walls(factory.dimension);
    let order = region_order(factory.dimension, upper, selection, &edges, &walls);
    if let Some(observer) = observer {
        observer.send(progress::Update::Regions(order.len()))?;
    }
    let mut fixups = fixups::Queue::new(&order, global_fixups);
    let mut cache = std::collections::HashMap::new();
    let mut generated = Vec::new();
    let plan = parallel::Plan {
        selection: selection.map(|s| s.keys),
        edges: &edges,
        walls: &walls,
        ceiling_edges: ceiling_edges.as_ref(),
        post,
        properties,
    };
    let (min, max) = factory.dimension.build_limits();
    let profile = std::env::var("MCEM_EXPORT_PROFILE").as_deref() == Ok("1");
    let count = parallel::worker_count(order.len(), max - min, ceiling.is_some(), threads);
    let pool = if count > 1 {
        Some(
            rayon::ThreadPoolBuilder::new()
                .num_threads(count)
                .thread_name(|i| format!("exporting-{i}"))
                .build()?,
        )
    } else {
        None
    };
    let mut staged = if layers.iter().any(|l| l.defers_objects()) {
        // The parallel renderer already holds one batch of regions at once.
        // Keep their owner chunks through global fixups if that's the whole
        // export. Larger worlds continue to spill batches to a temporary file.
        let resident = global_fixups
            && count == order.len()
            && pool.is_some()
            && matches!(output, Output::Files(_));
        Some(store::Store::new(resident)?)
    } else {
        None
    };
    let direct = match &output {
        Output::Files(write) if staged.is_none() && pool.is_some() => Some(*write),
        _ => None,
    };
    let mut workers = Vec::new();
    if pool.is_some() {
        for _ in 0..count {
            workers.push(parallel::Worker {
                factory: factory.clone(),
                palette: palette.clone(),
                layers: layers.to_vec(),
                ceiling: ceiling.as_deref().cloned(),
                ids: (0..palette.state_count())
                    .map(|i| i as MaterialId)
                    .collect(),
            });
        }
    }
    // A notification-driven export and the legacy neighbour fixup path
    // both depend on the original ordered barriers. The unobserved MCEM
    // file export only needs order when applying the deferred operations.
    let mut scheduled = match (&pool, &output) {
        (Some(pool), Output::Files(write))
            if global_fixups && observer.is_none() && order.len() > count =>
        {
            Some(
                parallel::render_queue(
                    pool,
                    &plan,
                    &mut workers,
                    &order,
                    palette,
                    staged.as_mut(),
                    *write,
                    progress,
                )?
                .into_iter(),
            )
        }
        _ => None,
    };
    for (batch, coords) in order.chunks(count).enumerate() {
        let results = if let Some(ready) = &mut scheduled {
            ready
                .by_ref()
                .take(coords.len())
                .map(Ok)
                .collect::<Vec<_>>()
        } else if let Some(pool) = &pool {
            pool.install(|| {
                workers
                    .par_iter_mut()
                    .zip(coords.par_iter())
                    .enumerate()
                    .map(|(slot, (w, &pos))| {
                        plan.render(
                            pos,
                            &mut w.factory,
                            &mut w.palette,
                            &mut w.layers,
                            w.ceiling.as_mut(),
                            progress::Reporter {
                                observer,
                                index: batch * count + slot,
                            },
                        )
                        .and_then(|mut result| {
                            if let Some(write) = direct {
                                if result.stats.chunks != 0 {
                                    let start = Instant::now();
                                    write(&mut result.region, &w.palette)?;
                                    result
                                        .stats
                                        .record(ExportStage::DiskWriting, start.elapsed());
                                }
                                result.region.chunks.clear();
                            }
                            Ok(result)
                        })
                        .map_err(|e| format!("region {pos:?}: {e}"))
                    })
                    .collect::<Vec<_>>()
            })
        } else {
            vec![Ok(plan.render(
                coords[0],
                factory,
                palette,
                layers,
                ceiling.as_deref_mut(),
                progress::Reporter {
                    observer,
                    index: batch,
                },
            )?)]
        };
        for (slot, result) in results.into_iter().enumerate() {
            let index = batch * count + slot;
            let parallel::Rendered {
                mut region,
                stats: totals,
                jobs,
            } = result?;
            let (rx, rz) = region.coords;
            let save_region = totals.chunks != 0;
            stats.chunks += totals.chunks;
            stats.land_area += totals.land_area;
            stats.water_area += totals.water_area;
            stats.surface_area += totals.surface_area;
            if save_region {
                for (stage, duration) in totals.timings {
                    stats.record(stage, duration);
                }
            }
            if save_region || !jobs.is_empty() {
                if let Some(store) = staged.as_mut() {
                    if save_region {
                        generated.push(region.coords);
                    }
                    if !jobs.is_empty() {
                        fixups.push(
                            index,
                            region.coords,
                            jobs,
                            factory.dimension.build_limits(),
                        )?;
                    }
                    if save_region && scheduled.is_none() {
                        let start = Instant::now();
                        if let Some(pool) = &pool {
                            let translation = workers[slot].translation(palette)?;
                            store.put_region(region, pool, translation)?;
                        } else {
                            for (_, chunk) in region.chunks {
                                if (chunk.x >> 5, chunk.z >> 5) == (rx, rz) {
                                    store.put(chunk)?;
                                }
                            }
                        }
                        stats.record(ExportStage::DiskWriting, start.elapsed());
                    }
                } else if save_region && direct.is_none() {
                    let start = Instant::now();
                    output.write(&mut region, palette)?;
                    stats.record(ExportStage::DiskWriting, start.elapsed());
                }
            }
            // Call only on the coordinating thread. Report 100% after
            // the remaining fixups and staged writes have finished.
            if scheduled.is_none() && index + 1 < order.len() {
                progress((index + 1) as f32 / order.len() as f32)?;
            }
            // No worker can be reused after the final owner was staged.
            // Release its palette and exporter clones before the global pass.
            if index + 1 == order.len() {
                workers.clear();
            }
            // Even an empty region can release pending object placements.
            if let Some(ready) = fixups.release(index) {
                let store = staged.as_mut().expect("only staged regions queue fixups");
                let report = progress::Reporter { observer, index };
                let total: usize = ready.iter().map(|(_, jobs)| jobs.len()).sum();
                let mut completed = 0;
                if let Some(out) = observer {
                    if global_fixups {
                        out.send(progress::Update::Remaining(index))?;
                    }
                }
                let group_jobs = global_fixups
                    && observer.is_none()
                    && pool.is_some()
                    && properties.is_some()
                    && !palette.numbered()
                    && matches!(output, Output::Files(_));
                let mut placement_workers = Vec::new();
                let mut parallel_jobs = 0;
                let fixup_started = Instant::now();
                let mut chunks = fixups::Cache::new();
                for (coords, jobs) in ready {
                    let start = Instant::now();
                    if observer.is_some() {
                        report.message(
                            progress::Pass::Fixups,
                            &format!("Performing fixups for region {},{}", coords.0, coords.1),
                        )?;
                    }
                    chunks.window.coords = coords;
                    // Reuse master terrain for the region and its usual object overhang.
                    let (x, y) = (coords.0 * 32, coords.1 * 32);
                    let view = factory
                        .dimension
                        .region_view([x - 2, y - 2], [x + 33, y + 33]);
                    let jobs = jobs
                        .into_iter()
                        .map(|job| placement::Placement::new(job, (min, max)))
                        .collect::<Result<Vec<_>>>()?;
                    let mut remaining = jobs.as_slice();
                    while !remaining.is_empty() {
                        if group_jobs && remaining.len() > 1 {
                            let (consumed, parallel) = placement::apply_ready(
                                remaining,
                                view.as_ref(),
                                &plan,
                                &mut chunks,
                                store,
                                pool.as_ref().unwrap(),
                                palette,
                                layers,
                                &mut placement_workers,
                            )?;
                            if consumed != 0 {
                                parallel_jobs += parallel;
                                remaining = &remaining[consumed..];
                                continue;
                            }
                        }
                        remaining[0].sequential(
                            view.as_ref(),
                            &plan,
                            &mut chunks,
                            store,
                            pool.as_ref(),
                            palette,
                            layers,
                            &mut cache,
                        )?;
                        remaining = &remaining[1..];
                        if observer.is_some() {
                            completed += 1;
                            report.fraction(
                                progress::Pass::Fixups,
                                completed as f32 / total as f32,
                            )?;
                        }
                    }
                    stats.record(ExportStage::Fixups, start.elapsed());
                }
                let flush = Instant::now();
                chunks.flush(store, pool.as_ref())?;
                if profile {
                    eprintln!("=== Deferred objects: {parallel_jobs}/{total} in independent groups, {:.3}s", fixup_started.elapsed().as_secs_f64());
                }
                stats.record(ExportStage::DiskWriting, flush.elapsed());
            }
            if let Some(out) = observer {
                out.send(progress::Update::End(index))?;
            }
        }
    }
    drop(workers);
    let final_write = Instant::now();
    if let Some(mut store) = staged {
        if let (Some(pool), Output::Files(write)) = (&pool, &output) {
            // Take each owner once. Only taking ownership or reading the
            // shared file requires a lock. Decode and write in parallel.
            let source = std::sync::Mutex::new(store);
            // Nested chunk work can steal other Rayon tasks. Limit the
            // number of live owners even when one encoder helps another.
            let next = std::sync::atomic::AtomicUsize::new(0);
            let writing = pool.install(|| {
                (0..count.min(generated.len()))
                    .into_par_iter()
                    .map(|_| {
                        let mut elapsed = Duration::default();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&coords) = generated.get(i) else {
                                break;
                            };
                            let records = source
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .read_owner(coords)
                                .map_err(|e| format!("reading region {coords:?}: {e}"))?;
                            let mut region = records
                                .decode()
                                .map_err(|e| format!("decoding region {coords:?}: {e}"))?;
                            let start = Instant::now();
                            write(&mut region, palette)
                                .map_err(|e| format!("saving region {coords:?}: {e}"))?;
                            elapsed += start.elapsed();
                        }
                        Ok::<_, String>(elapsed)
                    })
                    .try_reduce(Duration::default, |a, b| Ok(a + b))
            })?;
            stats.record(ExportStage::DiskWriting, writing);
        } else {
            for coords in generated {
                let mut region = Region::new(coords);
                let (x, y) = (coords.0 * 32, coords.1 * 32);
                store.load(&mut region, [x - 1, y - 1, x + 32, y + 32], None)?;
                let start = Instant::now();
                output.write(&mut region, palette)?;
                stats.record(ExportStage::DiskWriting, start.elapsed());
            }
        }
    }
    if profile {
        eprintln!(
            "=== Final write: {:.3}s, total export {:.3}s",
            final_write.elapsed().as_secs_f64(),
            started.elapsed().as_secs_f64()
        );
    }
    stats.elapsed = started.elapsed();
    Ok(stats)
}
