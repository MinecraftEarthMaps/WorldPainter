// SPDX-License-Identifier: GPL-3.0-or-later
//! MinecraftWorldObject's block array. Identical columns share the reset
//! pattern until first write. Palette slot zero denotes null, one denotes AIR.
use super::host::Host;
use rquickjs::{function::Func, prelude::List, Ctx, Object};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use wp_slope::{
    anvil::Result,
    world_io::{
        script_objects::{Edit, ScriptModel},
        scripted::{GenericObject, Material},
    },
};

#[derive(Default)]
struct Blocks {
    base: Vec<u32>,
    changed: HashMap<(i32, i32), Vec<u32>>,
}
impl Blocks {
    fn column(&self, x: i32, y: i32) -> &[u32] {
        self.changed.get(&(x, y)).unwrap_or(&self.base)
    }

    fn set(&mut self, x: i32, y: i32, z: usize, value: u32) {
        if self.column(x, y)[z] != value {
            self.changed
                .entry((x, y))
                .or_insert_with(|| self.base.clone())[z] = value;
        }
    }
}

// Only palette entries and metadata cross the script boundary. Preserve
// object identity and update registered wrappers if the volume changes.
fn sync(data: &Blocks, host: &mut Host, metadata: &str) -> Result<String> {
    let (name, size, offset, palette, index): (
        String,
        [i32; 3],
        [i32; 3],
        Vec<Option<Material>>,
        Option<usize>,
    ) = serde_json::from_str(metadata)?;
    let [w, l, h] = size;
    if w <= 0 || l <= 0 || h as usize != data.base.len() || h == 0 {
        return Err("invalid volume dimensions".into());
    }
    let len = w
        .checked_mul(l)
        .and_then(|n| n.checked_mul(h))
        .ok_or("volume too large")? as usize;
    let palette: Vec<_> = palette
        .into_iter()
        .map(|entry| entry.map(std::sync::Arc::new))
        .collect();
    let mut blocks = Vec::new();
    blocks.try_reserve_exact(len)?;
    blocks.resize(len, None);
    for x in 0..w {
        for y in 0..l {
            for (z, &key) in data.column(x, y).iter().enumerate() {
                blocks[(x + w * (y + l * z as i32)) as usize] = palette
                    .get(key as usize)
                    .ok_or("invalid volume material")?
                    .clone();
            }
        }
    }
    let obj = GenericObject {
        name,
        size,
        offset,
        blocks,
        ..Default::default()
    };
    if let Some(id) = index {
        host.edit_model(id, Edit::Volume(Box::new(obj)))?;
        Ok(String::new())
    } else {
        Ok(host
            .add_model(ScriptModel::volume(obj)?)
            .to_string())
    }
}

pub fn register(globals: &Object, host: Rc<RefCell<Host>>) -> rquickjs::Result<()> {
    globals.set(
        "__blockVolume",
        Func::from(move |height: usize| {
            let host = host.clone();
            let snapshot = Rc::new(RefCell::new(Blocks::default()));
            let blocks = snapshot.clone();
            let (read, write, scan) = (blocks.clone(), blocks.clone(), blocks.clone());
            List((
                Func::from(move |ctx: Ctx, bottom: Vec<u32>| {
                    if bottom.len() > height {
                        return Err(rquickjs::Exception::throw_range(
                            &ctx,
                            "Lowest blocks exceed volume height",
                        ));
                    }
                    let mut data = blocks.borrow_mut();
                    data.base.clear();
                    data.base.try_reserve(height).map_err(|_| {
                        rquickjs::Exception::throw_range(&ctx, "Invalid volume height")
                    })?;
                    data.base.extend(bottom);
                    data.base.resize(height, 1);
                    data.changed.clear();
                    Ok(())
                }),
                Func::from(move |x: i32, y: i32, z: usize| {
                    read.borrow().column(x, y).get(z).copied()
                }),
                Func::from(move |x: i32, y: i32, z: usize, value: u32| {
                    let mut data = write.borrow_mut();
                    if z < data.base.len() {
                        data.set(x, y, z, value);
                    }
                }),
                // MinecraftWorldObject counts explicit AIR. Chunk ignores it.
                Func::from(move |x: i32, y: i32, skip_air: bool| {
                    scan.borrow()
                        .column(x, y)
                        .iter()
                        .rposition(|&id| id > u32::from(skip_air))
                }),
                Func::from(move |ctx: Ctx, metadata: String| {
                    sync(&snapshot.borrow(), &mut host.borrow_mut(), &metadata)
                        .map_err(|e| rquickjs::Exception::throw_message(&ctx, &e.to_string()))
                }),
            ))
        }),
    )
}
