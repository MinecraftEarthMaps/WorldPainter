// SPDX-License-Identifier: GPL-3.0-or-later
//! VoidExporter, CliffCarverExporter and AnnotationsExporter.
use crate::{
    anvil::Result,
    chunk_factory::{Sample, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::Handle,
    perlin::PerlinNoise,
    tile::{Layer, ANNOTATIONS, VOID},
    world_io::World2,
};
#[derive(Clone)]
struct VoidEdge {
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
        out.push(Box::new(VoidEdge {
            inverted: d.inverted,
            noise: PerlinNoise::new(d.seed().wrapping_add(142644289)),
        }));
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
        let (min, max) = d.build_limits();
        let air = p.materials().air;
        let water = [p.intern("water[level=1]")?, p.intern("water[level=9]")?];
        let lava = [p.intern("lava[level=2]")?, p.intern("lava[level=10]")?];
        for (x, y) in columns(r) {
            if d.value(VOID, x, y) == 0 || d.distance_to_edge(VOID, x, y, 2.) >= 2. {
                continue;
            }
            for dx in -3..=3 {
                for dy in -3..=3 {
                    let (a, b) = (x + dx, y + dy);
                    if d.value(VOID, a, b) != 0 || d.at(a, b).is_none() {
                        continue;
                    }
                    let distance = ((dx * dx + dy * dy) as f32).sqrt();
                    let exponent =
                        distance + self.noise.at_2d(a as f32 / 16.411, b as f32 / 16.411);
                    let depth = (((d.height_at(a, b) - min as f32) as f64
                        / 2f64.powf(exponent as f64))
                        + 0.5)
                        .floor() as i32;
                    for z in min..min + depth.min(max - min) {
                        r.set_block(a, b, z, air);
                    }
                }
            }
            if self.inverted || !r.chunks.contains_key(&(x >> 4, y >> 4)) {
                continue;
            }
            let adjacent = [(x - 1, y), (x, y - 1), (x + 1, y), (x, y + 1)];
            for z in (min..max).rev() {
                if r.block(x, y, z)
                    .is_some_and(|i| matches!(p.name(i), "water" | "lava"))
                {
                    break;
                }
                let touches = |name: &str| {
                    adjacent.iter().any(|&(a, b)| {
                        d.value(VOID, a, b) == 0
                            && r.block(a, b, z).is_some_and(|i| p.name(i) == name)
                    })
                };
                let [flow, fall] = if touches("water") {
                    water
                } else if touches("lava") {
                    lava
                } else {
                    continue;
                };
                r.set_block(x, y, z, flow);
                for below in min..z {
                    r.set_block(x, y, below, fall);
                }
                break;
            }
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
                let mut points = Vec::new();
                crate::geometry::filled_circle(depth.ceil() as i32, |dx, dy| {
                    if (dx != 0 || dy != 0)
                        && ((dx * dx + dy * dy) as f32).sqrt() <= depth
                        && d.value(self.layer, x + dx, y + dy) != 0
                    {
                        points.push((x + dx, y + dy));
                    }
                });
                for (a, b) in points {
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
                }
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
