// SPDX-License-Identifier: GPL-3.0-or-later
//! CavesExporter. Start tunnels on neighbouring tiles and clip each sphere to the region.
use super::*;
use crate::{random::Random, tile::CAVES};

#[derive(Clone)]
pub(super) struct Tunnels {
    bottom: i32,
    top: i32,
    everywhere: u8,
    breaking: bool,
    lava: bool,
    water: i32,
    decorations: decoration::Decorations,
    reuse_excavation: bool,
    // BitSet.stream() visits in increasing Z, then Y, then X.
    excavated: Excavation,
}

impl Tunnels {
    pub fn load(
        s: &Stream,
        settings: &[(Handle, Handle)],
        d: &Dimension,
        modern: bool,
        scope: crate::world_export::LayerScope,
    ) -> Result<Option<Self>> {
        let h = settings
            .iter()
            .find(|(k, _)| s.class_name(*k) == Some("org.pepsoft.worldpainter.layers.Caves"))
            .map(|&(_, v)| v)
            .unwrap_or_default();
        let everywhere = s.int(h, "cavesEverywhereLevel", 0).clamp(0, 15) as u8;
        if everywhere == 0 && !d.has_layer(CAVES) {
            return Ok(None);
        }
        let (min, max) = d.build_limits();
        Ok(Some(Self {
            bottom: s
                .int(h, "minimumLevel", i32::MIN)
                .max(min + i32::from(!d.bottomless)),
            top: s.int(h, "maximumLevel", i32::MAX).min(max - 1),
            everywhere,
            breaking: s.int(h, "surfaceBreaking", 1) != 0,
            lava: s.int(h, "floodWithLava", 0) != 0,
            water: s.int(h, "waterLevel", i32::MIN),
            // Unlike CavernsSettings and ChasmsSettings, CavesSettings
            // does not migrate a saved null decorationSettings to mushrooms.
            decorations: if h != Handle::default()
                && s.reference(h, "decorationSettings") == Handle::default()
            {
                Default::default()
            } else {
                decoration::Decorations::load(s, h, d.seed(), modern)?
            },
            reuse_excavation: scope == crate::world_export::LayerScope::Main,
            excavated: Excavation::default(),
        }))
    }
}
/// The BitSet belongs to the exporter, not the world. Java stores the
/// linear index relative to the carving rectangle, and decodes it using
/// the rectangle passed to addFeatures.
#[derive(Default, Clone)]
pub struct Excavation {
    // Allocate a 4096-bit page only when at least one block in it is dug.
    // An isolated tunnel high above minHeight need not allocate every plane.
    pages: Vec<Option<Box<[u64; 64]>>>,
}
impl Excavation {
    fn contains(&self, index: i32) -> bool {
        let bit = index as usize;
        self.pages
            .get(bit >> 12)
            .and_then(Option::as_ref)
            .is_some_and(|page| page[(bit >> 6) & 63] & (1u64 << (bit & 63)) != 0)
    }
    fn insert(&mut self, index: i32) {
        let bit = index as usize;
        let n = bit >> 12;
        if n >= self.pages.len() {
            self.pages.resize_with(n + 1, || None)
        }
        let page = self.pages[n].get_or_insert_with(|| Box::new([0; 64]));
        page[(bit >> 6) & 63] |= 1u64 << (bit & 63);
    }
    fn indices(&self) -> impl Iterator<Item = i32> + '_ {
        self.pages
            .iter()
            .enumerate()
            .filter_map(|(n, page)| Some((n, page.as_ref()?)))
            .flat_map(|(n, page)| {
                page.iter().enumerate().flat_map(move |(i, &word)| {
                    let base = (n * 4096 + i * 64) as i32;
                    let mut bits = word;
                    std::iter::from_fn(move || {
                        if bits == 0 {
                            return None;
                        }
                        let offset = bits.trailing_zeros();
                        bits &= bits - 1;
                        Some(base + offset as i32)
                    })
                })
            })
    }
}

