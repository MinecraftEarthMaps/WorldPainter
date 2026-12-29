// SPDX-License-Identifier: GPL-3.0-or-later
//! Minecraft 1.18 Anvil export for a dense height raster with enclosed lakes.
use fastnbt::{nbt, ByteArray, LongArray, Value};
use flate2::{
    write::{GzEncoder, ZlibEncoder},
    Compression,
};
use std::{
    env,
    fs::{self, File},
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn dimension(kind: &str, settings: &str) -> Value {
    let source = if kind == "minecraft:the_end" {
        nbt!({"type":kind,"seed":42i64})
    } else {
        nbt!({"type":"minecraft:multi_noise","preset":settings})
    };
    nbt!({"type":kind,"generator":{"type":"minecraft:noise","settings":settings,"seed":42i64,"biome_source":source}})
}

fn level(center: i32, y: i32, ms: i64) -> Value {
    let pos = center as f64 + 0.5;
    nbt!({"Data":{
        "DataVersion":2860,"version":19133,"LevelName":"Island","MapHeight":320,"GameType":1,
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

#[derive(Clone, Copy)]
enum Block {
    Air,
    Stone,
    Bedrock,
    Sand,
    Grass,
    Dirt,
    Water,
}
impl Block {
    fn state(self) -> Value {
        use Block::*;
        let name = match self {
            Air => "air",
            Stone => "stone",
            Bedrock => "bedrock",
            Sand => "sand",
            Dirt => "dirt",
            Grass => return nbt!({"Name":"minecraft:grass_block","Properties":{"snowy":"false"}}),
            Water => return nbt!({"Name":"minecraft:water","Properties":{"level":"0"}}),
        };
        nbt!({"Name":format!("minecraft:{name}")})
    }
}

fn column(h: i32, y: i32) -> (Block, u8) {
    use Block::*;
    if y > h {
        return if y > 62 {
            (Air, 15)
        } else {
            (Water, (y - 47).max(0) as u8)
        };
    }
    let b = match (y, h) {
        (-64, _) => Bedrock,
        _ if y <= h - 3 => Stone,
        (_, ..=64) => Sand,
        (_, 65..=87) if y == h => Grass,
        (_, 65..=87) => Dirt,
        _ => Stone,
    };
    (b, 0)
}

fn section(heights: &[u8; 256], sy: i8, min: i32) -> Value {
    let mut palette = Vec::new();
    let mut ids = [-1i64; 7];
    let mut packed = vec![0i64; 256];
    let mut sky = vec![0i8; 2048];
    let base = sy as i32 * 16;
    if sy > -4 && base + 15 <= min - 3 {
        palette.push(Block::Stone.state());
    } else {
        for i in 0..4096 {
            let (block, light) = column(heights[i % 256] as i32, base + (i / 256) as i32);
            let id = &mut ids[block as usize];
            if *id < 0 {
                *id = palette.len() as i64;
                palette.push(block.state());
            }
            packed[i / 16] |= *id << ((i % 16) * 4);
            sky[i / 2] |= (light << ((i % 2) * 4)) as i8;
        }
    }
    // Match WorldPainter, including the zero-filled array for a uniform palette.
    let states = nbt!({"palette":palette,"data":LongArray::new(packed)});
    let mut section =
        nbt!({"Y":sy,"block_states":states,"biomes":{"palette":["minecraft:plains"]}});
    // An absent array above the highest light section means full sunlight.
    // A solid section ending exactly at the surface must explicitly store zero.
    if sky.iter().any(|&v| v != 0) || heights.iter().all(|&h| h as i32 == base + 15) {
        if let Value::Compound(ref mut fields) = section {
            fields.insert("SkyLight".into(), Value::ByteArray(ByteArray::new(sky)));
        }
    }
    section
}

fn chunk(data: &[u8], n: usize, x: usize, z: usize) -> Result<Vec<u8>> {
    let h = std::array::from_fn(|i| data[(z * 16 + i / 16) * n + x * 16 + i % 16]);
    let min = *h.iter().min().unwrap() as i32;
    let top = (*h.iter().max().unwrap()).max(62) / 16;
    let sections: Vec<_> = (-4..=top as i8).map(|sy| section(&h, sy, min)).collect();
    let tag = nbt!({"DataVersion":2860,"xPos":x as i32,"zPos":z as i32,"yPos":-4,
        "Status":"full","isLightOn":1i8,"LastUpdate":0i64,"InhabitedTime":0i64,
        "Heightmaps":{},"block_entities":[],"fluid_ticks":[],"sections":sections});
    let mut zip = ZlibEncoder::new(Vec::new(), Compression::default());
    zip.write_all(&fastnbt::to_bytes(&tag)?)?;
    Ok(zip.finish()?)
}

fn region(dir: &Path, data: &[u8], n: usize, rx: usize, rz: usize, seconds: u32) -> Result<()> {
    let mut out = BufWriter::new(File::create(dir.join(format!("r.{rx}.{rz}.mca")))?);
    let mut header = [0u8; 8192];
    out.write_all(&header)?;
    let mut offset = 2u32;
    for z in rz * 32..((rz + 1) * 32).min(n / 16) {
        for x in rx * 32..((rx + 1) * 32).min(n / 16) {
            let bytes = chunk(data, n, x, z)?;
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

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: wp-export heights.u8 output-parent".into());
    }
    let data = fs::read(&args[1])?;
    let n = data.len().isqrt();
    if n == 0 || n * n != data.len() || !n.is_multiple_of(128) {
        return Err("expected square u8 raster, side divisible by 128".into());
    }
    if (0..n).any(|i| {
        [i, n * n - 1 - i, i * n, i * n + n - 1]
            .iter()
            .any(|&j| data[j] < 62)
    }) {
        return Err("open water at world boundary is unsupported".into());
    }
    let dir = Path::new(&args[2]).join("Island");
    fs::create_dir_all(&args[2])?;
    fs::create_dir(&dir)?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    fs::create_dir(dir.join("region"))?;
    fs::create_dir(dir.join("entities"))?;
    for rz in 0..n.div_ceil(512) {
        for rx in 0..n.div_ceil(512) {
            region(&dir.join("region"), &data, n, rx, rz, (ms / 1000) as u32)?;
        }
    }
    let y = data[(n / 2) * n + n / 2].max(62) as i32 + 1;
    let mut zip = GzEncoder::new(File::create(dir.join("level.dat"))?, Compression::default());
    zip.write_all(&fastnbt::to_bytes(&level((n / 2) as i32, y, ms))?)?;
    zip.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_surface_on_section_boundary_is_dark() {
        let Value::Compound(top) = section(&[79; 256], 4, 79) else {
            panic!()
        };
        assert_eq!(
            top["SkyLight"],
            Value::ByteArray(ByteArray::new(vec![0; 2048]))
        );
        let Value::Compound(lower) = section(&[80; 256], 4, 80) else {
            panic!()
        };
        assert!(!lower.contains_key("SkyLight"));
    }

    #[test]
    fn topsoil_water_and_light() {
        assert!(matches!(column(65, 65), (Block::Grass, 0)));
        assert!(matches!(column(65, 63), (Block::Dirt, 0)));
        assert!(matches!(column(65, 62), (Block::Stone, 0)));
        assert!(matches!(column(55, 55), (Block::Sand, 0)));
        assert!(matches!(column(55, 56), (Block::Water, 9)));
        assert!(matches!(column(55, 62), (Block::Water, 15)));
        assert!(matches!(column(55, 63), (Block::Air, 15)));
        assert!(matches!(column(88, 88), (Block::Stone, 0)));
        assert!(matches!(column(88, -64), (Block::Bedrock, 0)));
    }
}
