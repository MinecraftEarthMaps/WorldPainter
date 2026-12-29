// SPDX-License-Identifier: GPL-3.0-or-later
//! TileRenderer for detail dimensions. The raster and palette stay native
//! across renderTile calls. Only handles and tile coordinates cross into JS.
use super::canvas::Canvas;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use wp_slope::{
    anvil::Result,
    chunk_factory::{Sample, TerrainPalette},
    materials::NamedPalette,
    object_stream::{Handle, Node, Stream},
    terrain::Terrain,
    tile::*,
    world_io::{Anchor, World2},
};

fn channels(mut f: impl FnMut(u32) -> u32) -> u32 {
    (f(16) << 16) | (f(8) << 8) | f(0)
}
fn mix(a: u32, b: u32, v: u32) -> u32 {
    channels(|s| (((a >> s & 255) * v + (b >> s & 255) * (256 - v)) >> 8).min(255))
}
fn half(a: u32, b: u32) -> u32 {
    ((a & 0xfefefe) >> 1) + ((b & 0xfefefe) >> 1)
}
fn light(rgb: u32, [west, east, north, south]: [i32; 4], origin: &str) -> u32 {
    let x = east - west;
    let y = south - north;
    let delta = match origin {
        "NORTHEAST" => y - x,
        "SOUTHEAST" => -x - y,
        "SOUTHWEST" => x - y,
        "ABOVE" => 0,
        _ => x + y,
    };
    let amount = (delta * 32 + 256).max(0) as u32;
    channels(|s| ((rgb >> s & 255) * amount >> 8).min(255))
}
pub(super) fn pattern(s: &Stream, h: Handle) -> Result<Option<image::RgbaImage>> {
    stored_image(s, h, "storedPattern")
}
pub(super) fn stored_image(s: &Stream, h: Handle, key: &str) -> Result<Option<image::RgbaImage>> {
    if let Node::PrimitiveArray(b'B', bytes, _) = s.node(s.reference(h, key)) {
        return Ok(Some(
            image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.into_rgba8(),
        ));
    }
    Ok(None)
}
fn pixel(img: &image::RgbaImage, x: i32, y: i32) -> (u32, u8) {
    let [r, g, b, a] = img
        .get_pixel(
            x.rem_euclid(img.width() as i32) as u32,
            y.rem_euclid(img.height() as i32) as u32,
        )
        .0;
    (u32::from_be_bytes([0, r, g, b]), a)
}
struct Paint {
    colour: u32,
    opacity: f32,
    pattern: Option<image::RgbaImage>,
    order: (i64, i64, i64, String, String),
}
impl Paint {
    fn load(s: &Stream, h: Handle) -> Result<Self> {
        let text = |key| s.text(s.reference(h, key)).unwrap_or_default().to_owned();
        Ok(Self {
            colour: if s.class_name(h)
                == Some("org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer")
            {
                s.script_colour(h)
            } else if s.class_name(h) == Some(wp_slope::world_io::script_objects::CLASS) {
                i64::from(s.object_settings(h).custom.colour)
            } else {
                s.number(h, "colour").unwrap_or(-1)
            } as u32,
            opacity: s.custom_settings(h).opacity,
            pattern: pattern(s, h)?,
            order: (
                s.number(s.reference(h, "index"), "value")
                    .unwrap_or(i64::MAX),
                s.number(h, "priority").unwrap_or(50),
                -s.number(h, "thickness").unwrap_or(0).abs(),
                text("palette"),
                text("name"),
            ),
        })
    }
    fn blend(&self, x: i32, y: i32, rgb: u32, v: u32) -> u32 {
        if let Some(p) = &self.pattern {
            let (colour, a) = pixel(p, x, y);
            let alpha = a as f32 / 255. * self.opacity * v as f32 / 15.;
            channels(|s| {
                (alpha * (colour >> s & 255) as f32 + (1. - alpha) * (rgb >> s & 255) as f32)
                    .round() as u32
            })
        } else {
            let weight = if self.opacity < 1. {
                (v as f32 * self.opacity * 256. / 15.).round() as u32
            } else {
                v * 256 / 15
            };
            mix(self.colour, rgb, weight.min(256))
        }
    }
}
#[derive(Deserialize)]
pub struct Options {
    pub zoom: i32,
    pub transparent: bool,
    pub contours: bool,
    pub separation: i32,
    pub hide: bool,
    pub origin: String,
}
pub struct Renderer {
    pub world: usize,
    pub layer_count: usize,
    anchor: Anchor,
    palette: NamedPalette,
    materials: HashMap<&'static str, u32>,
    fixed: HashMap<Terrain, u32>,
    biomes: Vec<Option<(u32, [u16; 16])>>,
    custom_biomes: HashMap<u8, (u32, Option<image::RgbaImage>)>,
    annotations: [u32; 16],
    trees: Vec<(u64, u32)>,
    paints: BTreeMap<Layer, Paint>,
    absent: Option<Layer>,
}
impl Renderer {
    pub fn new(world: usize, anchor: Anchor, w: &World2) -> Result<Self> {
        let project = w.dimensions.get(&anchor).ok_or("missing dimension")?;
        let palette = NamedPalette::new(project.dimension.seed());
        let mut r = Self {
            world,
            anchor,
            palette,
            materials: HashMap::new(),
            fixed: HashMap::new(),
            biomes: vec![None; 256],
            custom_biomes: HashMap::new(),
            annotations: [0; 16],
            trees: Vec::new(),
            paints: BTreeMap::new(),
            layer_count: 0,
            absent: None,
        };
        let hex = |v: &str| u32::from_str_radix(v, 16);
        for line in include_str!("preview.tsv").lines() {
            let row: Vec<_> = line.split('\t').collect();
            match row[0] {
                "biome" => {
                    let mut mask = [0; 16];
                    for (m, n) in mask.iter_mut().zip(&row[3..]) {
                        *m = hex(n)? as u16;
                    }
                    r.biomes[row[1].parse::<usize>()?] = Some((hex(row[2])?, mask));
                }
                "trees" => r
                    .trees
                    .push((u64::from_str_radix(row[1], 16)?, hex(row[2])?)),
                "annotation" => r.annotations[row[1].parse::<usize>()?] = hex(row[2])?,
                name => {
                    r.materials.insert(
                        name.strip_prefix("minecraft:").unwrap_or(name),
                        hex(row[1])?,
                    );
                }
            }
        }
        r.refresh_layers(w)?;
        Ok(r)
    }
    pub fn refresh_layers(&mut self, w: &World2) -> Result<()> {
        self.paints.clear();
        self.absent = None;
        let s = &w.stream;
        for &(layer, h) in w.layers.values() {
            if s.class_name(h)
                .is_some_and(|n| n.ends_with(".NotPresentBlock"))
            {
                self.absent = Some(layer);
            } else if matches!(layer.id, LayerId::Project(_)) {
                self.paints.insert(layer, Paint::load(s, h)?);
            }
        }
        self.layer_count = w.layers.len();
        Ok(())
    }
    pub fn update_biomes(
        &mut self,
        biomes: Vec<(i32, i32, Option<usize>)>,
        images: &[Option<Canvas>],
    ) -> Result<()> {
        self.custom_biomes.clear();
        for (id, colour, pattern) in biomes {
            let Ok(id) = u8::try_from(id) else { continue };
            let image = pattern
                .map(|i| {
                    images
                        .get(i)
                        .and_then(Option::as_ref)
                        .map(Canvas::rgba)
                        .ok_or("missing biome image")
                })
                .transpose()?;
            self.custom_biomes.insert(id, (colour as u32, image));
        }
        Ok(())
    }
    pub fn register(
        &mut self,
        slot: usize,
        m: &serde_json::Value,
        worlds: &[World2],
        files: &[Vec<u8>],
        refs: &[(usize, Handle)],
    ) -> Result<()> {
        let terrain = Terrain::from_enum_name(&format!("CUSTOM_{}", slot + 1))
            .ok_or("invalid terrain slot")?;
        if m.is_null() {
            self.fixed.insert(terrain, 0xff00ff);
        } else if let Some(name) = m["material"]["name"].as_str() {
            let colour = self
                .materials
                .get(name.strip_prefix("minecraft:").unwrap_or(name))
                .copied()
                .unwrap_or(0xff00ff);
            self.fixed.insert(terrain, colour);
        } else if let Some(i) = m["index"].as_u64() {
            if let Some(c) = m["colour"].as_i64() {
                self.fixed.insert(terrain, c as u32);
            }
            let data = files.get(i as usize).ok_or("missing terrain file")?;
            self.palette
                .install_terrain((slot + 1) as u8, data.as_slice())?;
        } else {
            let i: usize = serde_json::from_value(m["reference"].clone())?;
            let &(wi, h) = refs.get(i).ok_or("missing mixed material")?;
            let w = worlds.get(wi).ok_or("missing material world")?;
            let s = &w.stream;
            self.palette.bind_custom(terrain, w, h)?;
            if let Some(c) = s.number(s.reference(h, "colour"), "value") {
                self.fixed.insert(terrain, c as u32);
            }
        }
        Ok(())
    }
    fn overlay(&self, l: Layer, x: i32, y: i32, rgb: u32, v: u8) -> u32 {
        if l == BIOME {
            if let Some((c, mask)) = &self.biomes[v as usize] {
                return half(
                    rgb,
                    if mask[(y & 15) as usize] & (1 << (x & 15)) != 0 {
                        0
                    } else {
                        *c
                    },
                );
            }
            if let Some((colour, pattern)) = self.custom_biomes.get(&v) {
                let (c, a) = pattern.as_ref().map_or((*colour, 255), |p| pixel(p, x, y));
                if a != 0 {
                    return half(rgb, c);
                }
            }
            return rgb;
        }
        if v == 0 {
            return rgb;
        }
        let v = u32::from(v);
        match l {
            FROST => channels(|s| 255 - (255 - (rgb >> s & 255)) / 2),
            POPULATE if matches!(x & 15, 0 | 15) || matches!(y & 15, 0 | 15) => 0x008000,
            READ_ONLY if x & 15 == y & 15 || x & 15 == 15 - (y & 15) => 0,
            ANNOTATIONS => self.annotations[v as usize],
            RESOURCES => mix(0xff, rgb, v * 256 / 15),
            CAVES | CHASMS => mix(0xc000ff, rgb, v * 256 / 15),
            CAVERNS => mix(0xff00ff, rgb, v * 256 / 15),
            RIVER => half(0xff, rgb),
            DECIDUOUS | PINE | SWAMP | JUNGLE => {
                let (bits, c) = self.trees[match l {
                    DECIDUOUS => 0,
                    PINE => 1,
                    SWAMP => 2,
                    _ => 3,
                }];
                if bits & (1 << ((y & 7) * 8 + (x & 7))) != 0 {
                    mix(c, rgb, v * 256 / 15)
                } else {
                    rgb
                }
            }
            _ => self.paints.get(&l).map_or(rgb, |p| {
                p.blend(
                    x,
                    y,
                    rgb,
                    if matches!(l.size, DataSize::Bit | DataSize::BitPerChunk) {
                        15
                    } else {
                        v.min(15)
                    },
                )
            }),
        }
    }
    pub fn render(
        &mut self,
        w: &World2,
        image: &mut Canvas,
        [tx, ty, dx, dy]: [i32; 4],
        opts: Options,
    ) -> Result<()> {
        if !(-7..=0).contains(&opts.zoom) || opts.separation <= 0 {
            return Err("invalid tile rendering options".into());
        }
        let step = 1usize << -opts.zoom;
        let project = &w.dimensions[&self.anchor];
        let d = &project.dimension;
        let t = d.tile(tx, ty).ok_or("missing render tile")?;
        let other = w.dimensions.get(&Anchor {
            invert: !self.anchor.invert,
            ..self.anchor.clone()
        });
        let opposite = other.and_then(|p| {
            Some((
                p.dimension.tile(tx, ty)?,
                p.dimension.build_limits().0
                    + if self.anchor.invert {
                        project.ceiling_height
                    } else {
                        p.ceiling_height
                    },
            ))
        });
        let mut layers = t
            .layers()
            .filter(|l| {
                !matches!(*l, VOID | NOT_PRESENT | FLOOD_WITH_LAVA) && Some(*l) != self.absent
            })
            .collect::<Vec<_>>();
        layers.sort_by_cached_key(|l| {
            self.paints
                .get(l)
                .map(|p| p.order.clone())
                .unwrap_or_else(|| {
                    (
                        i64::MAX,
                        match *l {
                            POPULATE => 0,
                            RESOURCES => 10,
                            CAVERNS => 20,
                            CHASMS => 21,
                            CAVES => 23,
                            RIVER => 25,
                            DECIDUOUS => 40,
                            PINE => 41,
                            SWAMP => 42,
                            JUNGLE => 43,
                            FROST => 60,
                            ANNOTATIONS => 65,
                            BIOME => 70,
                            READ_ONLY => 90,
                            _ => 50,
                        },
                        0,
                        String::new(),
                        String::new(),
                    )
                })
        });
        if opts.hide {
            layers.clear()
        }
        for u in (0..128).step_by(step) {
            for v in (0..128).step_by(step) {
                let (x, y) = (tx * 128 + u as i32, ty * 128 + v as i32);
                let z = t.int_height(u, v);
                let water = t.water_level(u, v);
                let rgba = if t.bit(NOT_PRESENT, u, v)
                    || self.absent.is_some_and(|l| t.value(l, u, v) != 0)
                {
                    [0; 4]
                } else if opposite.is_some_and(|(tile, mirror)| {
                    mirror - tile.int_height(u, v) <= z
                        && (step > 1
                            || [0x33, 0x1e, 0x0c, 0x1e, 0x33, 0xe1, 0xc0, 0xe1][u & 7]
                                & (1 << (v & 7))
                                != 0)
                }) {
                    [0, 0, 0, 255]
                } else if t.bit(VOID, u, v) {
                    [192, 255, 255, if opts.transparent { 0 } else { 255 }]
                } else {
                    let neighbours = [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(a, b)| {
                        let (i, j) = (u as i32 + a, v as i32 + b);
                        let pos = if (0..128).contains(&i) && (0..128).contains(&j) {
                            Some((t, i as usize, j as usize))
                        } else {
                            d.at(x + a, y + b)
                        };
                        pos.map_or((62, water), |(tile, i, j)| {
                            let h = tile.int_height(i, j);
                            let f = tile.water_level(i, j);
                            (h, if f > h { f } else { water })
                        })
                    });
                    let heights = neighbours.map(|n| n.0);
                    if opts.contours && z % opts.separation == 0 && heights.iter().any(|h| *h < z) {
                        [0, 0, 0, 255]
                    } else {
                        let mut rgb = if water > z {
                            self.materials[if t.bit(FLOOD_WITH_LAVA, u, v) {
                                "lava"
                            } else {
                                "water"
                            }]
                        } else if !d.bottomless && z == t.build_limits().0 {
                            self.materials["bedrock"]
                        } else {
                            let terrain = Terrain(t.terrain(u, v));
                            if let Some(c) = self.fixed.get(&terrain) {
                                *c
                            } else {
                                let mut height = t.height(u, v);
                                if d.top_relative {
                                    if let Some(n) = self.palette.pattern_height(terrain) {
                                        height = (n - 1) as f32;
                                    }
                                }
                                let id = self.palette.material(Sample {
                                    terrain,
                                    x,
                                    y,
                                    z: height,
                                    surface: z,
                                })?;
                                *self
                                    .materials
                                    .get(self.palette.name(id))
                                    .unwrap_or(&0xff00ff)
                            }
                        };
                        for &layer in &layers {
                            rgb = self.overlay(layer, x, y, rgb, t.value(layer, u, v));
                        }
                        rgb = light(rgb, heights, &opts.origin);
                        if water > z {
                            rgb = light(rgb, neighbours.map(|n| n.1), &opts.origin);
                        }
                        [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]
                    }
                };
                image.put(
                    dx.saturating_add((u / step) as i32),
                    dy.saturating_add((v / step) as i32),
                    rgba,
                );
            }
        }
        Ok(())
    }
}
