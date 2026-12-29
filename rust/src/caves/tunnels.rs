// SPDX-License-Identifier: GPL-3.0-or-later
//! CavesExporter. Start tunnels on neighbouring tiles and clip each sphere to the region.
use super::*;
use crate::{random::Random, tile::CAVES};
use std::collections::BTreeSet;

pub(super) struct Tunnels {
    bottom: i32,
    top: i32,
    everywhere: u8,
    breaking: bool,
    lava: bool,
    water: i32,
    decorations: decoration::Decorations,
    // BitSet.stream() visits in increasing Z, then Y, then X.
    excavated: BTreeSet<(i32, i32, i32)>,
}

impl Tunnels {
    pub fn load(s: &Stream, settings: &[(Handle, Handle)], d: &Dimension) -> Result<Option<Self>> {
        let h = settings
            .iter()
            .find(|(k, _)| s.class_name(*k) == Some("org.pepsoft.worldpainter.layers.Caves"))
            .map(|&(_, v)| v)
            .unwrap_or_default();
        let everywhere = s.int(h, "cavesEverywhereLevel", 0).clamp(0, 15) as u8;
        if everywhere == 0 && !d.tiles().any(|t| t.layers().any(|l| l == CAVES)) {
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
            decorations: decoration::Decorations::load(s, h, d.seed())?,
            excavated: BTreeSet::new(),
        }))
    }
    fn ceiling(&self, d: &Dimension, x: i32, y: i32, h: i32) -> i32 {
        if self.breaking {
            h
        } else {
            h - d.top_layer.depth(x, y, h)
        }
    }
    fn carve(&mut self, d: &Dimension, r: &mut Region, p: &NamedPalette) {
        self.excavated.clear();
        let (ox, oy) = (r.coords.0 * 512, r.coords.1 * 512);
        // ceil(MAX_CAVE_LENGTH + maxRadius) = 132. Visit whole intersecting tiles.
        for t in d.tiles_in(
            [(ox - 132) >> 7, (oy - 132) >> 7],
            [(ox + 511 + 132) >> 7, (oy + 511 + 132) >> 7],
        ) {
            if self.everywhere == 0 && !t.layers().any(|l| l == CAVES) {
                continue;
            }
            for u in 0..128 {
                for v in 0..128 {
                    let strength = t.value(CAVES, u, v).max(self.everywhere);
                    if strength == 0 {
                        continue;
                    }
                    let (x, y) = (t.x * 128 + u as i32, t.y * 128 + v as i32);
                    let max = self.top.min(self.ceiling(d, x, y, t.int_height(u, v)));
                    let mut rng = Random::new(d.seed().wrapping_add(x as i64 * 65537 + y as i64));
                    let mut cached = None;
                    for z in self.bottom..=max {
                        if strength as i32 > rng.bounded(131072) {
                            let len = ((gaussian(&mut rng, &mut cached) + 2.) * (128. / 3.) + 0.5)
                                .floor()
                                .clamp(0., 128.) as i32;
                            let child = Random::new(next_long(&mut rng));
                            self.tunnel(d, r, p, child, [x, y, z], len);
                        }
                    }
                }
            }
        }
    }
    fn tunnel(
        &mut self,
        d: &Dimension,
        r: &mut Region,
        p: &NamedPalette,
        mut rng: Random,
        start: [i32; 3],
        len: i32,
    ) {
        let mut pos = start.map(|a| a as f64 + rng.fraction() - 0.5);
        let mut dir = direction(&mut rng);
        let (mut length, mut radius, mut delta) = (0f32, 2.375f32, 0f32);
        let (ox, oy) = (r.coords.0 as f64 * 512., r.coords.1 as f64 * 512.);
        // The Java segment seed is consumed even though roughWalls is false.
        let _segment_seed = next_long(&mut rng);
        while length < len as f32 {
            if self.everywhere == 0 && d.value(CAVES, pos[0] as i32, pos[1] as i32) == 0 {
                return;
            }
            let rad = radius as f64;
            if pos[0] + rad >= ox
                && pos[0] - rad <= ox + 512.
                && pos[1] + rad >= oy
                && pos[1] - rad <= oy + 512.
            {
                sphere(pos, radius, |[x, y, z], distance| {
                    if z < self.bottom
                        || x < ox as i32 - 16
                        || y < oy as i32 - 16
                        || x >= ox as i32 + 528
                        || y >= oy as i32 + 528
                    {
                        return;
                    }
                    let Some(id) = r.block(x, y, z) else { return };
                    let Some(h) = d.int_height_at(x, y) else {
                        return;
                    };
                    let max = self.ceiling(d, x, y, h);
                    if z > max || self.excavated.contains(&(z, y, x)) {
                        return;
                    }
                    let edge = rad - distance as f64;
                    if edge <= 1. && matches!(p.name(id), "granite" | "diorite" | "andesite") {
                        return;
                    }
                    self.dig(r, p, x, y, z);
                    if edge <= 2. {
                        for (a, b) in [(x - 1, y), (x, y - 1), (x + 1, y), (x, y + 1)] {
                            self.floating(r, p, a, b, z, max);
                        }
                        if z > 1 {
                            self.floating(r, p, x, y, z - 1, max);
                        }
                        if z < max {
                            self.floating(r, p, x, y, z + 1, max);
                        }
                    }
                });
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
    }
    fn dig(&mut self, r: &mut Region, p: &NamedPalette, x: i32, y: i32, z: i32) {
        let ids = p.materials();
        r.set_block(
            x,
            y,
            z,
            if z > self.water {
                ids.air
            } else if self.lava {
                ids.lava
            } else {
                ids.water
            },
        );
        if self.decorations.active() {
            self.excavated.insert((z, y, x));
        }
    }
    fn floating(&mut self, r: &mut Region, p: &NamedPalette, x: i32, y: i32, z: i32, max: i32) {
        if z <= self.bottom || z > max {
            return;
        }
        let Some(id) = r.block(x, y, z) else { return };
        let name = p.name(id);
        if matches!(name, "air" | "water" | "lava") || p.properties(id).leaf {
            return;
        }
        let solid = |a, b, c| r.block(a, b, c).is_some_and(|i| p.solid(i));
        if solid(x, y, z - 1) || solid(x, y, z + 1) {
            return;
        }
        if matches!(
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
        ) || !(solid(x - 1, y, z)
            || solid(x, y - 1, z)
            || solid(x + 1, y, z)
            || solid(x, y + 1, z))
        {
            self.dig(r, p, x, y, z);
        }
    }
}
impl SecondPassLayerExporter for Tunnels {
    fn priority(&self) -> i32 {
        23
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::Carve || self.decorations.active()
    }
    fn render(
        &mut self,
        stage: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        if stage == Stage::Carve {
            self.carve(d, r, p);
        } else {
            let seed =
                d.seed().wrapping_add(r.coords.0 as i64 * 512) & (65537 + r.coords.1 as i64 * 512);
            let mut rng = Random::new(seed);
            for (z, y, x) in std::mem::take(&mut self.excavated) {
                self.decorations.decorate(d, r, p, &mut rng, [x, y, z])?;
            }
        }
        Ok(())
    }
}
fn next_long(r: &mut Random) -> i64 {
    ((r.next(32) as i64) << 32).wrapping_add(r.next(32) as i32 as i64)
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

// GeometryUtil.visitFilledAbsoluteSphere, visitFilledSphere and visitFilledCircle.
// Preserve repeated visits and signed traversal order for floating-block cleanup.
fn sphere(pos: [f64; 3], radius: f32, mut visit: impl FnMut([i32; 3], f32)) {
    let center = pos.map(|v| (v + 0.5).floor() as i32);
    let size = radius.ceil() as i32 + 1;
    for dz in 0..=size {
        let width = (((size * size - dz * dz) as f64).sqrt() + 0.5).floor() as i32;
        for offset in [dz, -dz].into_iter().take(if dz == 0 { 1 } else { 2 }) {
            let mut point = |dx: i32, dy: i32| {
                let [x, y, z] = [center[0] + dx, center[1] + dy, center[2] + offset];
                let distance =
                    norm([pos[0] - x as f64, pos[1] - y as f64, pos[2] - z as f64]) as f32;
                if distance <= radius {
                    visit([x, y, z], distance);
                }
            };
            let (mut dx, mut dy, mut error) = (width, 0, 1 - width);
            while dx >= dy {
                for (w, h) in [(dx, dy), (dy, dx)]
                    .into_iter()
                    .take(if dx == 0 { 1 } else { 2 })
                {
                    point(0, -h);
                    if h > 0 {
                        point(0, h);
                    }
                    for i in 1..=w {
                        point(-i, -h);
                        point(-i, h);
                        point(i, -h);
                        point(i, h);
                    }
                }
                dy += 1;
                if error < 0 {
                    error += 2 * dy + 1;
                } else {
                    dx -= 1;
                    error += 2 * (dy - dx + 1);
                }
            }
        }
    }
}
