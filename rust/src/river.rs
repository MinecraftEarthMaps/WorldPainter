// SPDX-License-Identifier: GPL-3.0-or-later
//! RiverExporter.addFeatures creates fresh RiverSettings even when the
//! exporter constructor received a different set of settings.
use crate::{
    anvil::Result as ExportResult,
    chunk_factory::{MaterialId, TerrainPalette},
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    geometry::visit_filled_circle,
    materials::NamedPalette,
    mixed_material::MixedMaterial,
    perlin::PerlinNoise,
    surface_layers::columns,
    tile::{FLOOD_WITH_LAVA, RIVER},
};
use std::{convert::Infallible, sync::LazyLock};

const SHORE: i32 = 2;
const MAX_DEPTH: i32 = 7;
const MIN_DEPTH: i32 = 4;
const CONNECTION: i32 = 10;

// The searches have identical radii. Preserve the repeated visits and
// the distance supplied by GeometryUtil, including the edge of the disk.
static OFFSETS: LazyLock<Vec<(i32, i32, i32)>> = LazyLock::new(|| {
    let mut offsets = Vec::new();
    let Ok(()) = visit_filled_circle::<Infallible>(CONNECTION, |x, y, d| {
        offsets.push((x, y, d as i32));
        Ok(())
    });
    offsets
});

#[derive(Clone, Copy, Default)]
pub struct RiverBlock {
    pub water: bool,
    pub ice: bool,
    pub empty: bool,
    pub very_insubstantial: bool,
}

pub trait RiverWorld {
    type Error;
    fn minimum(&self) -> i32;
    fn painted(&self, x: i32, y: i32) -> Result<bool, Self::Error>;
    fn surface(&self, x: i32, y: i32) -> Result<i32, Self::Error>;
    fn water(&self, x: i32, y: i32) -> Result<i32, Self::Error>;
    fn lava(&self, x: i32, y: i32) -> Result<bool, Self::Error>;
    fn flooded(&self, x: i32, y: i32) -> Result<usize, Self::Error>;
    fn distance(&self, x: i32, y: i32, limit: i32) -> Result<f32, Self::Error>;
    fn read(&self, x: i32, y: i32, z: i32) -> Result<RiverBlock, Self::Error>;
    fn write(&mut self, x: i32, y: i32, z: i32, block: MaterialId) -> Result<(), Self::Error>;
}

#[derive(Clone)]
pub struct RiverPass {
    floor: PerlinNoise,
    bed: MixedMaterial,
    air: MaterialId,
    water: MaterialId,
}
impl RiverPass {
    /// Bed palette in RiverSettings order: grass block, gravel, clay, stone.
    pub fn new(seed: i64, air: MaterialId, water: MaterialId, bed: [MaterialId; 4]) -> Self {
        Self {
            floor: PerlinNoise::new(seed),
            bed: MixedMaterial::riverbed(seed, bed),
            air,
            water,
        }
    }
    pub fn render<W: RiverWorld>(
        &mut self,
        w: &mut W,
        area: impl Iterator<Item = (i32, i32)>,
    ) -> Result<(), W::Error> {
        // Writes change the MinecraftWorld, not the painted Dimension mask.
        // Retain the sparse mask in visit order for the two later scans.
        let mut painted = Vec::new();
        for (x, y) in area {
            if w.painted(x, y)? {
                self.dig(w, x, y)?;
                painted.push((x, y));
            }
        }
        for &(x, y) in &painted {
            self.connect(w, x, y)?;
        }
        for (x, y) in painted {
            for z in (1..=w.surface(x, y)?).rev() {
                if w.read(x, y, z)?.water && !w.read(x, y, z - 1)?.water {
                    for (a, b) in [
                        (x.wrapping_add(1), y),
                        (x, y.wrapping_add(1)),
                        (x.wrapping_sub(1), y),
                        (x, y.wrapping_sub(1)),
                    ] {
                        self.raise(w, a, b, z - 1)?;
                    }
                    break;
                }
            }
        }
        Ok(())
    }
    fn dig<W: RiverWorld>(&mut self, w: &mut W, x: i32, y: i32) -> Result<(), W::Error> {
        let limit = MAX_DEPTH + SHORE;
        let variation = (self.floor.at_2d(x as f32 / 4.099, y as f32 / 4.099) + 0.5)
            * (MAX_DEPTH - MIN_DEPTH) as f32;
        let depth =
            (w.distance(x, y, limit)? as i32).min(limit - crate::tile::round_height(variation));
        let h = w.surface(x, y)?;
        let level = w.water(x, y)?;
        let wet = level > h && !w.lava(x, y)?;
        let surface = if wet { level } else { h };
        for offset in 0..=depth + 1 {
            let z = surface.wrapping_sub(offset);
            if !wet && z <= 0 {
                break;
            }
            if offset >= depth {
                if (wet && z <= h) || (!wet && !w.read(x, y, z)?.very_insubstantial) {
                    w.write(x, y, z, self.bed.sample(x, y, z as f32))?;
                }
            } else if !wet && offset < SHORE {
                if !w.read(x, y, z)?.water {
                    w.write(x, y, z, self.air)?;
                }
            } else {
                w.write(x, y, z, self.water)?;
            }
        }
        Ok(())
    }
    fn connect<W: RiverWorld>(&self, w: &mut W, x: i32, y: i32) -> Result<(), W::Error> {
        let level = w.water(x, y)?;
        if level <= w.surface(x, y)? || w.flooded(x, y)? >= 9 {
            return Ok(());
        }
        let mut higher = false;
        for &(dx, dy, _) in OFFSETS.iter() {
            let (a, b) = (x.wrapping_add(dx), y.wrapping_add(dy));
            if w.painted(a, b)? && w.surface(a, b)?.wrapping_sub(SHORE) > level {
                higher = true;
                break;
            }
        }
        for &(dx, dy, distance) in OFFSETS.iter() {
            let (a, b) = (x.wrapping_add(dx), y.wrapping_add(dy));
            if !w.painted(a, b)? || w.water(a, b)? >= level {
                continue;
            }
            let top = if higher {
                level
            } else {
                level.wrapping_sub(distance)
            };
            let mut z = top;
            let mut block = w.read(a, b, z)?;
            while z > 0 && !block.water && !block.ice && block.very_insubstantial {
                w.write(a, b, z, self.water)?;
                z -= 1;
                block = w.read(a, b, z)?;
            }
        }
        Ok(())
    }
    fn raise<W: RiverWorld>(&self, w: &mut W, x: i32, y: i32, to: i32) -> Result<(), W::Error> {
        if !w.painted(x, y)? {
            return Ok(());
        }
        for z in (w.minimum() + 1..=w.surface(x, y)?).rev() {
            let block = w.read(x, y, z)?;
            if block.empty {
                continue;
            }
            if block.water && z != -1 {
                for a in z..=to {
                    w.write(x, y, a, self.water)?;
                }
            }
            break;
        }
        Ok(())
    }
}

