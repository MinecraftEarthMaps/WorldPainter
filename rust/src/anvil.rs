// SPDX-License-Identifier: GPL-3.0-or-later
use fastnbt::{nbt, Value};
use std::{
    fs::File,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn dimension(kind: &str, settings: &str) -> Value {
    let source = if kind == "minecraft:the_end" {
        nbt!({"type":kind,"seed":42i64})
    } else {
        nbt!({"type":"minecraft:multi_noise","preset":settings})
    };
    nbt!({"type":kind,"generator":{"type":"minecraft:noise","settings":settings,"seed":42i64,"biome_source":source}})
}

pub fn level(name: &str, center: i32, y: i32, ms: i64) -> Value {
    let pos = center as f64 + 0.5;
    nbt!({"Data":{
        "DataVersion":2860,"version":19133,"LevelName":name,"MapHeight":320,"GameType":1,
        "Version":{"Id":2860,"Name":"WorldPainter","Snapshot":1i8},
        "LastPlayed":ms,"hardcore":0i8,"Difficulty":2i8,"allowCommands":0i8,
        "SpawnDimension":"minecraft:overworld","SpawnX":center,"SpawnZ":center,"SpawnY":y,
        "Player":{"SpawnX":center,"SpawnZ":center,"SpawnY":y,"SpawnForced":1i8,"Pos":[pos,y as f64,pos]},
        "BorderCenterX":0f64,"BorderCenterZ":0f64,"BorderSize":60000000f64,"BorderSizeLerpTarget":60000000f64,
        "BorderSizeLerpTime":0i64,"BorderWarningTime":15f64,"BorderSafeZone":5f64,
        "BorderWarningBlocks":5f64,"BorderDamagePerBlock":0.2f32 as f64,
        "WorldGenSettings":{"seed":42i64,"generate_features":1i8,"dimensions":{
            "minecraft:overworld":dimension("minecraft:overworld","minecraft:overworld"),
            "minecraft:the_nether":dimension("minecraft:the_nether","minecraft:nether"),
            "minecraft:the_end":dimension("minecraft:the_end","minecraft:end")
        }}
    }})
}

pub fn region(
    dir: &Path,
    n: usize,
    rx: usize,
    rz: usize,
    seconds: u32,
    mut chunk: impl FnMut(usize, usize) -> Result<Vec<u8>>,
) -> Result<()> {
    let mut out = BufWriter::new(File::create(dir.join(format!("r.{rx}.{rz}.mca")))?);
    let mut header = [0u8; 8192];
    out.write_all(&header)?;
    let mut offset = 2u32;
    for z in rz * 32..((rz + 1) * 32).min(n / 16) {
        for x in rx * 32..((rx + 1) * 32).min(n / 16) {
            let bytes = chunk(x, z)?;
            let sectors = u8::try_from((bytes.len() + 5).div_ceil(4096))?;
            let i = (x % 32 + 32 * (z % 32)) * 4;
            header[i..i + 4].copy_from_slice(&((offset << 8) | sectors as u32).to_be_bytes());
            header[4096 + i..4100 + i].copy_from_slice(&seconds.to_be_bytes());
            out.write_all(&(bytes.len() as u32 + 1).to_be_bytes())?;
            out.write_all(&[2])?;
            out.write_all(&bytes)?;
            out.write_all(&[0; 4096][..sectors as usize * 4096 - bytes.len() - 5])?;
            offset += sectors as u32;
        }
    }
    out.seek(SeekFrom::Start(0))?;
    out.write_all(&header)?;
    out.flush()?;
    Ok(())
}
