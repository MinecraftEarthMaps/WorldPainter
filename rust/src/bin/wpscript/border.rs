// SPDX-License-Identifier: GPL-3.0-or-later
//! Adapt the native border floor to WPCore chunk and tile callbacks.
use rquickjs::{function::Func, prelude::List, BigInt, Function, Object, Result};
use std::rc::Rc;
use worldpainter::{
    border::{BorderBlock, BorderFloor},
    perlin::PerlinNoise,
};

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__biomeInfo", include_str!("biome_info.tsv"))?;
    globals.set(
        "__borderFloor",
        Func::from(
            |seed: BigInt, level: i32, min: i32, max: i32, bottomless: bool| {
                let floor = BorderFloor::new(level);
                let noise = Rc::new(PerlinNoise::new(seed.to_i64()?));
                let tile_noise = noise.clone();
                Ok::<_, rquickjs::Error>(List((
                    Func::from(move |x: i32, y: i32| floor.height(&tile_noise, x, y)),
                    Func::from(
                        move |x: i32, y: i32, depth: Function, write: Function| -> Result<()> {
                            let surface = floor.surface(&noise, x, y);
                            let depth = depth.call((x, y, surface))?;
                            for (z, block) in floor.blocks(min, max, bottomless, surface, depth) {
                                let key = match block {
                                    BorderBlock::Bedrock => "bedrock",
                                    BorderBlock::Fluid => "fluid",
                                    BorderBlock::Subsurface => "subsurface",
                                    BorderBlock::Beaches => "beaches",
                                };
                                write.call::<_, ()>((z, key, surface))?;
                            }
                            Ok(())
                        },
                    ),
                )))
            },
        ),
    )
}
