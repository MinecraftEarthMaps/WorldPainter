// SPDX-License-Identifier: GPL-3.0-or-later
use fastnbt::{nbt, Value};
use std::{
    fs::File,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(crate) fn dimension(kind: &str, preset: &str, settings: &str, seed: i64) -> Value {
    let source = if preset == "minecraft:end" {
        nbt!({"type":"minecraft:the_end","seed":seed})
    } else {
        nbt!({"type":"minecraft:multi_noise","preset":preset})
    };
    nbt!({"type":kind,"generator":{"type":"minecraft:noise","settings":settings,"seed":seed,"biome_source":source}})
}

pub fn level(name: &str, spawn: [i32; 3], ms: i64) -> Value {
    level_settings(name, spawn, ms, None)
}

pub fn mcem_level(name: &str, spawn: [i32; 3], ms: i64, seed: i64) -> Value {
    level_settings(name, spawn, ms, Some(seed))
}

fn level_settings(name: &str, [x, y, z]: [i32; 3], ms: i64, mcem_seed: Option<i64>) -> Value {
    let mcem = mcem_seed.is_some();
    let seed = mcem_seed.unwrap_or(42);
    // The 1.20.5 WorldPainter platform still emits 1.18 chunk data.
    let version = if mcem { 3837 } else { 2860 };
    let (settings, overworld_seed) = if mcem {
        ("minecraft:large_biomes", 27594263i64)
    } else {
        ("minecraft:overworld", seed)
    };
    let mut tag = nbt!({"Data":{
        "DataVersion":version,"version":19133,"LevelName":name,"MapHeight":320,"GameType":1,
        "Version":{"Id":version,"Name":"WorldPainter","Snapshot":(crate::is_snapshot() as i8)},
        "LastPlayed":ms,"hardcore":0i8,"Difficulty":2i8,"allowCommands":(mcem as i8),
        "SpawnDimension":"minecraft:overworld","SpawnX":x,"SpawnZ":z,"SpawnY":y,
        "Player":{"SpawnX":x,"SpawnZ":z,"SpawnY":y,"SpawnForced":1i8,"Pos":[x as f64+0.5,y as f64,z as f64+0.5]},
        "BorderCenterX":0f64,"BorderCenterZ":0f64,"BorderSize":60000000f64,"BorderSizeLerpTarget":60000000f64,
        "BorderSizeLerpTime":0i64,"BorderWarningTime":15f64,"BorderSafeZone":5f64,
        "BorderWarningBlocks":5f64,"BorderDamagePerBlock":0.2f32 as f64,
        "WorldGenSettings":{"seed":seed,"generate_features":((!mcem) as i8),"dimensions":{
            "minecraft:overworld":dimension("minecraft:overworld","minecraft:overworld",settings,overworld_seed),
            "minecraft:the_nether":dimension("minecraft:the_nether","minecraft:nether","minecraft:nether",seed),
            "minecraft:the_end":dimension("minecraft:the_end","minecraft:end","minecraft:end",seed)
        }}
    }});
    if mcem {
        if let Value::Compound(root) = &mut tag {
            if let Some(Value::Compound(data)) = root.get_mut("Data") {
                data.remove("SpawnDimension");
            }
        }
    }
    tag
}

/// Write only present chunks. The encoder returns zlib-compressed NBT at absolute chunk coordinates.
pub fn sparse_region(
    dir: &Path,
    coords: [i32; 2],
    seconds: u32,
    encode: impl FnMut(i32, i32) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    region_file(dir, coords, seconds, false, encode)
}

pub(crate) fn region_file(
    dir: &Path,
    [rx, rz]: [i32; 2],
    seconds: u32,
    mcregion: bool,
    mut encode: impl FnMut(i32, i32) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    let ox = rx.checked_mul(32).ok_or("region overflow")?;
    let oz = rz.checked_mul(32).ok_or("region overflow")?;
    let mut file = None;
    let mut header = [0u8; 8192];
    let mut offset = 2u32;
    for z in oz..=oz + 31 {
        for x in ox..=ox + 31 {
            let Some(bytes) = encode(x, z)? else { continue };
            // RegionFile.write reserves another sector on exact boundaries.
            // The low byte of a location entry holds the entire sector count.
            let sectors = u8::try_from((bytes.len() + 5) / 4096 + 1).map_err(|_| {
                format!("chunk ({x}, {z}) exceeds WorldPainter's 255-sector limit ({} compressed bytes)", bytes.len())
            })?;
            if file.is_none() {
                let ext = if mcregion { "mcr" } else { "mca" };
                let mut out = BufWriter::new(File::create(dir.join(format!("r.{rx}.{rz}.{ext}")))?);
                out.write_all(&header)?;
                file = Some(out);
            }
            let out = file.as_mut().unwrap();
            let i = (x.rem_euclid(32) + 32 * z.rem_euclid(32)) as usize * 4;
            header[i..i + 4].copy_from_slice(&((offset << 8) | sectors as u32).to_be_bytes());
            header[4096 + i..4100 + i].copy_from_slice(&seconds.to_be_bytes());
            out.write_all(&(bytes.len() as u32 + 1).to_be_bytes())?;
            out.write_all(&[2])?;
            out.write_all(&bytes)?;
            out.write_all(&[0; 4096][..sectors as usize * 4096 - bytes.len() - 5])?;
            offset += sectors as u32;
        }
    }
    if let Some(mut out) = file {
        out.seek(SeekFrom::Start(0))?;
        out.write_all(&header)?;
        out.flush()?;
    }
    Ok(())
}

/// Write a rectangle of chunks, clipping each region to the input window.
pub fn regions(
    dir: &Path,
    [x0, z0]: [i32; 2],
    [width, depth]: [usize; 2],
    seconds: u32,
    mut chunk: impl FnMut(usize, usize) -> Result<Vec<u8>>,
) -> Result<()> {
    let x1 = x0.checked_add(width.try_into()?).ok_or("chunk overflow")?;
    let z1 = z0.checked_add(depth.try_into()?).ok_or("chunk overflow")?;
    if width == 0 || depth == 0 {
        return Err("empty window".into());
    }
    for rz in z0.div_euclid(32)..=(z1 - 1).div_euclid(32) {
        for rx in x0.div_euclid(32)..=(x1 - 1).div_euclid(32) {
            sparse_region(dir, [rx, rz], seconds, |x, z| {
                if (x0..x1).contains(&x) && (z0..z1).contains(&z) {
                    chunk((x - x0) as usize, (z - z0) as usize).map(Some)
                } else {
                    Ok(None)
                }
            })?;
        }
    }
    Ok(())
}

#[test]
fn clipped_signed_regions() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("wp-region-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let mut seen = vec![];
    regions(&dir, [-1, -1], [3, 2], 123, |x, z| {
        seen.push((x, z));
        Ok(vec![x as u8, z as u8])
    })?;
    seen.sort();
    assert_eq!(seen, [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]);
    for (x, z) in seen {
        let (cx, cz) = (x as i32 - 1, z as i32 - 1);
        let file = std::fs::read(dir.join(format!("r.{}.{}.mca", cx >> 5, cz >> 5)))?;
        let slot = (((cz & 31) * 32 + (cx & 31)) * 4) as usize;
        let entry = u32::from_be_bytes(file[slot..slot + 4].try_into()?);
        let pos = (entry >> 8) as usize * 4096;
        assert_eq!(&file[pos + 4..pos + 7], &[2, x as u8, z as u8]);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
