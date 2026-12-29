// SPDX-License-Identifier: GPL-3.0-or-later
//! Native ForestFloor.apply binding. Build actual WP layers so the usual
//! exporters handle overlap, placement rules, rotations and region fixups.
use super::bitmap::{mask_runs, Bitmap};
use std::path::Path;
use wp_slope::{
    anvil::Result,
    dimension::Dimension,
    terrain::Terrain as T,
    tile::{Layer, Tile},
    world_io::{
        scripted::{GenericObject, Material, ObjectLayer, PlantSettings, Plants},
        World2,
    },
};

pub fn names() -> impl Iterator<Item = &'static str> {
    include_str!("plants.tsv")
        .lines()
        .skip(1)
        .filter_map(|row| row.split_once('\t').map(|(symbol, _)| symbol))
}

fn flora(name: &str, colour: i32, weights: &[(&str, i16)]) -> Result<Plants> {
    let mut settings: Vec<_> = names().map(|_| None).collect();
    for &(species, occurrence) in weights {
        let index = names().position(|v| v == species).ok_or("unknown plant")?;
        settings[index] = Some(PlantSettings {
            occurrence,
            growth_from: 1,
            growth_to: 1,
        });
    }
    Ok(Plants {
        id: None,
        custom: wp_slope::world_io::script_combined::CustomSettings {
            colour,
            name: name.into(),
            description: Some(
                if name.starts_with("MCEM regional") {
                    "Experimental regional undergrowth; valid ground only"
                } else {
                    "Patchy native undergrowth; valid ground only"
                }
                .into(),
            ),
            biome: -1,
            palette: Some("Custom Layers".into()),
            palette_index: None,
            export_index: Some(1001),
            export: true,
            hide: false,
            opacity: 1.,
        },
        only_on_valid_blocks: true,
        generate_farmland: false,
        settings,
    })
}

fn detail(variant: i32) -> GenericObject {
    let mut blocks = vec![None; 100];
    for z in 0i32..5 {
        for x in 0i32..5 {
            for y in 0i32..4 {
                let (dx, dz) = (x - 2, z - 2);
                let material = if variant < 3 {
                    let radius = if variant == 0 { 1.15 } else { 1.7 };
                    let dist = (dx * dx) as f64
                        + (dz * dz) as f64 * if variant == 2 { 0.7 } else { 1. }
                        + (y as f64 * 1.35).powi(2);
                    if dist > radius * radius {
                        continue;
                    }
                    Material::minecraft(if (x + z + variant) % 3 == 0 {
                        "stone"
                    } else {
                        "mossy_cobblestone"
                    })
                } else {
                    let species = if variant == 4 { "spruce" } else { "oak" };
                    if dx == 0 && dz == 0 && y <= 1 {
                        let mut wood = Material::minecraft(&format!("{species}_wood"));
                        wood.properties.insert("axis".into(), "y".into());
                        wood
                    } else if y >= 1
                        && dx * dx + dz * dz + (y - 2).pow(2) <= if variant == 5 { 5 } else { 3 }
                    {
                        let mut leaves = Material::minecraft(&format!("{species}_leaves"));
                        let distance = dx.abs() + dz.abs() + (y - 1).abs();
                        leaves.properties = [
                            ("distance".into(), distance.to_string()),
                            ("persistent".into(), "false".into()),
                            ("waterlogged".into(), "false".into()),
                        ]
                        .into();
                        leaves
                    } else {
                        continue;
                    }
                };
                blocks[(x + 5 * z + 25 * y) as usize] = Some(material.into());
            }
        }
    }
    GenericObject {
        entities: vec![],
        tile_entities: vec![],
        name: format!(
            "MCEM woodland {} {variant}",
            if variant < 3 { "rock" } else { "shrub" }
        ),
        size: [5, 5, 4],
        offset: [-2, -2, -1],
        blocks,
        // NamedObjectWithAttributes.setAttribute removes default values.
        attributes: [("extendFoundation", 1), ("undergroundMode", 2)]
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
    }
}

