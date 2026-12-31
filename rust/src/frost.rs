// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore FrostExporter. Visit a column from the top down through the canopy.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, MaterialId, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    random::Random,
    tile::FROST,
};

#[derive(Clone, Copy)]
pub struct FrostExporter {
    pub(crate) everywhere: bool,
    mode: i32,
    under_trees: bool,
}
impl FrostExporter {
    pub fn load(s: &Stream, h: Handle, d: &Dimension) -> Result<Option<Self>> {
        let setting = s
            .entries(s.reference(h, "layerSettings"))?
            .into_iter()
            .find(|(k, _)| s.class_name(*k) == Some("org.pepsoft.worldpainter.layers.Frost"))
            .map(|(_, v)| v)
            .unwrap_or_default();
        let everywhere = s.int(setting, "frostEverywhere", 0) != 0;
        if !everywhere && !d.has_layer(FROST) {
            return Ok(None);
        }
        Ok(Some(Self {
            everywhere,
            mode: s.int(
                setting,
                "mode",
                if s.int(h, "importFlatSnow", 0) != 0 {
                    0
                } else {
                    2
                },
            ),
            under_trees: s.int(setting, "snowUnderTrees", 1) != 0,
        }))
    }
    fn paint(
        &self,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
        bounds: Option<[i32; 4]>,
    ) -> Result<()> {
        let mut pass = FrostPass::new(self.everywhere, self.mode, self.under_trees);
        let mut snow = [0; 9];
        for (i, id) in snow.iter_mut().enumerate().skip(1) {
            *id = p.intern(&format!("snow[layers={i}]"))?;
        }
        let ice = p.intern("ice")?;
        let air = p.materials().air;
        // Cache the most common blocks for this palette. Keep it small so
        // deferred object fixups do not have to scan the full block registry.
        let mut classification = [None; 64];
        let mut keys = Vec::new();
        // A deferred object usually spans only one or two chunks. Restrict
        // the scan by chunk X before filtering the cached rows by Y.
        let (left, right) =
            bounds.map_or((i32::MIN, i32::MAX), |[x0, _, x1, _]| (x0 >> 4, x1 >> 4));
        for (&(cx, cy), _) in r.chunks.range((left, i32::MIN)..=(right, i32::MAX)) {
            let (ox, oy) = (cx * 16, cy * 16);
            if bounds
                .is_some_and(|[x0, y0, x1, y1]| ox > x1 || oy > y1 || ox + 15 < x0 || oy + 15 < y0)
            {
                continue;
            }
            // FrostExporter visits the complete second-pass area, including
            // generated border chunks without a backing dimension tile.
            if !self.everywhere
                && !d
                    .sample_tile(cx >> 3, cy >> 3, |tile| tile.has_layer(FROST))
                    .unwrap_or(false)
            {
                continue;
            }
            keys.push((cx, cy));
        }
        // FrostExporter consumes random snow thicknesses in world X/Y
        // order for both the full area and the deferred object rectangle.
        for (key, dx) in crate::export::column_strips(&keys) {
            let c = r.chunks.get_mut(&key).unwrap();
            let x = key.0 * 16 + dx as i32;
            for dy in 0..16 {
                let index = dx + dy * 16;
                let y = key.1 * 16 + dy as i32;
                if bounds.is_some_and(|[x0, y0, x1, y1]| x < x0 || x > x1 || y < y0 || y > y1) {
                    continue;
                }
                if !self.everywhere && d.value(FROST, x, y) == 0 {
                    continue;
                }
                let Some(top) = c.feature_top(index, p) else {
                    continue;
                };
                let highest = c.min + top as i32;
                pass.paint_column(
                    &mut NativeColumn {
                        d,
                        c,
                        p,
                        index,
                        x,
                        y,
                        ice,
                        air,
                        snow: &snow,
                        classification: &mut classification,
                    },
                    highest,
                )?;
            }
        }
        Ok(())
    }
}
pub(crate) fn supports_snow(p: &NamedPalette, id: MaterialId) -> bool {
    let info = p.properties(id);
    let name = p.name(id);
    info.snowy.is_some()
        || info.leaf
        || matches!(name, "snow_block" | "powder_snow")
        || (!info.very_insubstantial
            && info.opacity == 15
            && !matches!(
                name,
                "end_portal_frame"
                    | "packed_ice"
                    | "grass_path"
                    | "dirt_path"
                    | "farmland"
                    | "magma_block"
            )
            && !((name.ends_with("_slab") || name.ends_with("_stairs"))
                && p.state(id)
                    .split(['[', ',', ']'])
                    .any(|field| field == "type=bottom")))
}
impl SecondPassLayerExporter for FrostExporter {
    fn timing_layer(&self) -> Option<crate::tile::Layer> {
        Some(FROST)
    }
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        (!self.everywhere).then_some(FROST)
    }
    fn priority(&self) -> i32 {
        60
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
        self.paint(d, r, p, None)
    }
    fn after_fixups(&mut self, d: &Dimension, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        for (anchor, bounds) in std::mem::take(&mut r.object_fixups) {
            if d.value(FROST, anchor[0], anchor[1]) != 0 {
                // WPObjectFixup uses the default settings when the anchor is painted.
                Self {
                    everywhere: false,
                    mode: 2,
                    under_trees: true,
                }
                .paint(d, r, p, Some(bounds))?;
            } else if self.everywhere {
                self.paint(d, r, p, Some(bounds))?;
            }
        }
        Ok(())
    }
}