pub trait TunnelWorld: CaveWorld {
    fn present(&self, cx: i32, cy: i32) -> Result<bool>;
    fn painted(&self, x: i32, y: i32) -> Result<bool>;
}
impl TunnelWorld for world::Native<'_> {
    fn present(&self, cx: i32, cy: i32) -> Result<bool> {
        Ok(self.1.chunks.contains_key(&(cx, cy)))
    }
    fn painted(&self, x: i32, y: i32) -> Result<bool> {
        Ok(self.0.value(CAVES, x, y) > 0)
    }
}

pub struct TunnelPass<'a> {
    pub area: [i32; 4],
    pub exported: [i32; 4],
    pub seed: i64,
    pub bottom: i32,
    pub top: i32,
    pub everywhere: i32,
    pub breaking: bool,
    pub lava: bool,
    pub water: i32,
    pub decorations: &'a Decorations,
    pub excavated: &'a mut Excavation,
}
impl TunnelPass<'_> {
    /// ceil(MAX_CAVE_LENGTH + maxRadius). Whole intersecting tiles seed
    /// tunnels, including those whose starting points are outside the export.
    pub fn spawn_bounds(&self) -> ([i32; 2], [i32; 2]) {
        let [x, y, width, height] = self.exported;
        (
            [x.saturating_sub(132) >> 7, y.saturating_sub(132) >> 7],
            [
                x.saturating_add(width).saturating_add(131) >> 7,
                y.saturating_add(height).saturating_add(131) >> 7,
            ],
        )
    }
    fn ceiling(&self, w: &impl TunnelWorld, x: i32, y: i32, h: i32) -> Result<i32> {
        Ok(if self.breaking {
            h
        } else {
            h.wrapping_sub(w.depth(x, y, h)?)
        })
    }
    pub fn spawn_tile(
        &mut self,
        w: &mut impl TunnelWorld,
        p: &mut NamedPalette,
        [tx, ty]: [i32; 2],
        value: impl Fn(i32, i32) -> Result<i32>,
        height: impl Fn(i32, i32) -> Result<i32>,
    ) -> Result<()> {
        for u in 0..128 {
            for v in 0..128 {
                let strength = value(u, v)?.max(self.everywhere);
                if strength <= 0 {
                    continue;
                }
                let (x, y) = ((tx << 7) | u, (ty << 7) | v);
                let max = self.top.min(self.ceiling(w, x, y, height(u, v)?)?);
                let mut rng = Random::new(self.seed.wrapping_add(x as i64 * 65537 + y as i64));
                let mut cached = None;
                for z in self.bottom..=max {
                    if strength > rng.bounded(131072) {
                        let len = ((gaussian(&mut rng, &mut cached) + 2.) * (128. / 3.) + 0.5)
                            .floor()
                            .clamp(0., 128.) as i32;
                        self.tunnel(w, p, Random::new(rng.next_long()), [x, y, z], len)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn index(&self, min: i32, x: i32, y: i32, z: i32) -> Result<i32> {
        let [left, top, width, height] = self.area;
        let index = x
            .wrapping_sub(left)
            .wrapping_add(y.wrapping_sub(top).wrapping_mul(width))
            .wrapping_add(z.wrapping_sub(min).wrapping_mul(width).wrapping_mul(height));
        if index < 0 {
            return Err(format!("negative cave block index {index}").into());
        }
        Ok(index)
    }
    pub fn decorate(&self, w: &mut impl TunnelWorld, p: &mut NamedPalette) -> Result<()> {
        let [ox, oy, ..] = self.exported;
        let [x, y, width, height] = self.area;
        let plane = width.wrapping_mul(height);
        if plane == 0 && !self.excavated.pages.is_empty() {
            return Err("empty cave decoration area".into());
        }
        let min = w.limits().0;
        let seed = self.seed.wrapping_add(ox as i64) & (65537 + oy as i64);
        let mut rng = Random::new(seed);
        for i in self.excavated.indices() {
            let pos = [
                x.wrapping_add(i % width),
                y.wrapping_add((i / width) % height),
                min.wrapping_add(i / plane),
            ];
            self.decorations.decorate_at(w, p, &mut rng, pos)?;
        }
        Ok(())
    }
    fn tunnel(
        &mut self,
        w: &mut impl TunnelWorld,
        p: &mut NamedPalette,
        mut rng: Random,
        start: [i32; 3],
        len: i32,
    ) -> Result<()> {
        let mut pos = start.map(|a| a as f64 + rng.fraction() - 0.5);
        let mut dir = direction(&mut rng);
        let (mut length, mut radius, mut delta) = (0f32, 2.375f32, 0f32);
        let [ox, oy, ew, eh] = self.exported;
        let [ax, ay, aw, ah] = self.area;
        let min = w.limits().0;
        // Segment seed is consumed even when roughWalls is false.
        let _segment_seed = rng.next_long();
        while length < len as f32 {
            if self.everywhere == 0 && !w.painted(pos[0] as i32, pos[1] as i32)? {
                return Ok(());
            }
            let rad = radius as f64;
            if pos[0] + rad >= ox as f64
                && pos[0] - rad <= ox.wrapping_add(ew) as f64
                && pos[1] + rad >= oy as f64
                && pos[1] - rad <= oy.wrapping_add(eh) as f64
            {
                crate::geometry::absolute_sphere(
                    pos,
                    radius,
                    |[x, y, z], distance| -> Result<()> {
                        if !w.present(x >> 4, y >> 4)? || z < self.bottom {
                            return Ok(());
                        }
                        let Some(h) = w.terrain(x, y)? else {
                            return Ok(());
                        };
                        let max = self.ceiling(w, x, y, h)?;
                        if z > max
                            || x < ax
                            || y < ay
                            || x >= ax.wrapping_add(aw)
                            || y >= ay.wrapping_add(ah)
                            || self.excavated.contains(self.index(min, x, y, z)?)
                        {
                            return Ok(());
                        }
                        let edge = rad - distance as f64;
                        if edge <= 1.
                            && w.block(x, y, z, p)?.is_some_and(|id| {
                                matches!(p.name(id), "granite" | "diorite" | "andesite")
                            })
                        {
                            return Ok(());
                        }
                        self.dig(w, p, x, y, z)?;
                        if edge <= 2. {
                            for (a, b) in [(x - 1, y), (x, y - 1), (x + 1, y), (x, y + 1)] {
                                self.floating(w, p, a, b, z, max)?;
                            }
                            if z > 1 {
                                self.floating(w, p, x, y, z - 1, max)?;
                            }
                            if z < max {
                                self.floating(w, p, x, y, z + 1, max)?;
                            }
                        }
                        Ok(())
                    },
                )?;
            }
            length = (length as f64 + norm(dir)) as f32;
            let turn = direction(&mut rng);
            let scale = rng.fraction() / 2.;
            for i in 0..3 {
                pos[i] += dir[i];
                dir[i] += turn[i] * scale;
            }
            let inverse = 1. / norm(dir);
            dir = dir.map(|a| a * inverse);
            radius = (radius + delta).clamp(1.5, 3.25);
            delta = (delta as f64 + (rng.fraction() * 2. * 0.2f32 as f64 - 0.2f32 as f64)) as f32;
        }
        Ok(())
    }
    fn dig(
        &mut self,
        w: &mut impl TunnelWorld,
        p: &mut NamedPalette,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<()> {
        let id = if z > self.water {
            p.materials().air
        } else if !p.numbered() {
            if self.lava {
                p.materials().lava
            } else {
                p.materials().water
            }
        } else {
            p.legacy_material(if self.lava { 11 } else { 9 }, 0)?
        };
        w.set(x, y, z, id, p)?;
        if self.decorations.active() {
            self.excavated.insert(self.index(w.limits().0, x, y, z)?);
        }
        Ok(())
    }
    fn floating(
        &mut self,
        w: &mut impl TunnelWorld,
        p: &mut NamedPalette,
        x: i32,
        y: i32,
        z: i32,
        max: i32,
    ) -> Result<()> {
        if !w.present(x >> 4, y >> 4)? {
            return Ok(());
        }
        let Some(id) = w.block(x, y, z, p)? else {
            return Ok(());
        };
        let name = p.name(id);
        if matches!(name, "air" | "water" | "lava") || p.properties(id).leaf {
            return Ok(());
        }
        let loose = matches!(
            name,
            "grass_block"
                | "dirt"
                | "podzol"
                | "farmland"
                | "grass_path"
                | "dirt_path"
                | "sand"
                | "red_sand"
                | "gravel"
        );
        let mut solid =
            |a, b, c| -> Result<bool> { Ok(w.block(a, b, c, p)?.is_some_and(|i| p.solid(i))) };
        if !loose
            && (solid(x - 1, y, z)?
                || solid(x, y - 1, z)?
                || solid(x + 1, y, z)?
                || solid(x, y + 1, z)?)
        {
            return Ok(());
        }
        if z > self.bottom && !solid(x, y, z - 1)? && z <= max && !solid(x, y, z + 1)? {
            self.dig(w, p, x, y, z)?;
        }
        Ok(())
    }
}
impl SecondPassLayerExporter for Tunnels {
    fn timing_layer(&self) -> Option<crate::tile::Layer> {
        Some(CAVES)
    }
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        (self.everywhere == 0).then_some(CAVES)
    }
    fn priority(&self) -> i32 {
        23
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::Carve || (self.reuse_excavation && self.decorations.active())
    }
    fn render(
        &mut self,
        stage: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let (ox, oy) = (r.coords.0 * 512, r.coords.1 * 512);
        let mut w = world::Native(d, r);
        let mut pass = TunnelPass {
            area: [ox - 16, oy - 16, 544, 544],
            exported: [ox, oy, 512, 512],
            seed: d.seed(),
            bottom: self.bottom,
            top: self.top,
            everywhere: self.everywhere.into(),
            breaking: self.breaking,
            lava: self.lava,
            water: self.water,
            decorations: &self.decorations,
            excavated: &mut self.excavated,
        };
        if stage == Stage::Carve {
            pass.excavated.pages.clear();
            let (lo, hi) = pass.spawn_bounds();
            for t in d.tiles_in(lo, hi) {
                let read = t.layer_reader(CAVES);
                if self.everywhere == 0 && read.is_none() {
                    continue;
                }
                pass.spawn_tile(
                    &mut w,
                    p,
                    [t.x, t.y],
                    |u, v| Ok(read.as_ref().map_or(0, |f| f(u as usize, v as usize)) as i32),
                    |u, v| Ok(t.int_height(u as usize, v as usize)),
                )?;
            }
            // Floor exporters are recreated between the two stages.
            if !self.reuse_excavation {
                pass.excavated.pages.clear()
            }
        } else {
            pass.decorate(&mut w, p)?;
            pass.excavated.pages.clear();
        }
        Ok(())
    }
}
fn gaussian(r: &mut Random, cached: &mut Option<f64>) -> f64 {
    if let Some(v) = cached.take() {
        return v;
    }
    loop {
        let a = 2. * r.fraction() - 1.;
        let b = 2. * r.fraction() - 1.;
        let s = a * a + b * b;
        if s < 1. && s != 0. {
            let scale = (-2. * s.ln() / s).sqrt();
            *cached = Some(b * scale);
            return a * scale;
        }
    }
}
fn direction(r: &mut Random) -> [f64; 3] {
    loop {
        let a = 2. * r.fraction() - 1.;
        let b = 2. * r.fraction() - 1.;
        if a * a + b * b < 1. {
            let scale = (1. - a * a - b * b).sqrt();
            return [2. * a * scale, 2. * b * scale, 1. - 2. * (a * a + b * b)];
        }
    }
}
fn norm([x, y, z]: [f64; 3]) -> f64 {
    (x * x + y * y + z * z).sqrt()
}
