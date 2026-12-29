// SPDX-License-Identifier: GPL-3.0-or-later
//! PlantLayer, its weighted provider and PlantLayerExporter.
mod catalog;
mod foundation;
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::Handle,
    objects::{
        render::{Placement, Renderer},
        transform::Transform,
        Block, Object, Point,
    },
    random::Random,
    tile::Layer,
    world_io::World2,
};
use foundation::{foundation, Category};

/// AbstractCavesExporter selects the species and growth using the cave
/// RNG. Plant.realise uses Plants.RANDOM separately, as in PlantLayer.
pub(crate) fn cave_plant(
    d: &Dimension,
    region: &mut Region,
    p: &mut NamedPalette,
    anchor: Point,
    name: &str,
    growth: i32,
) -> Result<()> {
    let object = catalog::Variant::pick(name).object(name, growth, p)?;
    let mut renderer = Renderer {
        d,
        region,
        p,
        wet_leaves: false,
        cache: &mut Default::default(),
    };
    let place = Placement {
        anchor,
        floating: false,
        transform: Transform::IDENTITY,
    };
    if name == "cave_vines" {
        renderer.render_inverted(&object, place)
    } else {
        renderer.render(&object, place)
    }
}

/// Terrain.getSurfaceObject uses the same realised plants as PlantLayer.
/// The chunk factory only needs the single vertical column.
pub(crate) fn surface(
    p: &mut NamedPalette,
    name: &str,
    growth: i32,
) -> Result<Vec<Option<MaterialId>>> {
    let variant = catalog::Variant::pick(name);
    (0..catalog::height(name, growth))
        .map(|z| variant.material(p, name, growth, z).map(Some))
        .collect()
}

