// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
const MATERIAL_SEED: i64 = 0x688b2af137c77e0c;
#[derive(Clone)]
pub(super) struct Carve {
    floor: Option<MixedMaterial>,
    wall: Option<MixedMaterial>,
    roof: Option<MixedMaterial>,
    fill: MixedMaterial,
    flood: i32,
    flowing: [crate::chunk_factory::MaterialId; 2],
    lava: bool,
    remove: bool,
    biome: Option<u8>,
    volume_biomes: bool,
}
impl Carve {
    pub fn load(
        s: &Stream,
        h: Handle,
        seed: i64,
        custom: bool,
        version: i32,
        p: &mut NamedPalette,
    ) -> Result<Self> {
        let mut material = |key: &str| {
            let m = s.reference(h, key);
            (m != Handle::default())
                .then(|| MixedMaterial::load(s, m, MATERIAL_SEED, p))
                .transpose()
        };
        let floor = if custom {
            None
        } else {
            material("floorMaterial")?
        };
        let wall = material("wallMaterial")?;
        let roof = material("roofMaterial")?;
        let mode = if s.int(h, "wpVersion", 0) < 3 {
            "AIR"
        } else {
            s.string_field(h, "fillMode").unwrap_or("AIR")
        };
        let fill = match mode {
            "AIR" => MixedMaterial::simple(p.materials().air),
            "CAVE_AIR" if version <= 1343 => MixedMaterial::simple(p.materials().air),
            "CAVE_AIR" => MixedMaterial::simple(p.intern("cave_air")?),
            "LIGHT" => MixedMaterial::simple(p.intern("light[level=8,waterlogged=false]")?),
            "MIXED_MATERIAL" => MixedMaterial::load(s, s.reference(h, "fillMaterial"), seed, p)?,
            other => return Err(format!("unsupported tunnel fill {other}").into()),
        };
        Ok(Self {
            floor,
            wall,
            roof,
            fill,
            flood: flood_level(s, h),
            // TunnelLayerExporter uses WATER/LAVA in the cavity, but
            // STATIONARY_WATER/STATIONARY_LAVA at the bottomless floor.
            flowing: if p.numbered() {
                [p.exact_number(8 << 4)?, p.exact_number(10 << 4)?]
            } else {
                [p.materials().water, p.materials().lava]
            },
            lava: s.int(h, "floodWithLava", 0) != 0,
            remove: s.int(h, "removeWater", 0) != 0,
            volume_biomes: version >= 2724,
            biome: s
                .number(s.reference(h, "tunnelBiome"), "value")
                .and_then(|v| v.try_into().ok()),
        })
    }
    fn start(&self, d: &Dimension, x: i32, y: i32, roof: i32) -> i32 {
        let h = d.int_height_at(x, y).unwrap_or(i32::MIN);
        roof.min(if self.remove {
            h.max(d.water_at(x, y).unwrap_or(h))
        } else {
            h
        })
    }
    fn line(&mut self, c: Column, d: &Dimension, r: &mut Region, p: &NamedPalette) {
        let Column {
            x,
            y,
            floor,
            roof,
            lower,
            upper,
        } = c;
        let (min, max) = d.build_limits();
        let remove = self.remove;
        let mut set = |x, y, z, mat: &mut Option<MixedMaterial>| {
            let Some(m) = mat else { return };
            let block = m.sample(x, y, z as f32);
            if z < min + i32::from(!d.bottomless) || z >= max {
                return;
            }
            if !remove
                && d.int_height_at(x, y).is_some_and(|a| z > a)
                && d.water_at(x, y).is_some_and(|a| z <= a)
            {
                return;
            }
            if let Some(id) = r.block(x, y, z) {
                let props = p.properties(id);
                if !props.empty && !props.insubstantial {
                    r.set_block(x, y, z, p.stored(block));
                }
            }
        };
        for z in (floor + 1..=self.start(d, x, y, roof)).rev() {
            set(
                x,
                y,
                z - 1,
                if lower {
                    &mut self.wall
                } else {
                    &mut self.floor
                },
            );
            set(
                x,
                y,
                z + 1,
                if upper {
                    &mut self.wall
                } else {
                    &mut self.roof
                },
            );
        }
        if self.wall.is_some() {
            for (a, b) in [(x - 1, y), (x, y - 1), (x + 1, y), (x, y + 1)] {
                for z in (floor + 1..=self.start(d, a, b, roof)).rev() {
                    set(a, b, z, &mut self.wall);
                }
            }
        }
    }
    fn dig(
        &mut self,
        c: Column,
        shape: &Shape,
        d: &Dimension,
        r: &mut Region,
        p: &NamedPalette,
    ) -> Result<()> {
        let Column {
            x, y, floor, roof, ..
        } = c;
        let (water, lava, id) = if let Some(f) = &shape.custom {
            (
                f.water_at(x, y).unwrap_or(i32::MIN),
                f.value(FLOOD_WITH_LAVA, x, y) != 0,
                self.volume_biomes.then(|| biome(f, x, y)),
            )
        } else {
            (
                self.flood,
                self.lava,
                self.biome.filter(|_| self.volume_biomes),
            )
        };
        let stationary = if lava {
            p.materials().lava
        } else {
            p.materials().water
        };
        let chunk = r.chunks.get_mut(&(x >> 4, y >> 4)).unwrap();
        let idx = ((x & 15) + 16 * (y & 15)) as usize;
        for z in (floor + 1..=self.start(d, x, y, roof)).rev() {
            let block = if z <= water {
                self.flowing[usize::from(lava)]
            } else {
                self.fill.sample(x, y, z as f32)
            };
            if z < chunk.write_limit() {
                chunk.nbt.replace_block(
                    chunk.min,
                    z,
                    &mut chunk.columns[idx][(z - chunk.min) as usize],
                    p.stored(block),
                );
            }
            if let Some(b) = id {
                shape.set_biome(chunk, x, y, z, b)?;
            }
        }
        if floor == chunk.min {
            let block = if water > floor {
                stationary
            } else {
                p.stored(self.fill.sample(x, y, floor as f32))
            };
            chunk
                .nbt
                .replace_block(chunk.min, floor, &mut chunk.columns[idx][0], block);
        }
        Ok(())
    }
    pub fn apply(
        &mut self,
        shape: &Shape,
        first: &mut First,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let mut chunks = r
            .chunks
            .keys()
            .copied()
            .filter(|&(x, y)| {
                d.tile(x >> 3, y >> 3)
                    .is_some_and(|t| t.layers().any(|l| l == shape.layer))
            })
            .collect::<Vec<_>>();
        chunks.sort_unstable_by_key(|&(x, y)| (x >> 3, y >> 3, x, y));
        let mut columns = Vec::new();
        let mut walls = shape::Walls::default();
        for &(cx, cy) in &chunks {
            for x in cx * 16..cx * 16 + 16 {
                for y in cy * 16..cy * 16 + 16 {
                    if d.value(shape.layer, x, y) == 0 || d.value(VOID, x, y) != 0 {
                        continue;
                    }
                    if let Some(c) = shape.column(&mut walls, d, x, y) {
                        columns.push(c);
                    }
                }
            }
        }
        if self.floor.is_some() || self.wall.is_some() || self.roof.is_some() {
            for &c in &columns {
                self.line(c, d, r, p);
            }
        }
        for &c in &columns {
            self.dig(c, shape, d, r, p)?;
        }
        if let Some(f) = &shape.custom {
            let factory = shape.factory();
            let mut rng = Random::new(f.seed());
            let mut iter = columns.into_iter().peekable();
            for (cx, cy) in chunks {
                let chunk = r.chunks.get_mut(&(cx, cy)).unwrap();
                while iter
                    .peek()
                    .is_some_and(|c| (c.x >> 4, c.y >> 4) == (cx, cy))
                {
                    let c = iter.next().unwrap();
                    if let Some((tile, u, v)) = f.at(c.x, c.y) {
                        factory.apply_column(
                            f,
                            tile,
                            chunk,
                            [u, v],
                            ColumnMode::CaveFloor,
                            &mut rng,
                            p,
                        )?;
                    }
                }
                if let Some(tile) = f.tile(cx >> 3, cy >> 3) {
                    for exporter in first.iter_mut() {
                        exporter.render(f, tile, chunk, p)?;
                    }
                }
            }
        }
        Ok(())
    }
}
