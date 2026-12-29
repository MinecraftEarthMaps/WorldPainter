// SPDX-License-Identifier: GPL-3.0-or-later
//! Native implementation of the WorldPainterSupport.finish script extension.
use super::bitmap::{mask_runs, Bitmap};
use std::path::Path;
use wp_slope::{
    anvil::Result,
    terrain::Terrain as T,
    tile::Layer,
    world_io::{Anchor, World2},
};

pub fn profile(world: &mut World2, code: usize, sediment: i32) -> Result<Layer> {
    let (style, water) = (code / 64, (code % 64) as i32);
    if water == 0 || style > 2 {
        return Err(format!("Invalid water profile {code}").into());
    }
    // Material.WATER is BLK_WATER, distinct from BLK_STATIONARY_WATER.
    const WATER: u8 = 8;
    const CLAY: u8 = 82;
    const SAND: u8 = 12;
    const SANDSTONE: u8 = 24;
    const GRAVEL: u8 = 13;
    const STONE: u8 = 1;
    let mut rows = vec![(WATER, water)];
    if sediment > 0 {
        if style == 0 || sediment == 1 {
            rows.push((CLAY, sediment));
        } else {
            let (cap, base) = if style == 1 {
                (SAND, SANDSTONE)
            } else {
                (GRAVEL, STONE)
            };
            rows.extend([(cap, sediment - 1), (base, 1)]);
        }
    }
    // WorldPainterSupport calls the LAYERED constructor even with no sediment.
    if rows.len() < 2 {
        return Err("Multiple rows required for LAYERED mode".into());
    }
    world.terrain_cover(
        &format!("MCEM water {water}/bed {sediment}/{style}"),
        &rows,
        0xff387da6u32 as i32,
    )
}

pub struct Finish {
    surface: Bitmap,
    beds: Bitmap,
    origin: [i32; 2],
    x: i32,
    y: i32,
}

pub fn prepare(dir: &str, origin: [i32; 2]) -> Result<Finish> {
    let load = |name: &str| {
        Bitmap::load(
            Path::new(dir).join(name).to_str().ok_or("invalid path")?,
            None,
        )
    };
    let surface = load("surface_finish.tif")?;
    let beds = load("water_profiles.tif")?;
    if (surface.width, surface.height) != (beds.width, beds.height) {
        return Err("Finishing raster dimensions disagree".into());
    }
    i32::try_from(surface.width)?;
    i32::try_from(surface.height)?;
    Ok(Finish {
        surface,
        beds,
        origin,
        x: 0,
        y: 0,
    })
}

const SURFACES: [T; 10] = [
    T::STONE,
    T::STONE,
    T::STONE,
    T::SANDSTONE,
    T::DESERT,
    T::MESA,
    T::SAND,
    T::GRAVEL,
    T::CLAY,
    T::STONE,
];

fn surface(land: i32) -> Result<Option<u8>> {
    if land <= 0 {
        return Ok(None);
    }
    Ok(Some(
        SURFACES
            .get(land as usize - 1)
            .ok_or("invalid surface code")?
            .0,
    ))
}

impl Finish {
    pub fn next(&mut self) -> Result<Option<(i32, i32, Option<u8>, i32)>> {
        while self.y < self.surface.height as i32 && self.surface.width != 0 {
            let (x, y) = (self.x, self.y);
            self.x += 1;
            if self.x == self.surface.width as i32 {
                self.x = 0;
                self.y += 1;
            }
            let land = self.surface.band(x, y, 0) as i32;
            let code = self.beds.band(x, y, 0) as i32;
            if land <= 0 && code == 0 {
                continue;
            }
            let terrain = surface(land)?;
            return Ok(Some((
                self.origin[0].wrapping_add(x),
                self.origin[1].wrapping_add(y),
                terrain,
                code,
            )));
        }
        Ok(None)
    }

    pub fn apply(
        &mut self,
        world: &mut World2,
        anchor: &Anchor,
        sediment: i32,
        changes: &mut u64,
    ) -> Result<()> {
        let mut profiles = [None; 256];
        // Resolve a tile once per nonempty span. Creating a profile mutates
        // the world registry, so reacquire that tile after its first use.
        if let Some(runs) = mask_runs([&self.surface, &self.beds], self.origin) {
            for (wx, wy, [land, beds]) in runs {
                let mut target = world
                    .dimensions
                    .get_mut(anchor)
                    .ok_or("missing dimension")?
                    .dimension
                    .at_mut(wx, wy);
                for (i, (&terrain, &code)) in land.iter().zip(beds).enumerate() {
                    if let Some(ordinal) = surface(i32::from(terrain))? {
                        if let Some((tile, u, v)) = &mut target {
                            tile.set_terrain(*u + i, *v, ordinal);
                            *changes += 1;
                        }
                    }
                    if code == 0 {
                        continue;
                    }
                    let slot = &mut profiles[usize::from(code)];
                    let layer = if let Some(layer) = *slot {
                        layer
                    } else {
                        let layer = profile(world, usize::from(code), sediment)?;
                        *slot = Some(layer);
                        target = world
                            .dimensions
                            .get_mut(anchor)
                            .ok_or("missing dimension")?
                            .dimension
                            .at_mut(wx, wy);
                        layer
                    };
                    if let Some((tile, u, v)) = &mut target {
                        *changes += u64::from(tile.write_layer_value(layer, *u + i, *v, 1));
                    }
                }
            }
            return Ok(());
        }
        let mut d = &mut world
            .dimensions
            .get_mut(anchor)
            .ok_or("missing dimension")?
            .dimension;
        while let Some((wx, wy, terrain, code)) = self.next()? {
            if let Some(t) = terrain {
                if let Some((tile, u, v)) = d.at_mut(wx, wy) {
                    tile.set_terrain(u, v, t);
                    *changes += 1;
                }
            }
            if code == 0 {
                continue;
            }
            let slot = profiles.get_mut(code as usize).ok_or("invalid bed code")?;
            let layer = if let Some(layer) = *slot {
                layer
            } else {
                let layer = profile(world, code as usize, sediment)?;
                *slot = Some(layer);
                d = &mut world.dimensions.get_mut(anchor).unwrap().dimension;
                layer
            };
            if let Some((tile, u, v)) = d.at_mut(wx, wy) {
                *changes += u64::from(tile.write_layer_value(layer, u, v, 1));
            }
        }
        Ok(())
    }
}
