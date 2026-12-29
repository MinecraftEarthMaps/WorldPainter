// SPDX-License-Identifier: GPL-3.0-or-later
//! Bo2LayerExporter.addFeatures and the Bo2ObjectTube weighted provider.
use super::{
    render::{Placement, Renderer},
    transform::Transform,
    Object,
};
use crate::{
    anvil::Result,
    chunk_factory::MaterialId,
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    random::Random,
    tile::{Layer, FLOOD_WITH_LAVA},
    world_io::World2,
};
use std::{collections::HashMap, sync::Arc};

pub struct Bo2LayerExporter {
    layer: Layer,
    priority: i32,
    index: Option<i32>,
    density: i32,
    grid: [i32; 2],
    displacement: i32,
    objects: Vec<Arc<Object>>,
    weights: Vec<i32>,
    total: i32,
    margin: i32,
    wet_leaves: bool,
    cache: HashMap<(MaterialId, Transform), MaterialId>,
    fixups: Vec<(usize, Placement, i64)>,
}

impl Bo2LayerExporter {
    pub fn load(
        world: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        let s = &world.stream;
        let mut layers: Vec<_> = world
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h) == Some("org.pepsoft.worldpainter.layers.Bo2Layer")
                    && s.exports_custom_layer(h)
                    && d.has_layer(l)
            })
            .collect();
        layers.sort_by_key(|&(_, h)| {
            let palette = s.string_field(h, "palette");
            (palette.is_none(), palette, s.string_field(h, "name"))
        });
        let mut result: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
        for (layer, h) in layers {
            result.push(Box::new(Self::read(world, layer, h, p)?));
        }
        Ok(result)
    }
    pub(crate) fn read(
        world: &World2,
        layer: Layer,
        h: crate::object_stream::Handle,
        p: &mut NamedPalette,
    ) -> Result<Self> {
        let s = &world.stream;
        let platform = s.string_field(s.reference(world.source, "platform"), "id");
        let wet_leaves = platform != Some("org.pepsoft.anvil.1.18");
        let provider = s.reference(h, "objectProvider");
        let tube =
            s.class_name(provider) == Some("org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube");
        let handles = if tube {
            s.list(s.reference(provider, "objects"))?
        } else {
            vec![provider]
        };
        let density = match s.int(h, "density", 20) {
            0 => 20,
            n => n,
        }
        .checked_mul(64)
        .ok_or("object density overflow")?;
        let grid = match s.int(h, "gridX", 1) {
            0 => [1, 1],
            gx => [gx, s.int(h, "gridY", 1)],
        };
        let displacement = s.int(h, "randomDisplacement", 0);
        if density <= 0 || grid.iter().any(|&v| v <= 0) || displacement < 0 {
            return Err("invalid object grid or density".into());
        }
        let mut total = 0i32;
        let mut objects = Vec::new();
        let mut weights = Vec::new();
        let mut radius = 0i64;
        for item in handles {
            let object = Object::load(s, item, p)?;
            let freq = if tube {
                object.attr("frequency", 100)
            } else {
                1
            };
            if freq < 0 {
                return Err("negative custom object frequency".into());
            }
            total = total
                .checked_add(freq)
                .ok_or("custom object weight overflow")?;
            for axis in 0..2 {
                let start = i64::from(object.offset[axis]);
                let end = start + i64::from(object.size[axis]) - 1;
                radius = radius.max(start.abs()).max(end.abs());
            }
            objects.push(Arc::new(object));
            weights.push(total);
        }
        if total <= 0 {
            return Err("empty custom object provider".into());
        }
        let margin = ((radius * 2 + i64::from(displacement) + 16) / 16).try_into()?;
        let index = s.number(s.reference(h, "index"), "value").map(|v| v as i32);
        Ok(Self {
            layer,
            priority: s.int(h, "priority", 50),
            index,
            density,
            grid,
            displacement,
            objects,
            weights,
            total,
            margin,
            wet_leaves,
            cache: HashMap::new(),
            fixups: Vec::new(),
        })
    }
    pub(crate) fn incidental(
        &mut self,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
        [x, y, z]: [i32; 3],
        intensity: i32,
        seed: i64,
    ) -> Result<()> {
        let mut rng = Random::new(seed);
        if rng.bounded(self.density / 64 * 20) > intensity * intensity / 225 {
            return Ok(());
        }
        let choice = Random::new(seed.wrapping_add(1)).bounded(self.total);
        let index = self.weights.partition_point(|&n| n < choice);
        let o = &self.objects[index];
        let mut height = if o.attr("heightMode", 1) == 1 { z } else { 0 };
        height = height.wrapping_add(o.attr("verticalOffset", 0));
        let variation = o.attr("yVariation", 0);
        if variation > 0 {
            let n = variation.checked_add(1).ok_or("invalid object variation")?;
            height = height.wrapping_add(rng.bounded(n) - n / 2);
        }
        let (min, max) = d.build_limits();
        if !(min..max).contains(&height) {
            return Ok(());
        }
        let mut w = Renderer {
            d,
            region: r,
            p,
            cache: &mut self.cache,
            wet_leaves: self.wet_leaves,
        };
        let current = w.p.name(w.id([x, y, height]));
        let soft = w.p.properties(w.id([x, y, height - 1])).very_insubstantial;
        if !(o.flag("spawnInLava", false) && current == "lava"
            || o.flag("spawnInWater", false) && current == "water"
            || o.flag("spawnOnLand", true) && !soft
            || !o.flag("needsFoundation", true) && soft)
        {
            return Ok(());
        }
        let place = Placement {
            anchor: [x, y, height],
            floating: false,
            transform: Transform::pick(o, &mut rng),
        };
        if w.room(o, place) {
            if Renderer::fits_single_region(o, place) {
                w.render(o, place, &mut rng)?;
            } else {
                self.fixups.push((index, place, seed));
            }
        }
        Ok(())
    }
    fn placement(w: &Renderer, o: &Object, x: i32, y: i32, rng: &mut Random) -> Option<Placement> {
        let ground = w.d.int_height_at(x, y)?;
        let water = w.d.water_at(x, y)?;
        let relative = o.attr("heightMode", 1) == 1;
        let variation = o.attr("yVariation", 0);
        let bias = if variation > 0 {
            let n = variation.checked_add(1)?;
            rng.bounded(n) - n / 2
        } else {
            0
        };
        let mut z = (if relative { ground.checked_add(1)? } else { 0 })
            .checked_add(o.attr("verticalOffset", 0))?
            .checked_add(bias)?;
        let (min, max) = w.d.build_limits();
        if !(min..max).contains(&z) {
            return None;
        }
        let flooded = (relative || z > ground) && water >= z;
        let floating = if flooded {
            let lava = w.d.value(FLOOD_WITH_LAVA, x, y) != 0;
            let under = o.flag(if lava { "spawnInLava" } else { "spawnInWater" }, false);
            let on = o.flag(if lava { "spawnOnLava" } else { "spawnOnWater" }, false);
            match (under, on) {
                (true, true) => rng.next(1) == 0,
                (false, false) => return None,
                _ => on,
            }
        } else {
            let soft = z == min || w.p.properties(w.id([x, y, z - 1])).very_insubstantial;
            if if soft {
                o.flag("needsFoundation", true)
            } else {
                !o.flag("spawnOnLand", true)
            } {
                return None;
            }
            false
        };
        let transform = Transform::pick(o, rng);
        if floating {
            z = water.checked_add(1)?;
        }
        let anchor = [x, y, z];
        transform.block([0; 3], o.offset, anchor)?;
        transform.block(o.size.map(|v| v - 1), o.offset, anchor)?;
        Some(Placement {
            anchor,
            floating,
            transform,
        })
    }
}
impl SecondPassLayerExporter for Bo2LayerExporter {
    fn priority(&self) -> i32 {
        self.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.index
    }
    fn margin(&self) -> i32 {
        self.margin
    }
    fn supports(&self, s: Stage) -> bool {
        s == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        region: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let coords: Vec<_> = region.chunks.keys().copied().collect();
        let mut w = Renderer {
            region,
            d,
            p,
            wet_leaves: self.wet_leaves,
            cache: &mut self.cache,
        };
        for (cx, cy) in coords {
            let Some(tile) = d.tile(cx >> 3, cy >> 3) else {
                continue;
            };
            if !tile.layers().any(|l| l == self.layer) {
                continue;
            }
            let seed = d.seed().wrapping_add(cx as i64 * 65537 + cy as i64 * 4099);
            let mut rng = Random::new(seed);
            let mut provider = Random::new(seed);
            for dx in 0..16 {
                for dy in 0..16 {
                    let (xx, yy) = (cx * 16 + dx, cy * 16 + dy);
                    if xx % self.grid[0] != 0 || yy % self.grid[1] != 0 {
                        continue;
                    }
                    let strength = d.value(self.layer, xx, yy) as i32;
                    if strength == 0 || rng.bounded(self.density) > strength * strength {
                        continue;
                    }
                    let (x, y) = if self.displacement > 0 {
                        let angle = rng.fraction() * std::f64::consts::TAU;
                        let dist = rng.fraction() * self.displacement as f64;
                        let x = (xx as f64 + angle.sin() * dist + 0.5).floor() as i32;
                        let y = (yy as f64 + angle.cos() * dist + 0.5).floor() as i32;
                        if d.value(self.layer, x, y) == 0 {
                            continue;
                        }
                        (x, y)
                    } else {
                        (xx, yy)
                    };
                    // TreeMap.tailMap includes an exact match on a cumulative weight.
                    let choice = provider.bounded(self.total);
                    let index = self.weights.partition_point(|&n| n < choice);
                    let o = &self.objects[index];
                    let Some(place) = Self::placement(&w, o, x, y, &mut rng) else {
                        continue;
                    };
                    if !w.room(o, place) {
                        continue;
                    }
                    let block_seed = seed.wrapping_add(xx as i64 * 65537 + yy as i64);
                    if Renderer::fits_single_region(o, place) {
                        w.render(o, place, &mut Random::new(block_seed))?;
                    } else {
                        self.fixups.push((index, place, block_seed));
                    }
                }
            }
        }
        Ok(())
    }
    fn defers_objects(&self) -> bool {
        true
    }
    fn take_objects(&mut self, out: &mut Vec<ObjectFixup>) {
        out.extend(self.fixups.drain(..).map(|(i, place, seed)| ObjectFixup {
            object: self.objects[i].clone(),
            place,
            seed,
            wet_leaves: self.wet_leaves,
        }));
    }
    fn discard_fixups(&mut self) {
        self.fixups.clear();
    }
    fn finish(&mut self, d: &Dimension, region: &mut Region, p: &mut NamedPalette) -> Result<()> {
        let mut jobs = vec![];
        self.take_objects(&mut jobs);
        for job in jobs {
            job.apply(d, region, p, &mut self.cache)?;
        }
        Ok(())
    }
}

