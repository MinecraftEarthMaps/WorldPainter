// SPDX-License-Identifier: GPL-3.0-or-later
//! VoidExporter, CliffCarverExporter and AnnotationsExporter.
use std::result::Result as ResultOf;
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, Sample, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::Handle,
    perlin::PerlinNoise,
    tile::{Layer, ANNOTATIONS, VOID},
    world_io::World2,
};
#[derive(Clone)]
pub struct VoidEdge {
    inverted: bool,
    noise: PerlinNoise,
}
#[derive(Clone)]
struct Cliff {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
}
#[derive(Clone)]
struct Annotations;

pub(crate) fn load(
    w: &World2,
    h: Handle,
    d: &Dimension,
    scope: crate::world_export::LayerScope,
) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
    let mut out: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
    let s = &w.stream;
    let present = |layer| d.has_layer(layer);
    if present(VOID) {
        out.push(Box::new(VoidEdge::new(d.seed(), d.inverted)));
    }
    if present(ANNOTATIONS)
        && s.entries(s.reference(h, "layerSettings"))?
            .iter()
            .any(|&(key, v)| {
                s.class_name(key) == Some("org.pepsoft.worldpainter.layers.Annotations")
                    && s.int(v, "export", 0) != 0
            })
    {
        out.push(Box::new(Annotations));
    }
    let mut cliffs = w
        .layers
        .values()
        .copied()
        .filter(|&(l, k)| {
            s.class_name(k) == Some("org.pepsoft.worldpainter.layers.CliffCarver")
                && scope.includes_custom(s, k)
                && present(l)
        })
        .collect::<Vec<_>>();
    cliffs.sort_by_key(|&(layer, _)| layer);
    for (layer, k) in cliffs {
        out.push(Box::new(Cliff {
            layer,
            order: crate::layer_order::LayerOrder::load(s, k, 24),
        }));
    }
    Ok(out)
}

pub(crate) fn columns(r: &Region) -> impl Iterator<Item = (i32, i32)> + use<> {
    let (x0, y0) = (r.coords.0 * 512 - 16, r.coords.1 * 512 - 16);
    (x0..x0 + 544).flat_map(move |x| (y0..y0 + 544).map(move |y| (x, y)))
}