/// Facts used by FrostExporter. A script-supplied MinecraftWorld may supply
/// its own materials, so the scan does not require a particular palette.
#[derive(Clone, Copy, Default)]
pub struct FrostBlock {
    pub empty: bool,
    pub insubstantial: bool,
    pub freezes: bool,
    pub supports: bool,
    pub canopy: bool,
    pub replaceable: bool,
}

pub enum FrostWrite {
    Air,
    Ice,
    CanopySnow,
    Snow(i32),
}

pub trait FrostColumn {
    type Error;
    fn limits(&self) -> (i32, i32);
    fn read(&mut self, z: i32) -> std::result::Result<FrostBlock, Self::Error>;
    fn write(&mut self, z: i32, value: FrostWrite) -> std::result::Result<(), Self::Error>;
    fn surface(&self) -> std::result::Result<i32, Self::Error>;
    fn height(&self) -> std::result::Result<f32, Self::Error>;
    fn nearby(&self) -> std::result::Result<i32, Self::Error>;
}

/// One random stream per addFeatures call, consumed in X then Y order.
pub struct FrostPass {
    settings: FrostExporter,
    random: Random,
}
impl FrostPass {
    pub fn new(everywhere: bool, mode: i32, under_trees: bool) -> Self {
        Self {
            settings: FrostExporter {
                everywhere,
                mode,
                under_trees,
            },
            random: Random::unseeded(),
        }
    }
    pub fn paint_column<C: FrostColumn>(
        &mut self,
        c: &mut C,
        highest: i32,
    ) -> std::result::Result<(), C::Error> {
        let (min, max) = c.limits();
        let mut previous = if highest == max - 1 {
            c.read(highest)?
        } else {
            FrostBlock {
                empty: true,
                ..Default::default()
            }
        };
        let mut leaves = 0;
        for z in (min..=highest.min(max - 2)).rev() {
            let block = c.read(z)?;
            if block.freezes {
                c.write(z, FrostWrite::Ice)?;
                for above in z + 1..=highest {
                    if !c.read(above)?.insubstantial {
                        break;
                    }
                    c.write(above, FrostWrite::Air)?;
                }
                break;
            }
            if block.supports {
                if block.canopy {
                    if previous.empty {
                        c.write(z + 1, FrostWrite::CanopySnow)?;
                    }
                    leaves += 1;
                    if !self.settings.under_trees && leaves > 1 {
                        break;
                    }
                } else {
                    if previous.empty || previous.replaceable {
                        let mode = self.settings.mode;
                        let layers = if mode != 3 && z != c.surface()? {
                            1
                        } else {
                            match mode {
                                0 => 1,
                                1 => self.random.bounded(3) + 1,
                                2 | 3 => {
                                    let fraction = c.height()? + 0.5 - c.surface()? as f32;
                                    let layers = ((fraction * 8.).floor() as i32).wrapping_add(1);
                                    if layers > 1 && !self.settings.everywhere {
                                        layers.min(c.nearby()?.wrapping_sub(1)).max(1)
                                    } else {
                                        layers
                                    }
                                }
                                _ => break,
                            }
                        };
                        c.write(z + 1, FrostWrite::Snow(layers))?;
                    }
                    break;
                }
            }
            previous = block;
        }
        Ok(())
    }
}

struct NativeColumn<'a> {
    d: &'a Dimension,
    c: &'a mut Chunk,
    p: &'a NamedPalette,
    index: usize,
    x: i32,
    y: i32,
    ice: MaterialId,
    air: MaterialId,
    snow: &'a [MaterialId; 9],
    classification: &'a mut [Option<(MaterialId, FrostBlock)>; 64],
}
impl FrostColumn for NativeColumn<'_> {
    type Error = Box<dyn std::error::Error>;
    fn limits(&self) -> (i32, i32) {
        (self.c.min, self.c.max)
    }
    fn read(&mut self, z: i32) -> Result<FrostBlock> {
        let id = self.c.columns[self.index][(z - self.c.min) as usize];
        let entry = &mut self.classification[id as usize & 63];
        if let Some((key, flags)) = *entry {
            if key == id {
                return Ok(flags);
            }
        }
        let info = self.p.properties(id);
        let flags = FrostBlock {
            empty: info.empty,
            insubstantial: info.insubstantial,
            // Java reads LAYERS on water, not LEVEL.
            freezes: (self.p.name(id) == "water" && info.zero_layers)
                || (info.contains_water && info.insubstantial),
            supports: supports_snow(self.p, id),
            canopy: info.leaf || info.sustains_leaves,
            replaceable: matches!(self.p.state(id), "grass" | "fern") || id == self.snow[1],
        };
        *entry = Some((id, flags));
        Ok(flags)
    }
    fn write(&mut self, z: i32, value: FrostWrite) -> Result<()> {
        let id = match value {
            FrostWrite::Air => self.air,
            FrostWrite::Ice => self.ice,
            FrostWrite::CanopySnow => self.snow[1],
            FrostWrite::Snow(n @ 1..=8) => self.snow[n as usize],
            FrostWrite::Snow(n) => {
                return Err(format!("IllegalArgumentException: layers {n}").into())
            }
        };
        if z < self.c.write_limit() {
            let old = &mut self.c.columns[self.index][(z - self.c.min) as usize];
            self.c.nbt.replace_block(self.c.min, z, old, id);
        }
        Ok(())
    }
    fn surface(&self) -> Result<i32> {
        Ok(self.d.int_height_at(self.x, self.y).unwrap_or(i32::MIN))
    }
    fn height(&self) -> Result<f32> {
        Ok(self.d.height_at(self.x, self.y))
    }
    fn nearby(&self) -> Result<i32> {
        Ok(self.d.bit_count(FROST, self.x, self.y, 1) as i32)
    }
}