#[derive(Clone)]
struct Choice {
    name: &'static str,
    end: i32,
    from: i32,
    to: i32,
}
#[derive(Clone)]
pub(crate) struct PlantLayer {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
    choices: Vec<Choice>,
    total: i32,
    check: bool,
    disable_block_rules: bool,
    farmland: bool,
}
impl PlantLayer {
    pub fn load(
        w: &World2,
        d: &Dimension,
        disable_block_rules: bool,
        scope: crate::world_export::LayerScope,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        let s = &w.stream;
        let mut layers = w
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h) == Some("org.pepsoft.worldpainter.layers.plants.PlantLayer")
                    && scope.includes_custom(s, h)
                    && d.has_layer(l)
            })
            .collect::<Vec<_>>();
        layers.sort_by_key(|&(layer, _)| layer);
        let mut out: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
        for (l, h) in layers {
            if let Some(mut layer) = Self::read(w, l, h)? {
                layer.disable_block_rules = disable_block_rules;
                out.push(Box::new(layer));
            }
        }
        Ok(out)
    }
    pub(crate) fn read(w: &World2, layer: Layer, h: Handle) -> Result<Option<Self>> {
        let s = &w.stream;
        let version = s.int(
            h,
            "org.pepsoft.worldpainter.layers.plants.PlantLayer#version",
            0,
        );
        let mut choices = Vec::new();
        let mut total = 0i32;
        for (i, setting) in s.elements(s.reference(h, "settings")).enumerate() {
            let weight = s.int(setting, "occurrence", 0);
            if weight <= 0 {
                continue;
            }
            let &name = catalog::PLANTS
                .get(i)
                .ok_or_else(|| format!("unknown PlantLayer plant index {i}"))?;
            total = total
                .checked_add(weight)
                .ok_or("plant occurrence overflow")?;
            let growth = |field, legacy| {
                if version >= 1 {
                    return s.int(setting, field, 1);
                }
                let data = s.int(setting, legacy, 0);
                match name {
                    "carrots" | "potatoes" => {
                        if data == 3 {
                            8
                        } else {
                            data * 2 + 1
                        }
                    }
                    "nether_wart" if data > 0 => data + 2,
                    _ => data + 1,
                }
            };
            let from = growth("growthFrom", "dataValueFrom");
            let to = growth("growthTo", "dataValueTo");
            if from < 1 || to < from || to - from > 127 {
                return Err(format!("invalid {name} growth range {from}..{to}").into());
            }
            choices.push(Choice {
                name,
                end: total,
                from,
                to,
            });
        }
        if total == 0 {
            return Ok(None);
        }
        Ok(Some(Self {
            layer,
            order: crate::layer_order::LayerOrder::load(s, h, 35),

            choices,
            total,
            disable_block_rules: false,
            check: version < 2 || s.int(h, "onlyOnValidBlocks", 1) != 0,
            farmland: s.int(h, "generateTilledDirt", 1) != 0,
        }))
    }
    fn pick(&self, rng: &mut Random) -> (&'static str, i32) {
        let n = rng.bounded(self.total);
        let c = &self.choices[self.choices.partition_point(|c| c.end <= n)];
        (
            c.name,
            if c.from == c.to {
                c.from
            } else {
                c.from + rng.bounded(c.to - c.from + 1)
            },
        )
    }
    pub(crate) fn incidental(
        &mut self,
        d: &dyn crate::dimension::FeatureDimension,
        r: &mut Region,
        p: &mut NamedPalette,
        [x, y, z]: Point,
        intensity: i32,
        seed: i64,
    ) -> Result<()> {
        if z >= d.base().build_limits().1 - 1
            || intensity < 100 && Random::new(seed).bounded(100) >= intensity
        {
            return Ok(());
        }
        let mut cache = Default::default();
        let mut w = Renderer {
            d,
            region: r,
            p,
            cache: &mut cache,
            wet_leaves: false,
        };
        self.place(
            &mut w,
            [x, y, z - 1],
            None,
            &mut Random::new(seed.wrapping_add(1)),
        )
    }
    fn place(
        &mut self,
        w: &mut Renderer,
        [x, y, h]: Point,
        water: Option<i32>,
        rng: &mut Random,
    ) -> Result<()> {
        let (name, mut growth) = self.pick(rng);
        let variant = catalog::Variant::pick(name);
        let kind = foundation(name, w, [x, y, h], self.check);
        // Only addFeatures permits rejected plants when rules are disabled.
        // Incidental apply still requires a valid foundation.
        if kind.is_none() && (!self.disable_block_rules || water.is_none()) {
            return Ok(());
        }
        let kind = kind.unwrap_or(Category::Unrestricted);
        let max = w.d.base().build_limits().1;
        let mut z = h + 1;
        let ids = w.p.materials();
        if kind == Category::Floating {
            if water.is_none() {
                z += 1;
            }
            loop {
                z += 1;
                if z >= max {
                    return Ok(());
                }
                let props = w.p.properties(w.id([x, y, z]));
                if !props.contains_water {
                    if props.lava || !props.very_insubstantial {
                        return Ok(());
                    }
                    break;
                }
            }
        } else if kind != Category::Unrestricted {
            if let Some(water) = water {
                // PlantLayerExporter clears vegetation only up to the world's
                // reported highest block. InvertedWorld can report no block
                // even when the ceiling contains vegetation below zero.
                let mut end = max;
                if let Some(c) = w.region.chunks.get(&(x >> 4, y >> 4)) {
                    if c.nbt.ceiling.is_some() {
                        let index = ((x & 15) + 16 * (y & 15)) as usize;
                        end = c
                            .feature_top(index, w.p)
                            .map_or(z, |i| c.min + i as i32 + 1);
                    }
                }
                for a in z..end {
                    let props = w.p.properties(w.id([x, y, a]));
                    if !props.vegetation {
                        break;
                    }
                    w.region.set_block(
                        x,
                        y,
                        a,
                        if props.contains_water {
                            ids.water
                        } else {
                            ids.air
                        },
                    );
                }
                if kind == Category::Aquatic && {
                    let bottom = variant.material(w.p, name, growth, 0)?;
                    !w.p.properties(bottom).waterloggable
                } {
                    let available = water - h;
                    if available <= 0 {
                        return Ok(());
                    }
                    if catalog::height(name, growth) > available {
                        growth = available;
                        if catalog::height(name, growth) > available {
                            return Ok(());
                        }
                    }
                }
            }
            if kind == Category::Crops && w.p.name(w.id([x, y, h])) != "farmland" {
                if !self.farmland {
                    return Ok(());
                }
                w.region
                    .set_block(x, y, h, w.p.intern("farmland[moisture=4]")?);
            }
        }
        if catalog::height(name, growth) > max - z {
            return Ok(());
        }
        let object = variant.object(name, growth, w.p)?;
        w.render(
            &object,
            Placement {
                anchor: [x, y, z],
                floating: kind == Category::Floating,
                transform: Transform::IDENTITY,
            },
        )
    }
}
impl SecondPassLayerExporter for PlantLayer {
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
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let (x0, y0) = (r.coords.0 * 4, r.coords.1 * 4);
        let mut cache = Default::default();
        let mut w = Renderer {
            d,
            region: r,
            p,
            cache: &mut cache,
            wet_leaves: false,
        };
        let (min, max) = d.build_limits();
        for t in d.tiles_in([x0, y0], [x0 + 3, y0 + 3]) {
            if !t.layers().any(|l| l == self.layer) {
                continue;
            }
            let mut rng = Random::new(((t.x as i64) << 32) ^ t.y as i64 ^ d.seed());
            for u in 0..128 {
                for v in 0..128 {
                    if !t.bit(self.layer, u, v) {
                        continue;
                    }
                    let h = t.int_height(u, v);
                    if h >= min && h < max - 1 {
                        self.place(
                            &mut w,
                            [t.x * 128 + u as i32, t.y * 128 + v as i32, h],
                            Some(t.water_level(u, v)),
                            &mut rng,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}
