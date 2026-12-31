// SPDX-License-Identifier: GPL-3.0-or-later
//! PlantLayer, its weighted provider and PlantLayerExporter.
mod catalog;
mod foundation;
pub mod placement;
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    objects::{
        render::{Placement, Renderer},
        transform::Transform,
        Block, Object, Point,
    },
    random::Random,
    tile::Layer,
    world_io::{
        scripted::{PlantSettings, Plants},
        World2,
    },
};
pub use foundation::Foundation;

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

pub const CLASS: &str = "org.pepsoft.worldpainter.layers.plants.PlantLayer";
impl Stream {
    /// PlantLayer.readObject migrates the old metadata ranges before
    /// getSettings, getConfiguredPlants and the exporter see the layer.
    pub fn plant_settings(&self, h: Handle) -> Plants {
        let version = self.int(
            h,
            "org.pepsoft.worldpainter.layers.plants.PlantLayer#version",
            0,
        );
        let mut settings = self
            .elements(self.reference(h, "settings"))
            .enumerate()
            .map(|(i, setting)| {
                if setting == Handle::default() {
                    return None;
                }
                let growth = |field, legacy| {
                    if version >= 1 {
                        return self.int(setting, field, 1);
                    }
                    let data = self.int(setting, legacy, 0);
                    match catalog::PLANTS.get(i).copied() {
                        Some("carrots" | "potatoes") => {
                            if data == 3 {
                                8
                            } else {
                                data * 2 + 1
                            }
                        }
                        Some("nether_wart") => {
                            if data > 0 {
                                data + 2
                            } else {
                                1
                            }
                        }
                        _ => data + 1,
                    }
                };
                Some(PlantSettings {
                    occurrence: self.int(setting, "occurrence", 0) as i16,
                    growth_from: growth("growthFrom", "dataValueFrom"),
                    growth_to: growth("growthTo", "dataValueTo"),
                })
            })
            .collect::<Vec<_>>();
        settings.resize_with(settings.len().max(catalog::PLANTS.len()), || None);
        Plants {
            id: self.string_field(h, "id").map(str::to_owned),
            custom: self.custom_settings(h),
            only_on_valid_blocks: version < 2 || self.int(h, "onlyOnValidBlocks", 1) != 0,
            generate_farmland: self.int(h, "generateTilledDirt", 1) != 0,
            settings,
        }
    }
}

#[derive(Clone)]
struct Choice {
    index: usize,
    end: i32,
    from: i32,
    to: i32,
}
/// Compact equivalent of PlantLayer.getObjectProvider's repeated indices.
#[derive(Clone)]
pub struct PlantPool {
    choices: Vec<Choice>,
    total: i32,
}
impl PlantPool {
    pub fn new(settings: &[Option<PlantSettings>]) -> Result<Self> {
        let mut choices = vec![];
        let mut total = 0i32;
        for (i, setting) in settings.iter().enumerate() {
            let Some(setting) = setting else {
                continue;
            };
            let weight = i32::from(setting.occurrence);
            if weight <= 0 {
                continue;
            }
            let name = catalog::PLANTS
                .get(i)
                .ok_or_else(|| format!("unknown PlantLayer plant index {i}"))?;
            total = total
                .checked_add(weight)
                .ok_or("plant occurrence overflow")?;
            let (from, to) = (setting.growth_from, setting.growth_to);
            if from < 1 || to < from || to - from > 127 {
                return Err(format!("invalid {name} growth range {from}..{to}").into());
            }
            choices.push(Choice {
                index: i,
                end: total,
                from,
                to,
            });
        }
        Ok(Self { choices, total })
    }
    pub fn pick(&self, rng: &mut Random) -> Result<(usize, i32)> {
        if self.total == 0 {
            return Err("empty plant provider".into());
        }
        let n = rng.bounded(self.total);
        let c = &self.choices[self.choices.partition_point(|c| c.end <= n)];
        Ok((
            c.index,
            if c.from == c.to {
                c.from
            } else {
                c.from + rng.bounded(c.to - c.from + 1)
            },
        ))
    }
}

/// A script may inspect individual blocks in any order. Pick orientation
/// once per object, independently of the provider's species-selection seed.
pub struct RealisedPlant {
    variant: catalog::Variant,
    name: &'static str,
    growth: i32,
    legacy: bool,
}
impl RealisedPlant {
    pub fn catalog_index(name: &str) -> Option<usize> {
        catalog::PLANTS.iter().position(|&key| key == name)
    }
    pub fn new(index: usize, growth: i32, legacy: bool) -> Option<Self> {
        let name = *catalog::PLANTS.get(index)?;
        if growth < 1 {
            return None;
        }
        Some(Self {
            variant: catalog::Variant::pick(name),
            name,
            growth,
            legacy,
        })
    }
    pub fn height(&self) -> i32 {
        catalog::height(self.name, self.growth)
    }
    /// None denotes the numbered double-plant upper half (175:8).
    pub fn state(&self, z: i32) -> Option<String> {
        self.state_at_growth(z, None)
    }
    pub fn state_at_growth(&self, z: i32, growth: Option<i32>) -> Option<String> {
        if self.legacy && catalog::Variant::legacy_upper(self.name, z) {
            return None;
        }
        Some(
            self.variant
                .state(self.name, growth.unwrap_or(self.growth), z),
        )
    }
}

#[derive(Clone)]
pub(crate) struct PlantLayer {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
    pool: PlantPool,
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
        let settings = s.plant_settings(h);
        let pool = PlantPool::new(&settings.settings)?;
        if pool.total == 0 {
            return Ok(None);
        }
        Ok(Some(Self {
            layer,
            order: crate::layer_order::LayerOrder::load(s, h, 35),
            pool,
            disable_block_rules: false,
            check: settings.only_on_valid_blocks,
            farmland: settings.generate_farmland,
        }))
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
        if z >= d.base().build_limits().1 - 1 || !placement::incidental(seed, intensity) {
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
        let (index, growth) = self.pool.pick(rng)?;
        let name = catalog::PLANTS[index];
        let variant = catalog::Variant::pick(name);
        let kind = foundation::foundation(index, w, [x, y, h], self.check);
        let max = w.d.base().build_limits().1;
        let mut column = placement::NativeColumn {
            w,
            point: [x, y, h],
            water,
            farmland: self.farmland,
            name,
            variant,
            growth,
        };
        let Some(z) = placement::anchor(
            &mut column,
            kind,
            h,
            max,
            water.is_some(),
            self.disable_block_rules,
        )?
        else {
            return Ok(());
        };
        let placement::NativeColumn {
            growth, variant, ..
        } = column;
        if catalog::height(name, growth) > max - z {
            return Ok(());
        }
        let object = variant.object(name, growth, w.p)?;
        w.render(
            &object,
            Placement {
                anchor: [x, y, z],
                floating: kind == Some("FLOATING_PLANTS"),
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
            let mut rng = Random::new(placement::tile_seed(d.seed(), t.x, t.y));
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
