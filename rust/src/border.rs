// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter border scheduling, BorderChunkFactory and WallChunk.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, Sample, TerrainPalette, WorldPainterChunkFactory},
    dimension::{Dimension, Realm},
    export::Coordinates,
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    perlin::PerlinNoise,
    terrain::Terrain,
    tile::{Tile, NOT_PRESENT},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum Kind {
    Water,
    Lava,
    Void,
    Barrier,
}

#[derive(Clone, Default)]
pub struct Border {
    kind: Option<Kind>,
    size: i32,
    level: i32,
    wall: Option<&'static str>,
    pub endless: bool,
}
impl Border {
    pub(crate) fn load(s: &Stream, h: Handle) -> Result<Self> {
        let name = s.string_field(h, "border").unwrap_or("");
        let endless = name.starts_with("ENDLESS_");
        let kind = match name.trim_start_matches("ENDLESS_") {
            "" => None,
            "WATER" => Some(Kind::Water),
            "LAVA" => Some(Kind::Lava),
            "VOID" => Some(Kind::Void),
            "BARRIER" => Some(Kind::Barrier),
            _ => return Err("unknown border type".into()),
        };
        let size = if kind.is_some() && !endless {
            s.int(h, "borderSize", 2).max(0)
        } else {
            0
        };
        let wall = match s.string_field(h, "wallType") {
            Some("BEDROCK") => Some("bedrock"),
            Some("BARIER" | "BARRIER") => Some("barrier"),
            _ => None,
        };
        Ok(Self {
            kind,
            size,
            level: s.int(h, "borderLevel", 62),
            wall,
            endless,
        })
    }
}

pub(crate) struct Edges {
    pub tiles: BTreeSet<Coordinates>,
    noise: PerlinNoise,
    wall: bool,
}
impl Edges {
    pub fn new(d: &Dimension, full: bool) -> Self {
        let b = &d.border;
        let wall = full && !b.endless && b.wall.is_some();
        let mut tiles = BTreeSet::new();
        if full && b.size > 0 {
            for t in d.tiles() {
                for dx in -b.size..=b.size {
                    for dy in -b.size..=b.size {
                        let p = (t.x + dx, t.y + dy);
                        if d.tile(p.0, p.1).is_none() {
                            tiles.insert(p);
                        }
                    }
                }
            }
        }
        Self {
            tiles,
            wall,
            noise: PerlinNoise::new(d.seed()),
        }
    }
    pub fn walls(&self, d: &Dimension) -> BTreeSet<Coordinates> {
        let mut walls = BTreeSet::new();
        if self.wall {
            let mut add = |(x, y)| {
                for (a, b) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    if d.tile(a, b).is_none() && !self.tiles.contains(&(a, b)) {
                        walls.insert((a, b));
                    }
                }
            };
            if d.border.size > 0 {
                self.tiles.iter().copied().for_each(add);
            } else {
                for t in d.tiles() {
                    add((t.x, t.y));
                }
            }
        }
        walls
    }
    pub fn create(
        &self,
        f: &mut WorldPainterChunkFactory<'_>,
        x: i32,
        z: i32,
        p: &mut NamedPalette,
    ) -> Result<Option<Chunk>> {
        let d = f.dimension;
        let b = &d.border;
        let pos = (x >> 3, z >> 3);
        let wall = if let Some(t) = d.tile(pos.0, pos.1) {
            if self.tiles.is_empty()
                || !t.bit(
                    NOT_PRESENT,
                    ((x & 7) * 16) as usize,
                    ((z & 7) * 16) as usize,
                )
            {
                return Ok(None);
            }
            false
        } else if self.tiles.contains(&pos) {
            false
        } else if self.wall
            && [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
                .into_iter()
                .any(|(a, c)| {
                    if b.size > 0 {
                        self.tiles.contains(&(a >> 3, c >> 3))
                    } else {
                        d.tile(a >> 3, c >> 3).is_some()
                    }
                })
        {
            true
        } else {
            return Ok(None);
        };
        let (min, max) = d.build_limits();
        let ids = p.materials();
        let kind = if wall { None } else { b.kind };
        let wet = matches!(kind, Some(Kind::Water | Kind::Lava));
        let biome = match (d.realm, kind) {
            (_, None) => 1,
            (Realm::Nether, _) => 8,
            (Realm::End, _) => 9,
            (_, Some(Kind::Water)) => 0,
            (_, Some(Kind::Lava)) => 1,
            _ => 127,
        };
        let fill = match kind {
            None => p.intern(b.wall.unwrap())?,
            Some(Kind::Barrier) => p.intern("barrier")?,
            _ => ids.air,
        };
        let height = if wall || f.roof.is_some() || matches!(kind, Some(Kind::Barrier)) {
            max - 1
        } else if wet {
            b.level.saturating_add(1).min(max - 1)
        } else {
            min
        };
        let mut c = Chunk {
            x,
            z,
            min,
            max,
            columns: vec![vec![fill; (max - min) as usize]; 256],
            heights: [height; 256],
            biomes: vec![[biome; 16]; ((max - 1).div_euclid(4) - min.div_euclid(4) + 1) as usize],
            terrain_populated: wall || !(f.supports_population && d.populate),
            nbt: Default::default(),
            land_area: 0,
            water_area: if wet { 256 } else { 0 },
        };
        if wall {
            return Ok(Some(c));
        }
        if wet {
            let floor = b.level.saturating_sub(20).max(0);
            let variation = ((b.level - floor) / 2).min(15) as f32;
            let fluid = if matches!(kind, Some(Kind::Water)) {
                ids.water
            } else {
                ids.lava
            };
            let mut tile = f
                .exporters
                .iter()
                .any(|e| e.apply_everywhere())
                .then(|| Tile::new(pos.0, pos.1, min, max));
            for dx in 0..16 {
                for dz in 0..16 {
                    let (wx, wz) = (x * 16 + dx, z * 16 + dz);
                    let h = floor as f32
                        + (self.noise.at_2d(wx as f32 / 32.771, wz as f32 / 32.771) + 0.5)
                            * variation;
                    let surface = (h + 0.5).floor() as i32;
                    if let Some(t) = tile.as_mut() {
                        let (u, v) = ((wx & 127) as usize, (wz & 127) as usize);
                        t.set_height(u, v, surface.clamp(min, max - 1) as f32);
                        t.set_water_level(u, v, b.level.clamp(min, max - 1));
                    }
                    let sub = surface - d.top_layer.depth(wx, wz, surface);
                    let col = c.column_mut(dx as usize, dz as usize);
                    for y in min..=b.level.max(surface).max(min).min(max - 1) {
                        col[(y - min) as usize] = if y == min && !d.bottomless {
                            ids.bedrock
                        } else if y <= surface {
                            p.material(Sample {
                                terrain: if y <= sub {
                                    d.subsurface
                                } else {
                                    Terrain::BEACHES
                                },
                                x: wx,
                                y: wz,
                                z: y as f32,
                                surface,
                            })?
                        } else if y <= b.level {
                            fluid
                        } else {
                            ids.air
                        };
                    }
                }
            }
            if let Some(roof) = f.roof {
                for col in &mut c.columns {
                    *col.last_mut().unwrap() = roof;
                }
            }
            if let Some(t) = tile {
                for e in f.exporters.iter_mut().filter(|e| e.apply_everywhere()) {
                    e.render(d, &t, &mut c, p)?;
                }
            }
        } else if let Some(roof) = f.roof {
            for col in &mut c.columns {
                *col.last_mut().unwrap() = roof;
            }
        }
        Ok(Some(c))
    }
}
