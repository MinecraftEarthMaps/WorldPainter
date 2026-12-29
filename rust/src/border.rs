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

/// BorderChunkFactory uses the same noise for material placement and the
/// virtual tile passed to exporters with an apply-everywhere setting.
#[derive(Clone, Copy)]
pub struct BorderFloor {
    level: i32,
    base: f32,
    variation: f32,
}

impl BorderFloor {
    pub fn new(level: i32) -> Self {
        let base = level.wrapping_sub(20).max(0);
        Self {
            level,
            base: base as f32,
            variation: (level.wrapping_sub(base) / 2).min(15) as f32,
        }
    }

    pub fn height(self, noise: &PerlinNoise, x: i32, y: i32) -> f32 {
        self.base + (noise.at_2d(x as f32 / 32.771, y as f32 / 32.771) + 0.5) * self.variation
    }

    pub fn surface(self, noise: &PerlinNoise, x: i32, y: i32) -> i32 {
        crate::tile::round_height(self.height(noise, x, y))
    }

    pub fn blocks(
        self,
        min: i32,
        max: i32,
        bottomless: bool,
        surface: i32,
        depth: i32,
    ) -> impl Iterator<Item = (i32, BorderBlock)> {
        let sub = surface.wrapping_sub(depth);
        let end = self.level.max(surface).max(sub).max(min).min(max - 1);
        (min..=end).filter_map(move |z| {
            let block = if z == min && !bottomless {
                BorderBlock::Bedrock
            } else if z <= sub {
                BorderBlock::Subsurface
            } else if z <= surface {
                BorderBlock::Beaches
            } else if z <= self.level {
                BorderBlock::Fluid
            } else {
                return None;
            };
            Some((z, block))
        })
    }
}

pub enum BorderBlock {
    Bedrock,
    Subsurface,
    Beaches,
    Fluid,
}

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
    pub(crate) fn export_radius(&self) -> i32 {
        self.size + i32::from(!self.endless && self.wall.is_some())
    }
    pub(crate) fn configured_size(s: &Stream, h: Handle) -> i32 {
        match s.int(h, "borderSize", 0) {
            0 if s.int(h, "wpVersion", 0) < 1 => 2,
            n => n,
        }
    }
    pub(crate) fn wall_type(s: &Stream, h: Handle) -> Option<&str> {
        if s.int(h, "wpVersion", 0) < 5 && s.int(h, "bedrockWall", 0) != 0 {
            Some("BEDROCK")
        } else {
            match s.string_field(h, "wallType") {
                Some("BARRIER") => Some("BARIER"),
                name => name,
            }
        }
    }
    pub(crate) fn level(&self) -> i32 {
        self.level
    }
    pub fn is_border_tile(&self, d: &Dimension, x: i32, y: i32) -> bool {
        if self.kind.is_none() || d.tile(x, y).is_some() {
            return false;
        }
        if self.endless {
            return true;
        }
        // The Java ring search is a square in tile coordinates. Query the
        // ordered tile index directly, including holes within the dimension.
        let r = self.size;
        d.tiles_in(
            [x.saturating_sub(r), y.saturating_sub(r)],
            [x.saturating_add(r), y.saturating_add(r)],
        )
        .next()
        .is_some()
    }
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
            Self::configured_size(s, h).max(0)
        } else {
            0
        };
        let wall = match Self::wall_type(s, h) {
            Some("BEDROCK") => Some("bedrock"),
            Some("BARIER" | "BARRIER") => Some("barrier"),
            _ => None,
        };
        Ok(Self {
            kind,
            size,
            // WorldIO.migrate copies the border type and wall, leaving the
            // newly constructed dimension at DEFAULT_WATER_LEVEL.
            level: if s.legacy_world(h) {
                62
            } else {
                s.int(h, "borderLevel", 0)
            },
            wall,
            endless,
        })
    }
}

