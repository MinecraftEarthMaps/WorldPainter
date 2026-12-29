// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore FrostExporter. Visit a column from the top down through the canopy.
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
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
    fn thickness(&self, d: &Dimension, x: i32, y: i32, z: i32, rng: &mut Random) -> usize {
        let Some(surface) = d.int_height_at(x, y) else {
            return 1;
        };
        if self.mode != 3 && z != surface {
            return 1;
        }
        match self.mode {
            1 => (rng.bounded(3) + 1) as usize,
            2 | 3 => {
                let fraction = d.height_at(x, y) + 0.5 - surface as f32;
                let layers = (fraction * 8.).floor() as usize + 1;
                if layers > 1 && !self.everywhere {
                    layers
                        .min(d.bit_count(FROST, x, y, 1).saturating_sub(1))
                        .max(1)
                } else {
                    layers.clamp(1, 8)
                }
            }
            _ => 1,
        }
    }
    fn paint(
        &self,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
        bounds: Option<[i32; 4]>,
    ) -> Result<()> {
        let mut rng = Random::unseeded();
        let mut snow = [0; 9];
        for (i, id) in snow.iter_mut().enumerate().skip(1) {
            *id = p.intern(&format!("snow[layers={i}]"))?;
        }
        let ice = p.intern("ice")?;
        let air = p.materials().air;
        let mut keys = Vec::new();
        for &(cx, cy) in r.chunks.keys() {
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
                    .sample_tile(cx >> 3, cy >> 3, |tile| tile.layers().any(|l| l == FROST))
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
                let limit = (c.write_limit() - c.min) as usize;
                let col = &mut c.columns[index];
                if col.len() < 2 {
                    continue;
                }
                let mut leaves = 0;
                for j in (0..=top.min(col.len() - 2)).rev() {
                    let id = col[j];
                    let info = p.properties(id);
                    // FrostExporter reads LAYERS with a zero default, even
                    // on water. LEVEL is a separate property.
                    if (p.name(id) == "water" && info.zero_layers)
                        || (info.contains_water && info.insubstantial)
                    {
                        col[j] = ice;
                        for (level, v) in col.iter_mut().enumerate().take(top + 1).skip(j + 1) {
                            if !p.properties(*v).insubstantial {
                                break;
                            }
                            c.nbt.replace_block(c.min, c.min + level as i32, v, air);
                        }
                        break;
                    }
                    if !supports_snow(p, id) {
                        continue;
                    }
                    let above = col[j + 1];
                    if info.leaf || info.sustains_leaves {
                        if j + 1 < limit && p.properties(above).empty {
                            col[j + 1] = snow[1];
                        }
                        leaves += 1;
                        if !self.under_trees && leaves > 1 {
                            break;
                        }
                    } else {
                        if p.properties(above).empty
                            || matches!(p.state(above), "grass" | "fern")
                            || above == snow[1]
                        {
                            let n = self.thickness(d, x, y, c.min + j as i32, &mut rng);
                            if j + 1 < limit {
                                col[j + 1] = snow[n];
                            }
                        }
                        break;
                    }
                }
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
