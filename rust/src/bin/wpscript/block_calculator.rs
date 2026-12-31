// SPDX-License-Identifier: GPL-3.0-or-later
//! BlockPropertiesCalculator passes for live script chunks. Keep updates
//! visible to subsequent reads, including reads through the world boundary.
use rquickjs::{function::Func, Exception, Function, Object, Result};

use worldpainter::lighting::{LEAF_OFFSETS, LIGHT_OFFSETS};

struct Pass<'js> {
    material: Function<'js>,
    leaf: Function<'js>,
    light: Function<'js>,
    set: Function<'js>,
    height: Function<'js>,
    sky: bool,
    block: bool,
    distance: bool,
    remove: bool,
    water: i32,
    min: i32,
    max: i32,
}

type Pos = (i32, i32, i32);

impl<'js> Pass<'js> {
    fn loss(&self, m: &Object<'js>) -> Result<i32> {
        if m.get::<_, bool>("opaque")? {
            Ok(15)
        } else if m.get::<_, bool>("wet")? {
            Ok(self.water)
        } else {
            m.get("opacity")
        }
    }

    fn read(&self, (x, y, z): Pos, sky: bool) -> Result<i32> {
        if y < self.min {
            return Ok(0);
        }
        if y >= self.max {
            return Ok(if sky { 15 } else { 0 });
        }
        self.light.call((x, y, z, sky))
    }

    fn update(&self, (x, y, z): Pos, sky: bool, old: i32, value: i32) -> Result<bool> {
        if old == value {
            return Ok(false);
        }
        self.set.call((x, y, z, sky, value))
    }

    fn spread(&self, (x, y, z): Pos, sky: bool, loss: i32, water: bool) -> Result<i32> {
        let mut best = self.read((x, y + 1, z), sky)?;
        if sky
            && best == 15
            && water
            && self.water == 1
            && (y == self.max - 1
                || self
                    .material
                    .call::<_, Object>((x, y + 1, z))?
                    .get::<_, bool>("empty")?)
        {
            return Ok(15);
        }
        for &[dx, dy, dz] in &LIGHT_OFFSETS[1..] {
            if best == 15 {
                break;
            }
            best = best.max(self.read((x + dx, y + dy, z + dz), sky)?);
        }
        Ok((best - loss.max(1)).max(0))
    }

    fn leaf_distance(&self, (x, y, z): Pos, mut value: i32) -> Result<i32> {
        for [dx, dy, dz] in LEAF_OFFSETS {
            let pos = (x + dx, y + dy, z + dz);
            let candidate = if pos.1 < self.min || pos.1 >= self.max {
                7
            } else {
                let m: Object = self.material.call(pos)?;
                if m.get::<_, bool>("support")? {
                    1
                } else if m.get::<_, bool>("leaf")? {
                    m.get::<_, Option<i32>>("distance")?.map_or(7, |n| n + 1)
                } else {
                    7
                }
            };
            value = value.min(candidate);
            if value == 1 {
                break;
            }
        }
        Ok(value)
    }