pub(crate) struct Edges {
    pub tiles: BTreeSet<Coordinates>,
    noise: PerlinNoise,
    wall: bool,
    fill_missing: bool,
}
impl Edges {
    pub fn new(d: &Dimension, full: bool) -> Self {
        let b = &d.border;
        let wall = full && !b.endless && b.wall.is_some();
        let mut tiles = BTreeSet::new();
        if full && b.size > 0 {
            for (tx, ty) in d.coords() {
                for dx in -b.size..=b.size {
                    for dy in -b.size..=b.size {
                        let p = (tx + dx, ty + dy);
                        if !d.present(p.0, p.1) {
                            tiles.insert(p);
                        }
                    }
                }
            }
        }
        Self {
            tiles,
            wall,
            fill_missing: full && b.size > 0,
            noise: PerlinNoise::new(d.seed()),
        }
    }
    // AbstractWorldExporter.createChunk checks NotPresent before excluding
    // exterior borders and walls for inverted dimensions.
    pub fn ceiling(d: &Dimension, full: bool) -> Self {
        Self {
            tiles: BTreeSet::new(),
            wall: false,
            fill_missing: full && d.border.size > 0,
            noise: PerlinNoise::new(d.seed()),
        }
    }
    pub fn walls(&self, d: &Dimension) -> BTreeSet<Coordinates> {
        let mut walls = BTreeSet::new();
        if self.wall {
            let mut add = |(x, y)| {
                // The region schedule expands by a square tile radius.
                // Corner regions participate in fixup readiness even though
                // create() only places wall blocks along cardinal neighbours.
                for a in x - 1..=x + 1 {
                    for b in y - 1..=y + 1 {
                        if (a, b) != (x, y) && !d.present(a, b) && !self.tiles.contains(&(a, b)) {
                            walls.insert((a, b));
                        }
                    }
                }
            };
            if d.border.size > 0 {
                self.tiles.iter().copied().for_each(add);
            } else {
                for (tx, ty) in d.coords() {
                    add((tx, ty));
                }
            }
        }
        walls
    }
    pub fn create(
        &self,
        f: &mut WorldPainterChunkFactory<'_>,
        d: &Dimension,
        x: i32,
        z: i32,
        p: &mut NamedPalette,
    ) -> Result<Option<Chunk>> {
        let b = &d.border;
        let pos = (x >> 3, z >> 3);
        let wall = if let Some(t) = d.tile(pos.0, pos.1) {
            if !self.fill_missing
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
            // Minecraft1_12BiomeInfo uses the 1.7 table, where 127 is absent.
            _ if f.numbered_biomes => 1,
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
            nbt: f.chunk_data(),
            land_area: 0,
            water_area: if wet { 256 } else { 0 },
        };
        if wall {
            return Ok(Some(c));
        }
        if wet {
            let floor = BorderFloor::new(b.level);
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
                    let surface = floor.surface(&self.noise, wx, wz);
                    if let Some(t) = tile.as_mut() {
                        let (u, v) = ((wx & 127) as usize, (wz & 127) as usize);
                        t.set_height(u, v, surface.clamp(min, max - 1) as f32);
                        t.set_water_level(u, v, b.level.clamp(min, max - 1));
                    }
                    let depth = d.top_layer.depth(wx, wz, surface);
                    let col = c.column_mut(dx as usize, dz as usize);
                    for (y, block) in floor.blocks(min, max, d.bottomless, surface, depth) {
                        col[(y - min) as usize] = match block {
                            BorderBlock::Bedrock => ids.bedrock,
                            BorderBlock::Fluid => fluid,
                            BorderBlock::Subsurface | BorderBlock::Beaches => {
                                let id = p.material_at_seed(
                                    d.seed(),
                                    Sample {
                                        terrain: if matches!(block, BorderBlock::Subsurface) {
                                            d.subsurface
                                        } else {
                                            Terrain::BEACHES
                                        },
                                        x: wx,
                                        y: wz,
                                        z: y as f32,
                                        surface,
                                    },
                                )?;
                                p.stored(id)
                            }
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

use crate::superflat::Preset;
impl Border {
    pub(crate) fn endless_preset(
        &self,
        d: &Dimension,
        roof: Option<&str>,
    ) -> Option<Preset<'static>> {
        if !self.endless {
            return None;
        }
        let kind = self.kind?;
        let biome = match (d.realm, kind) {
            (Realm::Nether, _) => 8,
            (Realm::End, _) => 9,
            (_, Kind::Water) => 0,
            (_, Kind::Lava) => 1,
            _ => 127,
        };
        let (min, max) = d.build_limits();
        let height = max - min;
        let wet = matches!(kind, Kind::Water | Kind::Lava);
        let mut layers = Vec::new();
        match kind {
            Kind::Water | Kind::Lava => {
                let level = self.level - min + 1;
                let ocean = (level / 2).clamp(1, 20);
                let bedrock = i32::from(!d.bottomless);
                let ground = (level - ocean - bedrock).max(0);
                let rock = (ground - 5).max(0);
                let slate = if min < 0 { rock.min(64 - bedrock) } else { 0 };
                for (block, depth) in [
                    ("minecraft:bedrock", bedrock),
                    ("minecraft:deepslate", slate),
                    ("minecraft:stone", rock - slate),
                    ("minecraft:dirt", ground - rock),
                    (
                        if matches!(kind, Kind::Water) {
                            "minecraft:water"
                        } else {
                            "minecraft:lava"
                        },
                        ocean,
                    ),
                ] {
                    if depth > 0 {
                        layers.push((block, depth));
                    }
                }
            }
            Kind::Void => layers.push(("minecraft:air", 1)),
            Kind::Barrier => {
                let bedrock = roof == Some("BEDROCK");
                layers.push(("minecraft:barrier", height - i32::from(bedrock)));
                if bedrock {
                    layers.push(("minecraft:bedrock", 1));
                }
            }
        }
        if let Some(r) = roof.filter(|_| !matches!(kind, Kind::Barrier)) {
            let depth = layers.iter().map(|l| l.1).sum::<i32>();
            layers.push(("minecraft:air", height - depth - 1));
            layers.push((
                if r == "BEDROCK" {
                    "minecraft:bedrock"
                } else {
                    "minecraft:barrier"
                },
                1,
            ));
        }
        let mut preset = Preset {
            biome,
            layers,
            ..Preset::default()
        };
        if wet && d.realm == Realm::Normal {
            for name in [
                "mineshaft",
                "biome_1",
                "dungeon",
                "decoration",
                "oceanmonument",
            ] {
                preset.structures.insert(name.into(), Default::default());
            }
            preset.features = true;
        }
        Some(preset)
    }
}
