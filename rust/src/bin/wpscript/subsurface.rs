// SPDX-License-Identifier: GPL-3.0-or-later
//! Script exporters retain native noise fields. Cross the JS boundary once
//! per column and return only placements, in descending height order.
use rquickjs::{function::Func, BigInt, Object, Result};
use worldpainter::{
    pockets::{terrain_hash, PocketField},
    resources::ResourceField,
    terrain::Terrain,
};

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set(
        "__terrainHash",
        Func::from(|ordinal: u8| terrain_hash(Terrain(ordinal))),
    )?;
    globals.set(
        "__resourceField",
        Func::from(|rows: Vec<Object>| {
            let fields = rows
                .iter()
                .map(|row| -> Result<_> {
                    Ok(ResourceField::new(
                        &row.get::<_, String>("name")?,
                        row.get::<_, BigInt>("seed")?.to_i64()?,
                        row.get("min")?,
                        row.get("max")?,
                        row.get("chance")?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok::<_, rquickjs::Error>(Func::from(
                move |x: i32, y: i32, min: i32, max: i32, value: usize| {
                    let mut hits = Vec::new();
                    if !fields.is_empty() {
                        for z in (min..=max).rev() {
                            if let Some(i) = fields
                                .iter()
                                .position(|field| field.contains(x, y, z, value))
                            {
                                hits.extend([z, i as i32]);
                            }
                        }
                    }
                    hits
                },
            ))
        }),
    )?;
    globals.set(
        "__pocketField",
        Func::from(|seed: BigInt, frequency: i32, scale: i32| {
            let field = PocketField::new(seed.to_i64()?, frequency, scale);
            Ok::<_, rquickjs::Error>(Func::from(
                move |x: i32, y: i32, min: i32, max: i32, value: u8| {
                    field.column(x, y, min, max, value).collect::<Vec<_>>()
                },
            ))
        }),
    )?;
    globals.set(
        "__pocketBackground",
        Func::from(|frequency: i32, scale: i32, width: i32, height: i32| {
            let field = PocketField::new(0, frequency, scale);
            let mut pixels = Vec::new();
            for z in (0..height).rev() {
                for x in 0..width {
                    pixels.push(if field.preview_background(x, z) {
                        0xffffff
                    } else {
                        0
                    });
                }
            }
            pixels
        }),
    )
}
