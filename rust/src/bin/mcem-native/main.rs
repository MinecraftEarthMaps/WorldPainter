// SPDX-License-Identifier: GPL-3.0-or-later
//! Single-region vanilla MC Earth Maps raster exporter. All y indices start at -64.
mod light;
mod trees;
use fastnbt::{nbt, LongArray, Value};
use flate2::{
    write::{GzEncoder, ZlibEncoder},
    Compression,
};
use std::{
    fs::{self, File},
    io::{BufReader, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tiff::decoder::{Decoder, DecodingResult};
use wp_slope::anvil::{self, Result};
const N: usize = 512;
const H: usize = 384;
const SEA: usize = 126;
const AIR: u16 = 0;
const DIRT: u16 = 2;
const GRASS: u16 = 3;
const WATER: u16 = 4;
const STONE: u16 = 5;
const SAND: u16 = 6;
const GRAVEL: u16 = 7;
const CLAY: u16 = 8;
const SANDSTONE: u16 = 9;
type Column = [u16; H];

fn raster(path: &Path) -> Result<Vec<u16>> {
    let mut d = Decoder::new(BufReader::new(
        File::open(path).map_err(|e| format!("{}: {e}", path.display()))?,
    ))?;
    if d.dimensions()? != (N as u32, N as u32) {
        return Err("expected one 512x512 region".into());
    }
    let v = match d.read_image()? {
        DecodingResult::U8(v) => v.into_iter().map(u16::from).collect(),
        DecodingResult::U16(v) => v,
        _ => return Err("expected unsigned grayscale TIFF".into()),
    };
    if v.len() != N * N {
        return Err("expected one sample per pixel".into());
    }
    Ok(v)
}

struct Map {
    columns: Vec<Column>,
    heights: Vec<usize>,
    habitat: Vec<u16>,
    biomes: Vec<u16>,
    palette: Vec<Value>,
}
fn insert(tag: &mut Value, k: &str, v: Value) {
    if let Value::Compound(m) = tag {
        m.insert(k.into(), v);
    }
}
fn state(name: &str) -> Value {
    let (id, props) = name.split_once('[').unwrap_or((name, ""));
    let mut tag = nbt!({"Name":format!("minecraft:{}",id.trim_start_matches("minecraft:"))});
    if !props.is_empty() {
        let mut p = nbt!({});
        for attr in props.trim_end_matches(']').split(',') {
            let (k, v) = attr.split_once('=').expect("property");
            insert(&mut p, k, Value::String(v.into()));
        }
        insert(&mut tag, "Properties", p);
    }
    tag
}

fn snowy(b: u16) -> u16 {
    match b {
        1 | 252 => 12,
        4 | 5 | 27 | 32 | 132 | 155 | 160 => 30,
        6 | 29 => 250,
        7 => 11,
        16 => 26,
        _ => b,
    }
}
fn biome(id: u16) -> Result<Value> {
    let name = match id {
        0 => "ocean",
        1 => "plains",
        3 => "windswept_hills",
        4 => "forest",
        5 => "taiga",
        6 => "swamp",
        7 => "river",
        11 => "frozen_river",
        12 => "snowy_plains",
        16 => "beach",
        26 => "snowy_beach",
        27 => "birch_forest",
        29 => "dark_forest",
        30 => "snowy_taiga",
        32 => "old_growth_pine_taiga",
        34 => "windswept_forest",
        46 => "cold_ocean",
        132 => "flower_forest",
        155 => "old_growth_birch_forest",
        160 => "old_growth_spruce_taiga",
        250 => "grove",
        252 => "meadow",
        _ => return Err(format!("unsupported biome {id}").into()),
    };
    Ok(Value::String(format!("minecraft:{name}")))
}
fn prevalent(ids: impl Iterator<Item = u16>) -> u16 {
    let mut counts = [0u8; 256];
    let mut best = 0;
    for id in ids {
        let i = id as usize;
        counts[i] += 1;
        if counts[i] == 8 {
            return id;
        }
        if counts[i] > counts[best] || (counts[i] == counts[best] && i < best) {
            best = i
        }
    }
    best as u16
}

impl Map {
    fn load(dir: &Path) -> Result<Self> {
        let read = |name: &str| raster(&dir.join(format!("{name}.tif")));
        let heights: Vec<_> = read("dem_modified")?.into_iter().map(usize::from).collect();
        let mut habitat = vec![1; N * N];
        for (mask, id) in [
            ("forest", 4),
            ("birch_forest", 27),
            ("old_growth_birch_forest", 155),
            ("dark_forest", 29),
            ("meadow", 252),
            ("plains", 1),
            ("swamp", 6),
            ("taiga", 5),
            ("old_growth_pine_taiga", 32),
            ("old_growth_spruce_taiga", 160),
            ("windswept_hills", 3),
        ] {
            for (b, m) in habitat
                .iter_mut()
                .zip(read(&format!("biomes/{mask}_biome"))?)
            {
                if m != 0 {
                    *b = id
                }
            }
        }
        let optional = |name: &str| {
            if dir.join(format!("{name}.tif")).exists() {
                read(name)
            } else {
                Ok(vec![0; N * N])
            }
        };
        let expanded = optional("expanded_surface_biomes")?;
        let snow = read("snow_height")?;
        let ocean = read("base_ocean_mask")?;
        let temperature = read("sea_temperature_classes")?;
        let river = read("landmask_waterpland_water1")?;
        let beach = read("beaches_osm_mask")?;
        let meadow = read("meadow_osm_mask")?;
        let bare = read("biomes/bare_biome_shrub")?;
        let wood = read("wood_polygons_osm_mask")?;
        let roads = optional("roads_osm_mask")?;
        let buildings = optional("buildings_mask_osm_mask")?;
        let finish = read("surface_finish")?;
        let profiles = read("water_profiles")?;
        let mut columns = vec![[AIR; H]; N * N];
        let mut biomes = Vec::with_capacity(N * N);
        for (i, c) in columns.iter_mut().enumerate() {
            let h = heights[i];
            if !(5..H - 2).contains(&h) {
                return Err("terrain outside build range".into());
            }
            let b = &mut habitat[i];
            for (mask, id) in [
                (meadow[i], 252),
                (wood[i], 132),
                (beach[i], 16),
                (river[i], if h <= SEA { 0 } else { 7 }),
                (ocean[i], 0),
                (expanded[i], expanded[i]),
            ] {
                if mask != 0 {
                    *b = id
                }
            }
            if *b >= 255 {
                return Err("invalid biome".into());
            }
            biomes.push(if *b == 0 && temperature[i] == 1 {
                46
            } else if snow[i] != 0 {
                snowy(*b)
            } else {
                *b
            });
            c[0] = 1;
            c[1..=h].fill(DIRT);
            let mut top = match finish[i] {
                0 if beach[i] != 0 => SAND,
                0 if bare[i] != 0 || h < SEA => DIRT,
                0 => GRASS,
                1..=3 | 10 => STONE,
                7 => SAND,
                8 => GRAVEL,
                9 => CLAY,
                _ => return Err("unsupported finish".into()),
            };
            if buildings[i] != 0 {
                top = 11
            }
            if top == GRASS {
                c[h] = top
            } else {
                c[h - 4..=h].fill(top)
            }
            if roads[i] != 0 && buildings[i] == 0 {
                c[h] = 10
            }
            if h < SEA {
                c[h + 1..=SEA].fill(WATER)
            }
            let code = profiles[i] as usize;
            if code != 0 {
                let depth = code % 64;
                if depth == 0 || code >= 192 || h < depth + 3 {
                    return Err("invalid water profile".into());
                }
                let bed = h - depth;
                c[bed + 1..=h].fill(WATER);
                c[bed - 2..=bed].copy_from_slice(
                    &[[CLAY; 3], [SANDSTONE, SAND, SAND], [STONE, GRAVEL, GRAVEL]][code / 64],
                );
            }
        }
        let palette = [
            "air",
            "bedrock",
            "dirt",
            "grass_block[snowy=false]",
            "water[level=0]",
            "stone",
            "sand",
            "gravel",
            "clay",
            "sandstone",
            "black_concrete",
            "quartz_bricks",
        ]
        .map(state)
        .to_vec();
        Ok(Self {
            columns,
            heights,
            habitat,
            biomes,
            palette,
        })
    }
    fn chunk(&self, x: usize, z: usize, sky: &[[u8; H]]) -> Result<Vec<u8>> {
        let start = z * 16 * N + x * 16;
        let cols: [&Column; 256] =
            std::array::from_fn(|i| &self.columns[start + i / 16 * N + i % 16]);
        let mut cells = Vec::new();
        for dz in (0..16).step_by(4) {
            for dx in (0..16).step_by(4) {
                cells.push(prevalent(
                    (0..16).map(|j| self.biomes[start + (dz + j % 4) * N + dx + j / 4]),
                ));
            }
        }
        let biomes = packed(cells.repeat(4), 1, biome)?;
        let mut sections = Vec::new();
        let mut ticks = Vec::new();
        for sy in 0..24 {
            let blocks = packed(
                (0..4096).map(|j| cols[j % 256][sy * 16 + j / 256]),
                4,
                |i| Ok(self.palette[i as usize].clone()),
            )?;

            for (j, col) in cols.iter().enumerate() {
                let i = start + j / 16 * N + j % 16;
                for h in sy * 16..sy * 16 + 16 {
                    if col[h] != WATER {
                        continue;
                    }
                    let mut exposed = false;
                    neighbors(i, h, |p, y| {
                        if y <= h && self.columns[p][y] == AIR {
                            exposed = true
                        }
                    });
                    if exposed {
                        ticks.push(nbt!({"i":"minecraft:water","x":(i%N) as i32,"y":h as i32-64,"z":(i/N) as i32,"t":((i*31+h)%30+1) as i32,"p":0}));
                    }
                }
            }
            sections.push(nbt!({"Y":(sy as i8-4),"block_states":blocks,"biomes":biomes.clone(),"SkyLight":light::section(sky,start,sy)}));
        }
        let tag = nbt!({"DataVersion":2860,"xPos":x as i32,"zPos":z as i32,"yPos":-4,"Status":"full","isLightOn":1i8,"LastUpdate":0i64,"InhabitedTime":0i64,"Heightmaps":{},"block_entities":[],"fluid_ticks":ticks,"sections":sections});
        let mut zip = ZlibEncoder::new(Vec::new(), Compression::default());
        zip.write_all(&fastnbt::to_bytes(&tag)?)?;
        Ok(zip.finish()?)
    }
    fn save(&self, out: &Path) -> Result<()> {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        let region = out.join("region");
        fs::create_dir_all(&region)?;
        let sky = self.skylight();
        anvil::region(&region, N, 0, 0, (ms / 1000) as u32, |x, z| {
            self.chunk(x, z, &sky)
        })?;
        let mut zip = GzEncoder::new(File::create(out.join("level.dat"))?, Compression::default());
        let y = self.columns[N * N / 2 + N / 2]
            .iter()
            .rposition(|&v| v != AIR)
            .unwrap();
        zip.write_all(&fastnbt::to_bytes(&anvil::level(
            "dem_modified",
            256,
            y as i32 - 63,
            ms,
        ))?)?;
        zip.finish()?;
        Ok(())
    }
}
fn packed(
    ids: impl IntoIterator<Item = u16>,
    min: u32,
    lookup: impl Fn(u16) -> Result<Value>,
) -> Result<Value> {
    let mut palette = vec![];
    let mut indices = Vec::new();
    for id in ids {
        let idx = palette.iter().position(|&v| v == id).unwrap_or_else(|| {
            palette.push(id);
            palette.len() - 1
        });
        indices.push(idx)
    }
    let bits = min.max(usize::BITS - (palette.len() - 1).leading_zeros()) as usize;
    let values = palette
        .into_iter()
        .map(lookup)
        .collect::<Result<Vec<_>>>()?;
    let uniform = values.len() == 1;
    let mut tag = nbt!({"palette":values});
    if !uniform {
        let data = Value::LongArray(LongArray::new(
            indices
                .chunks(64 / bits)
                .map(|part| {
                    part.iter()
                        .enumerate()
                        .fold(0i64, |word, (i, &v)| word | ((v as i64) << (i * bits)))
                })
                .collect(),
        ));
        insert(&mut tag, "data", data);
    }
    Ok(tag)
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 {
        return Err("usage: mcem-native INPUTS WORLD TREE_ROOT SPECS".into());
    }
    let mut map = Map::load(Path::new(&args[0]))?;
    map.trees(Path::new(&args[0]), Path::new(&args[2]), &args[3])?;
    map.save(Path::new(&args[1]))
}
#[test]
fn ties() {
    assert_eq!(prevalent([30; 8].into_iter().chain([12; 8])), 30);
    assert_eq!(prevalent([30, 12, 30, 12].into_iter()), 12)
}

fn neighbors(i: usize, h: usize, mut visit: impl FnMut(usize, usize)) {
    if !i.is_multiple_of(N) {
        visit(i - 1, h)
    }
    if i % N < N - 1 {
        visit(i + 1, h)
    }
    if i >= N {
        visit(i - N, h)
    }
    if i < N * N - N {
        visit(i + N, h)
    }
    if h > 0 {
        visit(i, h - 1)
    }
    if h < H - 1 {
        visit(i, h + 1)
    }
}

#[test]
fn no_row_wrap_and_cross_chunk_neighbors() {
    let mut seen = vec![];
    neighbors(N - 1, 0, |i, y| seen.push((i, y)));
    assert_eq!(seen, [(N - 2, 0), (2 * N - 1, 0), (N - 1, 1)]);
    neighbors(15, H - 1, |i, y| seen.push((i, y)));
    assert!(seen.contains(&(16, H - 1)));
    assert!(!seen.contains(&(15, H)));
}

#[test]
fn five_bit_indices_do_not_cross_words() {
    let Value::Compound(p) = packed(0..17, 4, |v| Ok(Value::Int(v as i32))).unwrap() else {
        panic!()
    };
    let Value::LongArray(data) = &p["data"] else {
        panic!()
    };
    assert_eq!(data.len(), 2);
    assert_eq!(data[0] >> 55, 11);
    assert_eq!(data[1] & 31, 12);
    assert_eq!(data[1] >> 20, 16);
}
