// SPDX-License-Identifier: GPL-3.0-or-later
//! Cave passes read through a chunk while carving and a world while decorating.
use super::*;
use crate::chunk_factory::MaterialId;

pub trait CaveWorld {
    fn limits(&self) -> (i32, i32, bool);
    fn terrain(&self, x: i32, y: i32) -> Result<Option<i32>>;
    fn depth(&self, x: i32, y: i32, h: i32) -> Result<i32>;
    fn ceiling(&self, x: i32, y: i32) -> Result<i32>;
    fn block(&mut self, x: i32, y: i32, z: i32, p: &mut NamedPalette)
        -> Result<Option<MaterialId>>;
    fn set(&mut self, x: i32, y: i32, z: i32, id: MaterialId, p: &NamedPalette) -> Result<()>;
    fn biome(&mut self, x: i32, y: i32, z: i32, id: u8) -> Result<()>;
    fn plant(&mut self, p: &mut NamedPalette, pos: [i32; 3], name: &str, growth: i32)
        -> Result<()>;
}
pub(super) struct Native<'a>(pub &'a Dimension, pub &'a mut Region);
impl CaveWorld for Native<'_> {
    fn limits(&self) -> (i32, i32, bool) {
        let (min, max) = self.0.build_limits();
        (min, max, self.0.bottomless)
    }
    fn terrain(&self, x: i32, y: i32) -> Result<Option<i32>> {
        Ok(self.0.int_height_at(x, y))
    }
    fn depth(&self, x: i32, y: i32, h: i32) -> Result<i32> {
        Ok(self.0.top_layer.depth(x, y, h))
    }
    fn ceiling(&self, x: i32, y: i32) -> Result<i32> {
        // AbstractCavesExporter.processBlock passes chunk-local indices to Tile.
        Ok(self.0.tile(x >> 7, y >> 7).map_or(i32::MIN, |t| {
            t.int_height((x & 15) as usize, (y & 15) as usize)
        }))
    }
    fn block(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        _: &mut NamedPalette,
    ) -> Result<Option<MaterialId>> {
        Ok(self.1.block(x, y, z))
    }
    fn set(&mut self, x: i32, y: i32, z: i32, id: MaterialId, p: &NamedPalette) -> Result<()> {
        self.1.set_block(x, y, z, p.stored(id));
        Ok(())
    }
    fn biome(&mut self, x: i32, y: i32, z: i32, id: u8) -> Result<()> {
        if let Some(c) = self.1.chunks.get_mut(&(x >> 4, y >> 4)) {
            c.set_volume_biome(x, y, z, id, None)
        }
        Ok(())
    }
    fn plant(
        &mut self,
        p: &mut NamedPalette,
        pos: [i32; 3],
        name: &str,
        growth: i32,
    ) -> Result<()> {
        crate::plants::cave_plant(self.0, self.1, p, pos, name, growth)
    }
}