struct NativeRiver<'a> {
    d: &'a Dimension,
    r: &'a mut Region,
    p: &'a NamedPalette,
}
impl RiverWorld for NativeRiver<'_> {
    type Error = Infallible;
    fn minimum(&self) -> i32 {
        self.d.build_limits().0
    }
    fn painted(&self, x: i32, y: i32) -> Result<bool, Infallible> {
        Ok(self.d.value(RIVER, x, y) != 0)
    }
    fn surface(&self, x: i32, y: i32) -> Result<i32, Infallible> {
        Ok(self.d.int_height_at(x, y).unwrap_or(i32::MIN))
    }
    fn water(&self, x: i32, y: i32) -> Result<i32, Infallible> {
        Ok(self.d.water_at(x, y).unwrap_or(i32::MIN))
    }
    fn lava(&self, x: i32, y: i32) -> Result<bool, Infallible> {
        Ok(self.d.value(FLOOD_WITH_LAVA, x, y) != 0)
    }
    fn flooded(&self, x: i32, y: i32) -> Result<usize, Infallible> {
        Ok(self.d.flooded_count(x, y, 1, false))
    }
    fn distance(&self, x: i32, y: i32, limit: i32) -> Result<f32, Infallible> {
        Ok(self.d.distance_to_edge(RIVER, x, y, limit as f32))
    }
    fn read(&self, x: i32, y: i32, z: i32) -> Result<RiverBlock, Infallible> {
        let Some(id) = self.r.block(x, y, z) else {
            return Ok(RiverBlock::default());
        };
        let info = self.p.properties(id);
        let name = self.p.name(id);
        Ok(RiverBlock {
            water: name == "water",
            ice: name == "ice",
            empty: info.empty,
            very_insubstantial: info.very_insubstantial,
        })
    }
    fn write(&mut self, x: i32, y: i32, z: i32, id: MaterialId) -> Result<(), Infallible> {
        self.r.set_block(x, y, z, self.p.stored(id));
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct River(RiverPass);
impl River {
    pub fn load(d: &Dimension, p: &mut NamedPalette) -> ExportResult<Option<Self>> {
        if !d.has_layer(RIVER) {
            return Ok(None);
        }
        let bed = [
            p.intern("grass_block[snowy=false]")?,
            p.intern("gravel")?,
            p.intern("clay")?,
            p.intern("stone")?,
        ];
        Ok(Some(Self(RiverPass::new(
            d.seed(),
            p.materials().air,
            p.legacy_material(9, 0)?,
            bed,
        ))))
    }
}
impl SecondPassLayerExporter for River {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(RIVER)
    }
    fn priority(&self) -> i32 {
        25
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> ExportResult<()> {
        let area = columns(r);
        let Ok(()) = self.0.render(&mut NativeRiver { d, r, p }, area);
        Ok(())
    }
}