impl SecondPassLayerExporter for VoidEdge {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(VOID)
    }
    fn priority(&self) -> i32 {
        0
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::Carve
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let water = [p.legacy_material(9, 1)?, p.legacy_material(9, 9)?];
        let lava = [p.legacy_material(11, 2)?, p.legacy_material(11, 10)?];
        let mut world = NativeVoidWorld {
            d,
            r,
            p,
            water,
            lava,
        };
        for (x, y) in columns(world.r) {
            if d.value(VOID, x, y) != 0 && d.distance_to_edge(VOID, x, y, 2.) < 2. {
                let Ok(()) = self.process_edge(&mut world, x, y);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fluid {
    Water,
    Lava,
}
pub trait VoidWorld {
    type Error;
    fn minimum(&self) -> i32;
    fn is_void(&self, x: i32, y: i32) -> ResultOf<bool, Self::Error>;
    fn height(&self, x: i32, y: i32) -> ResultOf<f32, Self::Error>;
    fn highest(&self, x: i32, y: i32) -> ResultOf<i32, Self::Error>;
    fn fluid(&self, x: i32, y: i32, z: i32) -> ResultOf<Option<Fluid>, Self::Error>;
    fn clear(&mut self, x: i32, y: i32, depth: i32) -> ResultOf<(), Self::Error>;
    fn spill(&mut self, x: i32, y: i32, z: i32, fluid: Fluid) -> ResultOf<(), Self::Error>;
}

impl VoidEdge {
    pub fn new(seed: i64, inverted: bool) -> Self {
        Self {
            inverted,
            noise: PerlinNoise::new(seed.wrapping_add(142644289)),
        }
    }
    pub fn process_edge<W: VoidWorld>(
        &self,
        world: &mut W,
        x: i32,
        y: i32,
    ) -> ResultOf<(), W::Error> {
        let min = world.minimum();
        for dx in -3..=3 {
            for dy in -3..=3 {
                let (a, b) = (x.wrapping_add(dx), y.wrapping_add(dy));
                if (dx == 0 && dy == 0) || world.is_void(a, b)? {
                    continue;
                }
                let distance = ((dx * dx + dy * dy) as f32).sqrt();
                let exponent = distance + self.noise.at_2d(a as f32 / 16.411, b as f32 / 16.411);
                let height = world.height(a, b)? - min as f32;
                let depth =
                    (f64::from(height) / 2f64.powf(f64::from(exponent))).round() as i64 as i32;
                if depth > 0 {
                    world.clear(a, b, depth)?;
                }
            }
        }
        if self.inverted {
            return Ok(());
        }
        // Compute the bound after tapering. Previously generated waterfalls
        // are visible when visiting the next edge column.
        let mut highest = i32::MIN;
        for dx in -1..=1 {
            for dy in -1..=1 {
                highest = highest.max(world.highest(x.wrapping_add(dx), y.wrapping_add(dy))?);
            }
        }
        let adjacent = [
            (x.wrapping_sub(1), y),
            (x, y.wrapping_sub(1)),
            (x.wrapping_add(1), y),
            (x, y.wrapping_add(1)),
        ];
        // No writes occur between starting the fluid scan and selecting
        // a spill. Reuse the four neighbouring mask values down the column.
        let mut outside = [None; 4];
        for z in (min..=highest).rev() {
            if world.fluid(x, y, z)?.is_some() {
                break;
            }
            for fluid in [Fluid::Water, Fluid::Lava] {
                for (index, (a, b)) in adjacent.into_iter().enumerate() {
                    let eligible = match outside[index] {
                        Some(value) => value,
                        None => {
                            let value = !world.is_void(a, b)?;
                            outside[index] = Some(value);
                            value
                        }
                    };
                    if eligible && world.fluid(a, b, z)? == Some(fluid) {
                        return world.spill(x, y, z, fluid);
                    }
                }
            }
        }
        Ok(())
    }
}

struct NativeVoidWorld<'a> {
    d: &'a Dimension,
    r: &'a mut Region,
    p: &'a NamedPalette,
    water: [MaterialId; 2],
    lava: [MaterialId; 2],
}
impl VoidWorld for NativeVoidWorld<'_> {
    type Error = std::convert::Infallible;
    fn minimum(&self) -> i32 {
        self.d.build_limits().0
    }
    fn is_void(&self, x: i32, y: i32) -> ResultOf<bool, Self::Error> {
        Ok(self.d.value(VOID, x, y) != 0)
    }
    fn height(&self, x: i32, y: i32) -> ResultOf<f32, Self::Error> {
        Ok(self.d.height_at(x, y))
    }
    fn highest(&self, x: i32, y: i32) -> ResultOf<i32, Self::Error> {
        Ok(self
            .r
            .chunks
            .get(&(x >> 4, y >> 4))
            .and_then(|c| {
                c.feature_top(((x & 15) + 16 * (y & 15)) as usize, self.p)
                    .map(|z| c.min + z as i32)
            })
            .unwrap_or(i32::MIN))
    }
    fn fluid(&self, x: i32, y: i32, z: i32) -> ResultOf<Option<Fluid>, Self::Error> {
        Ok(match self.r.block(x, y, z).map(|id| self.p.name(id)) {
            Some("water") => Some(Fluid::Water),
            Some("lava") => Some(Fluid::Lava),
            _ => None,
        })
    }
    fn clear(&mut self, x: i32, y: i32, depth: i32) -> ResultOf<(), Self::Error> {
        let (min, max) = self.d.build_limits();
        let air = self.p.materials().air;
        for z in min..min + depth.min(max - min) {
            self.r.set_block(x, y, z, air);
        }
        Ok(())
    }
    fn spill(&mut self, x: i32, y: i32, z: i32, fluid: Fluid) -> ResultOf<(), Self::Error> {
        let [flow, fall] = match fluid {
            Fluid::Water => self.water,
            Fluid::Lava => self.lava,
        };
        self.r.set_block(x, y, z, flow);
        for below in (self.minimum()..z).rev() {
            self.r.set_block(x, y, below, fall);
        }
        Ok(())
    }
}

impl SecondPassLayerExporter for Cliff {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(self.layer)
    }
    fn priority(&self) -> i32 {
        self.order.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.order.index
    }
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        self.order.view()
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::Carve
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let air = p.materials().air;
        for (x, y) in columns(r) {
            if d.value(self.layer, x, y) == 0 {
                continue;
            }
            let h = d.height_at(x, y);
            let top = d
                .height_at(x - 1, y)
                .max(d.height_at(x, y - 1))
                .max(d.height_at(x + 1, y))
                .max(d.height_at(x, y + 1));
            let height = top - h;
            if height <= 2. {
                continue;
            }
            let Some(terrain) = d.terrain_at(x, y) else {
                continue;
            };
            let mut replace = true;
            let mut previous = 0.;
            for z in (h + 0.5).floor() as i32 + 1..(top + 0.5).floor() as i32 {
                let dz = z as f32 - h;
                let depth = dz.min(height - dz).min(16.);
                replace &= depth > previous;
                previous = depth;
                crate::geometry::clipped_circle(depth, |dx, dy, _| -> Result<()> {
                    let (a, b) = (x + dx, y + dy);
                    if (dx == 0 && dy == 0) || d.value(self.layer, a, b) == 0 {
                        return Ok(());
                    }
                    r.set_block(a, b, z, air);
                    if replace && r.block(a, b, z - 1).is_some_and(|i| p.solid(i)) {
                        let id = p.material_at_seed(
                            d.seed(),
                            Sample {
                                terrain,
                                x: a,
                                y: b,
                                z: (z - 1) as f32,
                                surface: z - 1,
                            },
                        )?;
                        r.set_block(a, b, z - 1, p.stored(id));
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}
impl SecondPassLayerExporter for Annotations {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(ANNOTATIONS)
    }
    fn priority(&self) -> i32 {
        65
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        // Annotation values omit grey wool (legacy data value 7).
        let colours = [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ];
        for (x, y) in columns(r) {
            let v = d.value(ANNOTATIONS, x, y);
            if v == 0 {
                continue;
            }
            let Some(h) = d.int_height_at(x, y) else {
                continue;
            };
            if r.block(x, y, h + 1)
                .is_some_and(|i| p.properties(i).very_insubstantial || p.name(i) == "ice")
            {
                r.set_block(
                    x,
                    y,
                    h + 1,
                    p.intern(&format!("{}_wool", colours[(v - 1) as usize]))?,
                );
            }
        }
        Ok(())
    }
}