    fn reset(&self, pos: Pos) -> Result<Object<'js>> {
        let m: Object = self.material.call(pos)?;
        if self.distance
            && m.get::<_, bool>("leaf")?
            && m.get::<_, Option<i32>>("distance")?.is_some()
        {
            self.leaf.call((pos.0, pos.1, pos.2, -1))
        } else {
            Ok(m)
        }
    }

    // firstPass(Chunk) scans horizontal planes down from a section boundary.
    fn initialise(&self, highest: i32) -> Result<Vec<i32>> {
        let mut daylight = [true; 256];
        let mut heights = [highest.clamp(self.min, self.max - 1); 256];
        let mut low = self.max - 1;
        let mut high = self.min;
        let top = highest.clamp(self.min - 1, self.max - 1) | 15;
        for y in (self.min..=top).rev() {
            for x in 0..16 {
                for z in 0..16 {
                    let i = (x * 16 + z) as usize;
                    let pos = (x, y, z);
                    let m = self.reset(pos)?;
                    if self.distance && m.get::<_, bool>("leaf")? {
                        low = low.min(y);
                        high = high.max(y);
                    }
                    if self.sky {
                        let old = self.read(pos, true)?;
                        let loss = self.loss(&m)?;
                        if !m.get::<_, bool>("opaque")? {
                            low = low.min(y)
                        }
                        let value = if loss == 0 && daylight[i] {
                            heights[i] = y;
                            15
                        } else {
                            if loss > 0 {
                                high = high.max(y)
                            }
                            daylight[i] = false;
                            0
                        };
                        self.update(pos, true, old, value)?;
                    }
                    if self.block {
                        let value = m.get("emission")?;
                        if value > 0 {
                            low = low.min(y);
                            high = high.max(y)
                        }
                        self.update(pos, false, self.read(pos, false)?, value)?;
                    }
                }
            }
        }
        if self.sky {
            for (i, h) in heights.into_iter().enumerate() {
                self.height.call::<_, ()>((i / 16, i % 16, h))?;
            }
        }
        Ok(vec![low, high])
    }

    fn propagate(&self, pos: Pos) -> Result<bool> {
        let mut m: Object = self.material.call(pos)?;
        let mut changed = false;
        if self.distance && m.get::<_, bool>("leaf")? {
            let old = m.get::<_, Option<i32>>("distance")?.unwrap_or(8);
            let value = self.leaf_distance(pos, old)?;
            if value != old {
                m = self.leaf.call((pos.0, pos.1, pos.2, value))?;
                changed = m.get::<_, Option<i32>>("distance")? == Some(value);
            }
        }
        let loss = self.loss(&m)?;
        let opaque = m.get::<_, bool>("opaque")?;
        if self.sky {
            let old = self.read(pos, true)?;
            let value = if opaque {
                0
            } else if old == 15 {
                15
            } else {
                self.spread(pos, true, loss, m.get("water")?)?
            };
            changed |= self.update(pos, true, old, value)?;
        }
        if self.block {
            let old = self.read(pos, false)?;
            let value = if !opaque {
                old.max(self.spread(pos, false, loss, false)?)
            } else if m.get::<_, i32>("emission")? > 0 {
                old
            } else {
                0
            };
            changed |= self.update(pos, false, old, value)?;
        }
        Ok(changed)
    }

    fn finalise(&self, pos: Pos) -> Result<()> {
        let m: Object = self.material.call(pos)?;
        if self.remove
            && m.get::<_, bool>("leaf")?
            && m.get::<_, Option<i32>>("distance")?.is_some_and(|n| n > 6)
            && !m.get::<_, bool>("persistent")?
        {
            self.leaf.call::<_, ()>((pos.0, pos.1, pos.2, 0))?;
            if self.sky {
                let old = self.read(pos, true)?;
                if old < 15 {
                    self.update(pos, true, old, self.spread(pos, true, 0, false)?)?;
                }
            }
            if self.block {
                self.update(
                    pos,
                    false,
                    self.read(pos, false)?,
                    self.spread(pos, false, 0, false)?,
                )?;
            }
        } else if self.sky && m.get::<_, bool>("receives")? {
            let above = self.read((pos.0, pos.1 + 1, pos.2), true)?;
            let value = if above == 15 { 15 } else { (above - 1).max(0) };
            self.set.call::<_, ()>((pos.0, pos.1, pos.2, true, value))?;
        }
        Ok(())
    }
}

fn run(api: Object<'_>, stage: i32, low: i32, high: i32) -> Result<Vec<i32>> {
    let pass = Pass {
        material: api.get("material")?,
        leaf: api.get("leaf")?,
        light: api.get("light")?,
        set: api.get("set")?,
        height: api.get("height")?,
        sky: api.get("sky")?,
        block: api.get("block")?,
        distance: api.get("distance")?,
        remove: api.get("remove")?,
        water: api.get("water")?,
        min: api.get("min")?,
        max: api.get("max")?,
    };
    if pass.min >= pass.max || pass.min == i32::MIN {
        return Err(Exception::throw_range(api.ctx(), "Invalid build limits"));
    }
    if stage == 0 {
        return pass.initialise(high);
    }
    let (mut first, mut last) = (pass.max, pass.min - 1);
    let above_world: Function = api.get("above")?;
    if high >= low {
        for x in 0..16 {
            for z in 0..16 {
                let mut above = if stage == 1 {
                    if high >= pass.max - 1 {
                        15
                    } else {
                        above_world.call::<_, i32>((x, high + 1, z))?
                    }
                } else {
                    0
                };
                for y in (low..=high).rev() {
                    let pos = (x, y, z);
                    match stage {
                        1 => {
                            let m = pass.reset(pos)?;
                            if pass.sky {
                                let loss = pass.loss(&m)?;
                                if above != 15 || loss != 0 {
                                    above = (above - loss.max(1)).max(0)
                                }
                                pass.update(pos, true, pass.read(pos, true)?, above)?;
                            }
                            if pass.block {
                                pass.update(
                                    pos,
                                    false,
                                    pass.read(pos, false)?,
                                    m.get("emission")?,
                                )?;
                            }
                        }
                        2 => {
                            if pass.propagate(pos)? {
                                first = first.min(y);
                                last = last.max(y);
                            }
                        }
                        _ => pass.finalise(pos)?,
                    }
                }
            }
        }
    }
    Ok(vec![first, last])
}

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__blockPropertiesPass", Func::from(run))
}
