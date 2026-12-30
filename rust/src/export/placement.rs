// SPDX-License-Identifier: GPL-3.0-or-later
//! Second collision checks, placement and relighting. Two jobs can run
//! together only if their full read and write footprints are disjoint.
use super::*;
use crate::objects::{layer::ObjectFixup, transform::Transform};

type Transforms = std::collections::HashMap<(MaterialId, Transform), MaterialId>;

pub(super) struct Placement {
    job: ObjectFixup,
    lo: [i32; 3],
    hi: [i32; 3],
    bounds: [i32; 4],
    entities: BTreeSet<Coordinates>,
}

impl Placement {
    pub fn new(job: ObjectFixup, limits: (i32, i32)) -> Result<Self> {
        let (lo, hi) = job.bounds()?;
        let bounds = [
            lo[0].saturating_sub(1) >> 4,
            lo[1].saturating_sub(1) >> 4,
            hi[0].saturating_add(1) >> 4,
            hi[1].saturating_add(1) >> 4,
        ];
        let entities = job.entity_chunks(limits);
        Ok(Self {
            job,
            lo,
            hi,
            bounds,
            entities,
        })
    }

    fn area(&self, margin: i32) -> [i32; 4] {
        let [a, b, c, d] = self.bounds;
        [a - margin, b - margin, c + margin, d + margin]
    }

    fn apply(
        &self,
        d: &Dimension,
        plan: &parallel::Plan<'_>,
        window: &mut Region,
        palette: &mut NamedPalette,
        layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
        cache: &mut Transforms,
    ) -> Result<bool> {
        if !self.job.apply(d, window, palette, cache)? {
            return Ok(false);
        }
        for layer in layers {
            layer.after_fixups(d, window, palette)?;
        }
        window.object_fixups.clear();
        if let Some(post) = plan.post {
            post.after_object(window, palette, self.lo, self.hi)?;
        }
        if let Some(calc) = plan.properties {
            calc.after_object(window, palette, self.bounds, self.lo[2], self.hi[2])?;
        }
        Ok(true)
    }

    pub fn sequential(
        &self,
        d: &Dimension,
        plan: &parallel::Plan<'_>,
        chunks: &mut fixups::Cache,
        store: &mut store::Store,
        pool: Option<&rayon::ThreadPool>,
        palette: &mut NamedPalette,
        layers: &mut [Box<dyn SecondPassLayerExporter + '_>],
        cache: &mut Transforms,
    ) -> Result<()> {
        let margin = i32::from(plan.properties.is_some());
        store.load(&mut chunks.window, self.area(margin), Some(palette))?;
        // Displaced entities outside the lighting samples need only their destinations.
        for &(x, z) in &self.entities {
            if !chunks.window.chunks.contains_key(&(x, z)) {
                store.load(&mut chunks.window, [x, z, x, z], Some(palette))?;
            }
        }
        let placed = self.apply(d, plan, &mut chunks.window, palette, layers, cache)?;
        chunks.finish_job(store, self.bounds, margin, &self.entities, placed, pool)
    }
}

// Track the next free step of every chunk, including side connections and
// a full ring of light samples. A depends on B whenever their windows touch.
// Cap the union at the LRU capacity: all of these windows will stay pinned
// even when the cache started full. An oversized job or an outlying entity
// goes through the ordinary ordered path.
fn schedule(jobs: &[Placement]) -> Vec<Vec<&Placement>> {
    let mut steps = Vec::<Vec<_>>::new();
    let mut next = std::collections::HashMap::new();
    for job in jobs {
        let [x, z, u, v] = job.area(1);
        if i64::from(u - x + 1) * i64::from(v - z + 1) > fixups::CAPACITY as i64
            || !job.entities.is_empty()
        {
            break;
        }
        let keys = || (x..=u).flat_map(|i| (z..=v).map(move |j| (i, j)));
        let mut step = 0;
        for key in keys() {
            step = step.max(*next.entry(key).or_insert(0));
        }
        if next.len() > fixups::CAPACITY {
            break;
        }
        for key in keys() {
            next.insert(key, step + 1);
        }
        if step == steps.len() {
            steps.push(Vec::new());
        }
        steps[step].push(job);
    }
    steps
}

pub(super) struct Worker<'a> {
    palette: NamedPalette,
    layers: Vec<Box<dyn SecondPassLayerExporter + 'a>>,
    transforms: Transforms,
}

pub(super) fn apply_ready<'a>(
    jobs: &[Placement],
    d: &Dimension,
    plan: &parallel::Plan<'_>,
    chunks: &mut fixups::Cache,
    store: &mut store::Store,
    pool: &rayon::ThreadPool,
    palette: &mut NamedPalette,
    layers: &[Box<dyn SecondPassLayerExporter + 'a>],
    workers: &mut Vec<Worker<'a>>,
) -> Result<(usize, usize)> {
    let steps = schedule(jobs);
    let count = steps.iter().map(Vec::len).sum::<usize>();
    if count == 0 {
        return Ok((0, 0));
    }
    chunks.prepare(
        jobs[..count].iter().map(|job| job.area(1)),
        store,
        palette,
        pool,
    )?;
    let mut parallel = 0;
    for step in steps {
        for jobs in step.chunks(pool.current_num_threads()) {
            if jobs.len() > 1 {
                parallel += jobs.len();
            }
            let windows = jobs
                .iter()
                .map(|job| chunks.take(job.area(1)))
                .collect::<Vec<_>>();
            workers.resize_with(workers.len().max(jobs.len()), || Worker {
                palette: palette.clone(),
                layers: layers.to_vec(),
                transforms: Default::default(),
            });
            let base = palette.state_count();
            let results = pool.install(|| {
                workers
                    .par_iter_mut()
                    .zip(jobs)
                    .zip(windows)
                    .map(|((worker, job), mut window)| {
                        // Each worker starts with the same material IDs. Refresh only when
                        // another placement has created new states since its last use.
                        if worker.palette.state_count() != base {
                            worker.palette = palette.clone();
                            worker.transforms.clear();
                        }
                        job.apply(
                            d,
                            plan,
                            &mut window,
                            &mut worker.palette,
                            &mut worker.layers,
                            &mut worker.transforms,
                        )
                        .map(|placed| (placed, window))
                        .map_err(|e| e.to_string())
                    })
                    .collect::<Vec<_>>()
            });
            for ((result, worker), job) in results.into_iter().zip(workers.iter_mut()).zip(jobs) {
                let (placed, mut window) = result?;
                if worker.palette.state_count() > base {
                    let ids = (base..worker.palette.state_count())
                        .map(|i| palette.translate_from(&worker.palette, i as MaterialId))
                        .collect::<Result<Vec<_>>>()?;
                    if ids
                        .iter()
                        .enumerate()
                        .any(|(i, &id)| id as usize != i + base)
                    {
                        for id in window
                            .chunks
                            .values_mut()
                            .flat_map(|c| c.columns.iter_mut().flatten())
                        {
                            if *id as usize >= base {
                                *id = ids[*id as usize - base];
                            }
                        }
                        worker.palette = palette.clone();
                        worker.transforms.clear();
                    }
                }
                chunks.restore(window, job.bounds, placed);
            }
        }
    }
    Ok((count, parallel))
}