/// WPObjectFixup keeps the chosen object and transform across region passes.
pub struct ObjectFixup {
    object: Arc<Object>,
    place: Placement,
    seed: i64,
    wet_leaves: bool,
}
impl ObjectFixup {
    pub(crate) fn bounds(&self) -> Result<([i32; 3], [i32; 3])> {
        let corner = |v| {
            self.place
                .transform
                .block(v, self.object.offset, self.place.anchor)
                .ok_or("invalid object bounds")
        };
        let a = corner([0; 3])?;
        let b = corner(self.object.size.map(|n| n - 1))?;
        Ok((
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        ))
    }
    pub(crate) fn apply(
        &self,
        d: &Dimension,
        region: &mut Region,
        p: &mut NamedPalette,
        cache: &mut HashMap<(MaterialId, Transform), MaterialId>,
    ) -> Result<bool> {
        let mut w = Renderer {
            d,
            region,
            p,
            cache,
            wet_leaves: self.wet_leaves,
        };
        if !w.room(&self.object, self.place) {
            return Ok(false);
        }
        let (lo, hi) = self.bounds()?;
        w.render(&self.object, self.place, &mut Random::new(self.seed))?;
        w.region.object_fixups.push((
            [self.place.anchor[0], self.place.anchor[1]],
            [lo[0], lo[1], hi[0], hi[1]],
        ));
        Ok(true)
    }
}
