// SPDX-License-Identifier: GPL-3.0-or-later
//! PlantLayerExporter handles a painted tile and an incidental placement
//! differently, even if both refer to the same plant and location.
use super::*;

pub fn tile_seed(seed: i64, x: i32, y: i32) -> i64 {
    ((x as i64) << 32) ^ y as i64 ^ seed
}
pub fn incidental(seed: i64, intensity: i32) -> bool {
    intensity >= 100 || intensity > 0 && Random::new(seed).bounded(100) < intensity
}

pub trait PlantColumn {
    type Error;
    fn clear_vegetation(&mut self, z: i32) -> std::result::Result<bool, Self::Error>;
    fn floating(&self, z: i32) -> std::result::Result<Option<bool>, Self::Error>;
    fn fit_water(&mut self) -> std::result::Result<bool, Self::Error>;
    fn farmland(&mut self, z: i32) -> std::result::Result<bool, Self::Error>;
}

/// Return the final anchor height. A painted tile means addFeatures, even
/// on dry ground. Incidental apply never clears existing plants or trims them.
pub fn anchor<C: PlantColumn>(
    col: &mut C,
    category: Option<&str>,
    h: i32,
    max: i32,
    painted: bool,
    disable_rules: bool,
) -> std::result::Result<Option<i32>, C::Error> {
    let z = h.wrapping_add(1);
    let Some(kind) = category else {
        return Ok((painted && disable_rules).then_some(z));
    };
    if !painted && z >= max - 1 {
        return Ok(None);
    }
    if kind == "FLOATING_PLANTS" {
        let mut next = z + if painted { 1 } else { 2 };
        while next < max {
            if let Some(valid) = col.floating(next)? {
                return Ok(valid.then_some(next));
            }
            next += 1;
        }
        return Ok(None);
    }
    if painted {
        let mut a = z;
        while a < max && col.clear_vegetation(a)? {
            a += 1
        }
        if matches!(kind, "WATER_PLANTS" | "HANGING_WATER_PLANTS" | "DRIPLEAF")
            && !col.fit_water()?
        {
            return Ok(None);
        }
    }
    if kind == "CROPS" && !col.farmland(h)? {
        return Ok(None);
    }
    Ok(Some(z))
}

pub(super) struct NativeColumn<'a, 'b> {
    pub w: &'a mut Renderer<'b>,
    pub point: Point,
    pub water: Option<i32>,
    pub farmland: bool,
    pub name: &'static str,
    pub variant: catalog::Variant,
    pub growth: i32,
}
impl PlantColumn for NativeColumn<'_, '_> {
    type Error = Box<dyn std::error::Error>;
    fn clear_vegetation(&mut self, z: i32) -> Result<bool> {
        let [x, y, _] = self.point;
        let w = &mut self.w;
        let props = w.p.properties(w.id([x, y, z]));
        if !props.vegetation {
            return Ok(false);
        }
        if let Some(c) = w.region.chunks.get(&(x >> 4, y >> 4)) {
            let i = ((x & 15) + 16 * (y & 15)) as usize;
            if c.nbt.ceiling.is_some()
                && !c.feature_top(i, w.p).is_some_and(|h| c.min + h as i32 >= z)
            {
                return Ok(false);
            }
        }
        let id = if props.contains_water {
            w.p.legacy_material(9, 0)?
        } else {
            w.p.materials().air
        };
        w.region.set_block(x, y, z, w.p.stored(id));
        Ok(true)
    }
    fn floating(&self, z: i32) -> Result<Option<bool>> {
        let [x, y, _] = self.point;
        let p = self.w.p.properties(self.w.id([x, y, z]));
        Ok((!p.contains_water).then_some(!p.lava && p.very_insubstantial))
    }
    fn fit_water(&mut self) -> Result<bool> {
        let bottom = self.variant.material(self.w.p, self.name, self.growth, 0)?;
        if self.w.p.properties(bottom).waterloggable {
            return Ok(true);
        }
        let available = self.water.unwrap() - self.point[2];
        if available <= 0 {
            return Ok(false);
        }
        if catalog::height(self.name, self.growth) > available {
            self.growth = available;
            return Ok(catalog::height(self.name, self.growth) <= available);
        }
        Ok(true)
    }
    fn farmland(&mut self, z: i32) -> Result<bool> {
        let [x, y, _] = self.point;
        let w = &mut self.w;
        if w.p.name(w.id([x, y, z])) != "farmland" {
            if !self.farmland {
                return Ok(false);
            }
            let id = w.p.intern("farmland[moisture=4]")?;
            w.region.set_block(x, y, z, w.p.stored(id));
        }
        Ok(true)
    }
}