pub fn objects() -> impl Iterator<Item = GenericObject> {
    (0..6).map(detail)
}

pub struct Forest {
    masks: [Bitmap; 3],
    origin: [i32; 2],
    x: i32,
    y: i32,
    pub soils: Vec<Layer>,
    pub details: Layer,
    pub flora: Vec<Layer>,
}

pub fn prepare(world: &mut World2, dir: &str, origin: [i32; 2]) -> Result<Forest> {
    let load = |name: &str| {
        Bitmap::load(
            Path::new(dir).join(name).to_str().ok_or("invalid path")?,
            None,
        )
    };
    let plants = load("forest_plants.tif")?;
    let ground = load("forest_ground.tif")?;
    let props = load("forest_props.tif")?;
    if [&ground, &props]
        .iter()
        .any(|b| (b.width, b.height) != (plants.width, plants.height))
    {
        return Err("Forest floor raster dimensions disagree".into());
    }
    i32::try_from(plants.width)?;
    i32::try_from(plants.height)?;
    let palettes = [
        flora(
            "MCEM forest floor dry",
            0xff50823eu32 as i32,
            &[
                ("GRASS", 67),
                ("FERN", 20),
                ("TALL_GRASS", 3),
                ("LARGE_FERN", 1),
                ("MUSHROOM_BROWN", 2),
                ("MUSHROOM_RED", 1),
                ("DANDELION", 1),
            ],
        )?,
        flora(
            "MCEM forest floor moist",
            0xff50823eu32 as i32,
            &[
                ("GRASS", 35),
                ("FERN", 35),
                ("TALL_GRASS", 3),
                ("LARGE_FERN", 3),
                ("MUSHROOM_BROWN", 2),
                ("MUSHROOM_RED", 1),
                ("MOSS_CARPET", 19),
                ("SWEET_BERRY_BUSH", 1),
                ("SAPLING_AZALEA", 1),
            ],
        )?,
        flora(
            "MCEM regional floor wet conifer",
            0xff5a7d41u32 as i32,
            &[
                ("FERN", 32),
                ("LARGE_FERN", 3),
                ("MOSS_CARPET", 40),
                ("GRASS", 10),
                ("LEAF_LITTER", 10),
                ("MUSHROOM_BROWN", 3),
                ("MUSHROOM_RED", 1),
                ("SWEET_BERRY_BUSH", 1),
            ],
        )?,
        flora(
            "MCEM regional floor broadleaf litter",
            0xff5a7d41u32 as i32,
            &[
                ("LEAF_LITTER", 65),
                ("FERN", 12),
                ("GRASS", 9),
                ("TALL_GRASS", 1),
                ("MUSHROOM_BROWN", 2),
                ("MOSS_CARPET", 11),
            ],
        )?,
        flora(
            "MCEM regional floor tropical shade",
            0xff5a7d41u32 as i32,
            &[
                ("FERN", 35),
                ("LARGE_FERN", 8),
                ("MOSS_CARPET", 32),
                ("LEAF_LITTER", 20),
                ("MUSHROOM_BROWN", 3),
                ("MUSHROOM_RED", 2),
            ],
        )?,
        flora(
            "MCEM regional floor pale garden",
            0xff5a7d41u32 as i32,
            &[("PALE_MOSS_CARPET", 88), ("EYEBLOSSOM", 12)],
        )?,
    ];
    let flora = palettes
        .iter()
        .map(|p| world.plant_layer(p, None))
        .collect::<Result<Vec<_>>>()?;
    let soils = [
        "coarse_dirt",
        "podzol",
        "moss_block",
        "pale_moss_block",
        "rooted_dirt",
    ]
    .into_iter()
    .map(|name| {
        world.surface_cover(
            &format!("MCEM woodland {name}"),
            &Material::minecraft(name),
            0xff587136u32 as i32,
        )
    })
    .collect::<Result<Vec<_>>>()?;
    let objects = objects().collect::<Vec<_>>();
    let details = world.object_layer(
        &ObjectLayer {
            files: vec![],
            id: None,
            custom: wp_slope::world_io::script_combined::CustomSettings {
                colour: 0xff4c7444u32 as i32,
                name: "MCEM woodland details".into(),
                description: Some("MCEM woodland details".into()),
                biome: -1,
                palette: Some("Custom Layers".into()),
                palette_index: None,
                export_index: Some(90000),
                export: true,
                hide: false,
                opacity: 1.,
            },
            density: 900,
            grid_x: 1,
            grid_y: 1,
            random_displacement: 0,
        },
        &objects.iter().collect::<Vec<_>>(),
    )?;
    Ok(Forest {
        masks: [ground, props, plants],
        origin,
        x: 0,
        y: 0,
        soils,
        details,
        flora,
    })
}

