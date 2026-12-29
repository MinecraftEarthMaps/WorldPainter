// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter region scheduling and landscape passes.
mod store;
use crate::{
    anvil::{self, Result},
    chunk_factory::{Chunk, MaterialId, WorldPainterChunkFactory},
    dimension::Dimension,
    materials::NamedPalette,
    tile::Layer,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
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
                Some(state) => palette.intern(&state)?,
                None => id,
            };
            self.materials.push(inverted);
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
            if (c.min..c.max).contains(&z) {
                if let Some(view) = &mut self.inverted {
                    view.writes.insert([x, y, z], id);
                    return;
                }
                c.columns[((x & 15) + 16 * (y & 15)) as usize][(z - c.min) as usize] = id;
            }
        }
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
        layers: &'a mut [Box<dyn SecondPassLayerExporter + 'b>],
    ) -> Vec<&'a mut (dyn SecondPassLayerExporter + 'b)> {
        let (x, y) = (self.coords.0 * 4, self.coords.1 * 4);
        let mut present = BTreeSet::new();
        for tx in x - 1..=x + 4 {
            for ty in y - 1..=y + 4 {
                if let Some(tile) = d.tile(tx, ty) {
                    present.extend(tile.layers());
                }
            }
        }
        layers
            .iter_mut()
            .filter(|l| l.required_layer().is_none_or(|key| present.contains(&key)))
            .map(Box::as_mut)
            .collect()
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
pub trait SecondPassLayerExporter {
    /// None for minimum layers and unconditional passes such as the spawn chest.
    fn required_layer(&self) -> Option<Layer> {
        None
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

#[derive(Default)]
pub struct ExportStats {
    pub chunks: u64,
    pub land_area: u64,
    pub water_area: u64,
    pub surface_area: u64,
}

pub fn regions(d: &Dimension, selection: Option<&HashSet<Coordinates>>) -> Vec<Coordinates> {
    let edges = crate::border::Edges::new(d, selection.is_none());
    region_order(d, None, selection, &edges, &edges.walls(d))
}
fn region_order(
    d: &Dimension,
    ceiling: Option<&Dimension>,
    selection: Option<&HashSet<Coordinates>>,
    edges: &crate::border::Edges,
    walls: &BTreeSet<Coordinates>,
) -> Vec<Coordinates> {
    let region = |(x, y): Coordinates| (x >> 2, y >> 2);
    // AbstractWorldExporter schedules selected tiles directly, including empty
    // neighbours. Avoid expanding all master tiles for a partial export.
    let targets: HashSet<_> = if let Some(tiles) = selection {
        tiles.iter().copied().map(region).collect()
    } else {
        d.coords()
            .chain(ceiling.into_iter().flat_map(|c| c.coords()))
            .chain(edges.tiles.iter().chain(walls).copied())
            .map(region)
            .collect()
    };
    let mut regions: Vec<_> = targets.into_iter().collect();
    if let Some(first) = regions.iter().map(|p| p.1).min() {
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
    save: impl FnMut(&mut Region, &mut NamedPalette) -> Result<()>,
) -> Result<ExportStats> {
    export_pipeline(
        factory, selection, palette, layers, ceiling, None, None, save,
    )
}
pub(crate) fn export_pipeline(
    factory: &mut WorldPainterChunkFactory<'_>,
    selection: Option<&HashSet<Coordinates>>,
    palette: &mut NamedPalette,
    layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
    mut ceiling: Option<&mut crate::ceiling::Ceiling<'_>>,
    post: Option<&crate::post_process::PostProcessor>,
    properties: Option<&crate::lighting::BlockPropertiesCalculator>,
    mut save: impl FnMut(&mut Region, &mut NamedPalette) -> Result<()>,
) -> Result<ExportStats> {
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
    let mut staged = if layers.iter().any(|l| l.defers_objects()) {
        Some(store::Store::new()?)
    } else {
        None
    };
    let sequence: BTreeMap<_, _> = order
        .iter()
        .copied()
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect();
    let mut batches = BTreeMap::<usize, Vec<_>>::new();
    let mut cache = std::collections::HashMap::new();
    let mut generated = Vec::new();
    for (index, (rx, rz)) in order.into_iter().enumerate() {
        let mut region = Region::new((rx, rz));
        let origin = |r: i32| {
            r.checked_mul(32)
                .filter(|&v| v > i32::MIN && v <= i32::MAX - 32)
                .ok_or("region margin overflow")
        };
        let (ox, oz) = (origin(rx)?, origin(rz)?);
        let before = stats.chunks;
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
        for &(x, z) in &candidates {
            let chunk = match factory.create_chunk_in(dimension, x, z, palette)? {
                Some(c) => Some(c),
                None => edges.create(factory, dimension, x, z, palette)?,
            };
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
        // AbstractWorldExporter.exportRegion runs features for either pass,
        // but returns the surface pass's chunksGenerated flag to the saver.
        let save_region = stats.chunks != before;
        let mut ceiling_generated = false;
        if let (Some(c), Some(edges)) = (ceiling.as_mut(), ceiling_edges.as_ref()) {
            for (x, z) in candidates {
                let d = c.factory.dimension;
                let chunk = match c.factory.create_chunk(x, z, &mut c.palette)? {
                    Some(chunk) => Some(chunk),
                    None => edges.create(&mut c.factory, d, x, z, &mut c.palette)?,
                };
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
        }
        if save_region || ceiling_generated {
            let mut active = region.active_exporters(dimension, layers);
            for stage in [Stage::Carve, Stage::AddFeatures] {
                for layer in active.iter_mut().filter(|l| l.supports(stage)) {
                    layer.render(stage, dimension, &mut region, palette)?;
                }
            }
            if let Some(c) = ceiling.as_mut() {
                c.features(&mut region, palette)?;
            }
            let mut jobs = Vec::new();
            for layer in active {
                layer.take_objects(&mut jobs);
            }
            if let Some(post) = post {
                post.apply(&mut region, palette)?;
            }
            if let Some(calc) = properties {
                calc.calculate(&mut region, palette)?;
            }
            if let Some(store) = staged.as_mut() {
                if save_region {
                    generated.push(region.coords);
                }
                if !jobs.is_empty() {
                    // Wait for the eight scheduled neighbours. A displaced or oversized
                    // object may also need chunks beyond that ring for light samples.
                    let mut ready = index;
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            if let Some(&i) = sequence.get(&(rx + dx, rz + dy)) {
                                ready = ready.max(i);
                            }
                        }
                    }
                    for job in &jobs {
                        // A displaced entity may depend on a region beyond both
                        // the neighbour ring and the object's lighting samples.
                        for (cx, cy) in job.entity_chunks(factory.dimension.build_limits()) {
                            if let Some(&i) = sequence.get(&(cx >> 5, cy >> 5)) {
                                ready = ready.max(i);
                            }
                        }
                        let (lo, hi) = job.bounds()?;
                        let [a, b] = [lo[0], lo[1]].map(|v| v.saturating_sub(17) >> 9);
                        let [c, d] = [hi[0], hi[1]].map(|v| v.saturating_add(17) >> 9);
                        if a < rx - 1 || b < rz - 1 || c > rx + 1 || d > rz + 1 {
                            for (&(_, y), &i) in sequence.range((a, i32::MIN)..=(c, i32::MAX)) {
                                if (b..=d).contains(&y) {
                                    ready = ready.max(i);
                                }
                            }
                        }
                    }
                    batches
                        .entry(ready)
                        .or_default()
                        .push((region.coords, jobs));
                }
                if save_region {
                    for (_, chunk) in region.chunks {
                        if (chunk.x >> 5, chunk.z >> 5) == (rx, rz) {
                            store.put(chunk)?;
                        }
                    }
                }
            } else if save_region {
                save(&mut region, palette)?;
            }
        }
        // Even an empty region can release waiting batches. Break ties in
        // generation order so overlapping fixups see earlier accepted writes.
        if let Some(ready) = batches.remove(&index) {
            let store = staged.as_mut().expect("only staged regions queue fixups");
            for (coords, jobs) in ready {
                let mut window = Region::new(coords);
                let mut touched = HashSet::new();
                // Reuse master terrain for the region and its usual object overhang.
                let (x, y) = (coords.0 * 32, coords.1 * 32);
                let view = factory
                    .dimension
                    .region_view([x - 2, y - 2], [x + 33, y + 33]);
                for job in jobs {
                    let (lo, hi) = job.bounds()?;
                    let x0 = lo[0].saturating_sub(1) >> 4;
                    let y0 = lo[1].saturating_sub(1) >> 4;
                    let x1 = hi[0].saturating_add(1) >> 4;
                    let y1 = hi[1].saturating_add(1) >> 4;
                    let margin = i32::from(properties.is_some());
                    store.load(
                        &mut window,
                        [x0 - margin, y0 - margin, x1 + margin, y1 + margin],
                    )?;
                    // Entities can lie outside the block footprint. Load just their
                    // destinations without enlarging the lighting or frost passes.
                    let entity_chunks = job.entity_chunks(factory.dimension.build_limits());
                    for &(cx, cy) in &entity_chunks {
                        if !window.chunks.contains_key(&(cx, cy)) {
                            store.load(&mut window, [cx, cy, cx, cy])?;
                        }
                    }
                    let [ax, ay] = job.anchor_chunk();
                    let start = [x0.min(ax), y0.min(ay)];
                    let end = [x1.max(ax), y1.max(ay)];
                    let mut extended;
                    let d = if start[0] >= x - 2
                        && start[1] >= y - 2
                        && end[0] <= x + 33
                        && end[1] <= y + 33
                    {
                        &view
                    } else {
                        extended = factory.dimension.region_view([x0, y0], [x1, y1]);
                        // A displaced anchor may be far from the footprint. Frost only
                        // needs its tile, so avoid expanding every intervening tile.
                        if let std::borrow::Cow::Owned(ref mut v) = extended {
                            factory.dimension.copy_export_tile(v, ax >> 3, ay >> 3);
                        }
                        &extended
                    };
                    if job.apply(d, &mut window, palette, &mut cache)? {
                        touched.extend(entity_chunks);
                        for layer in layers.iter_mut() {
                            layer.after_fixups(d, &mut window, palette)?;
                        }
                        window.object_fixups.clear();
                        if let Some(post) = post {
                            post.after_object(&mut window, palette, lo, hi)?;
                        }
                        if let Some(calc) = properties {
                            calc.after_object(
                                &mut window,
                                palette,
                                [x0, y0, x1, y1],
                                lo[2],
                                hi[2],
                            )?;
                        }
                        touched.extend(
                            window
                                .chunks
                                .range((x0, i32::MIN)..=(x1, i32::MAX))
                                .filter_map(|(&key, _)| (y0..=y1).contains(&key.1).then_some(key)),
                        );
                    }
                }
                for (key, c) in window.chunks {
                    if touched.contains(&key) {
                        store.put(c)?;
                    }
                }
            }
        }
    }
    if let Some(mut store) = staged {
        for coords in generated {
            let mut region = Region::new(coords);
            let (x, y) = (coords.0 * 32, coords.1 * 32);
            store.load(&mut region, [x - 1, y - 1, x + 32, y + 32])?;
            save(&mut region, palette)?;
        }
    }
    Ok(stats)
}
