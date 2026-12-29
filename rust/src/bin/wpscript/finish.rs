// SPDX-License-Identifier: GPL-3.0-or-later
//! Native implementation of the WorldPainterSupport.finish script extension.
use super::bitmap::Bitmap;
use std::path::Path;
use wp_slope::{
    anvil::Result,
    terrain::Terrain as T,
    tile::Layer,
    world_io::{Anchor, World2},
};

fn profile(world: &mut World2, code: usize, sediment: i32) -> Result<Layer> {
    let (style, water) = (code / 64, (code % 64) as i32);
    if water == 0 || style > 2 {
        return Err(format!("Invalid water profile {code}").into());
    }
    const WATER: u8 = 9;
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
    world.terrain_cover(
        &format!("MCEM water {water}/bed {sediment}/{style}"),
        &rows,
        0xff387da6u32 as i32,
    )
}

pub fn finish(
    world: &mut World2,
    anchor: &Anchor,
    dir: &str,
    [sx, sy, sediment]: [i32; 3],
) -> Result<()> {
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
    let surfaces = [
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
    let mut profiles = [None; 256];
    let mut d = &mut world
        .dimensions
        .get_mut(anchor)
        .ok_or("missing dimension")?
        .dimension;
    for y in 0..i32::try_from(surface.height)? {
        for x in 0..i32::try_from(surface.width)? {
            let (wx, wy) = (sx.wrapping_add(x), sy.wrapping_add(y));
            let land = surface.sample(x, y) as usize;
            if land > 0 {
                let t = surfaces.get(land - 1).ok_or("invalid surface code")?;
                if let Some((tile, u, v)) = d.at_mut(wx, wy) {
                    tile.set_terrain(u, v, t.0);
                }
            }
            let code = beds.sample(x, y) as usize;
            if code == 0 {
                continue;
            }
            let slot = profiles.get_mut(code).ok_or("invalid bed code")?;
            let layer = if let Some(layer) = *slot {
                layer
            } else {
                let layer = profile(world, code, sediment)?;
                *slot = Some(layer);
                d = &mut world.dimensions.get_mut(anchor).unwrap().dimension;
                layer
            };
            d.set_value(layer, wx, wy, 1);
        }
    }
    Ok(())
}
