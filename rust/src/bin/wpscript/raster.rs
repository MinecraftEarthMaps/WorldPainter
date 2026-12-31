// SPDX-License-Identifier: GPL-3.0-or-later
//! Immutable, single-export MC Earth Maps raster exchange. The script still uses
//! logical filenames, so normal scripts and editable projects need no changes.
use super::bitmap::{Bitmap, Samples};
use memmap2::Mmap;
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use wp_slope::anvil::Result;

#[derive(Deserialize)]
struct Index {
    width: usize,
    height: usize,
    planes: HashMap<String, (usize, usize)>,
}

struct Bank {
    index: Index,
    root: PathBuf,
    bytes: Mmap,
}
static BANK: OnceLock<Bank> = OnceLock::new();

pub fn init() -> Result<()> {
    let Some(path) = std::env::var_os("MCEM_RASTER_V1").filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let path = PathBuf::from(path);
    let index: Index = serde_json::from_reader(File::open(&path)?)?;
    let root = path.parent().ok_or("invalid raster index path")?.to_owned();
    let file = File::open(root.join("rasters.bin"))?;
    let len = usize::try_from(file.metadata()?.len())?;
    let n = index
        .width
        .checked_mul(index.height)
        .filter(|&n| n > 0 && n <= i32::MAX as usize)
        .ok_or("invalid raster dimensions")?;
    for (name, &(start, size)) in &index.planes {
        if !matches!(size, 1 | 2)
            || start % size != 0
            || start > len
            || n * size > len - start
            || super::launcher::raster_budget().is_some_and(|b| n * size > b)
        {
            return Err(format!("Invalid, truncated or over-budget mapped raster: {name}").into());
        }
    }
    // SAFETY: the parent closes the private batch file before launching this
    // host and never modifies, truncates or recycles it until the host exits.
    let bytes = unsafe { Mmap::map(&file)? };
    BANK.set(Bank { index, root, bytes })
        .map_err(|_| "duplicate raster bank")?;
    Ok(())
}

pub fn get(path: &str) -> Option<Bitmap> {
    let bank = BANK.get()?;
    let relative = Path::new(path).strip_prefix(&bank.root).ok()?.to_str()?;
    let index = &bank.index;
    let &(offset, size) = index.planes.get(&relative.replace('\\', "/"))?;
    let data = &bank.bytes[offset..offset + index.width * index.height * size];
    let samples = if size == 1 {
        Samples::U8(data.into())
    } else if cfg!(target_endian = "little") {
        Samples::U16(bytemuck::cast_slice::<_, u16>(data).into())
    } else {
        Samples::U16(
            data.chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>()
                .into(),
        )
    };
    Some(Bitmap::mapped(
        index.width,
        index.height,
        (size * 8) as u8,
        samples,
    ))
}