fn eligible(tile: &Tile, u: usize, v: usize) -> bool {
    tile.water_level(u, v) <= tile.int_height(u, v)
        && matches!(
            T(tile.terrain(u, v)),
            T::GRASS | T::BARE_GRASS | T::DIRT | T::PODZOL
        )
}

impl Forest {
    // Sample the next eligible pixel only after the previous pixel's writes.
    // A script's tile listener can change terrain or water farther down the row.
    pub fn next(&mut self, d: &Dimension) -> Result<Option<[i32; 5]>> {
        let width = self.masks[0].width as i32;
        while self.y < self.masks[0].height as i32 && width > 0 {
            let (x, y) = (self.x, self.y);
            self.x += 1;
            if self.x == width {
                self.x = 0;
                self.y += 1;
            }
            let [g, r, p] = self.masks.each_ref().map(|b| b.band(x, y, 0) as i32);
            if p | g | r == 0 {
                continue;
            }
            let wx = self.origin[0].wrapping_add(x);
            let wy = self.origin[1].wrapping_add(y);
            let (tile, u, v) = d
                .at(wx, wy)
                .ok_or("NullPointerException: missing forest terrain")?;
            if eligible(tile, u, v) {
                return Ok(Some([wx, wy, g, r, p]));
            }
        }
        Ok(None)
    }

    pub fn apply(&mut self, d: &mut Dimension, changes: &mut u64) -> Result<()> {
        if let Some(runs) = mask_runs(self.masks.each_ref(), self.origin) {
            for (wx, wy, [ground, props, plants]) in runs {
                let (tile, u, v) = d
                    .at_mut(wx, wy)
                    .ok_or("NullPointerException: missing forest terrain")?;
                for i in 0..ground.len() {
                    let [g, r, p] = [ground[i], props[i], plants[i]];
                    if g | r | p != 0 && eligible(tile, u + i, v) {
                        self.paint(tile, u + i, v, [g, r, p].map(i32::from), changes)?;
                    }
                }
            }
            return Ok(());
        }
        while let Some([wx, wy, g, r, p]) = self.next(d)? {
            let (tile, u, v) = d.at_mut(wx, wy).ok_or("missing forest tile")?;
            self.paint(tile, u, v, [g, r, p], changes)?;
        }
        Ok(())
    }

    fn paint(
        &self,
        tile: &mut Tile,
        u: usize,
        v: usize,
        [g, r, p]: [i32; 3],
        changes: &mut u64,
    ) -> Result<()> {
        let mut write = |layer, value| {
            *changes += u64::from(tile.write_layer_value(layer, u, v, value));
        };
        if g > 0 {
            write(
                *self
                    .soils
                    .get(g as usize - 1)
                    .ok_or("invalid forest soil")?,
                1,
            );
        }
        if r > 15 {
            return Err("invalid forest detail intensity".into());
        }
        if r > 0 {
            write(self.details, r as u8);
        }
        if p > 0 {
            write(
                *self
                    .flora
                    .get(p as usize - 1)
                    .ok_or("invalid forest flora")?,
                1,
            );
        }
        Ok(())
    }
}
