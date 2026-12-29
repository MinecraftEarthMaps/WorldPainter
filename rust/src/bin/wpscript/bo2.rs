// SPDX-License-Identifier: GPL-3.0-or-later
//! Drive script-provided Bo2ObjectProviders and MinecraftWorld instances.
//! The provider owns its own RNG. Never advance the placement RNG for a pick.
use rquickjs::{function::Func, BigInt, Exception, Function, Object, Result};
use wp_slope::{
    objects::{
        layer::{anchor_height, displace},
        transform::{Mirror, Transform},
    },
    random::Random,
};

struct Provider<'js> {
    min: i32,
    max: i32,
    select: Function<'js>,
    eligibility: Function<'js>,
    place: Function<'js>,
}
impl Provider<'_> {
    fn candidate(&self, rng: &mut Random, x: i32, y: i32) -> Result<()> {
        let obj: Object = self.select.call((x, y))?;
        let z = anchor_height(
            rng,
            obj.get("base")?,
            obj.get("offset")?,
            obj.get("variation")?,
        )
        .ok_or_else(|| Exception::throw_range(obj.ctx(), "Invalid object variation"))?;
        if !(self.min..self.max).contains(&z) {
            return Ok(());
        }
        let choices: i32 = self.eligibility.call((x, y, z))?;
        let floating = match choices {
            0 => return Ok(()),
            1 => false,
            2 => true,
            _ => rng.next(1) == 0,
        };
        let transform = Transform::random(
            rng,
            obj.get("both")?,
            obj.get("mirror")?,
            obj.get("rotate")?,
        );
        let axis = match transform.mirror {
            Mirror::None => 0,
            Mirror::X => 1,
            Mirror::Y => 2,
        };
        self.place.call((x, y, z, floating, axis, transform.turns))
    }
}

fn export(api: Object<'_>) -> Result<()> {
    let provider = Provider {
        min: api.get("min")?,
        max: api.get("max")?,
        select: api.get("select")?,
        eligibility: api.get("eligibility")?,
        place: api.get("place")?,
    };
    let seed = api.get::<_, BigInt>("seed")?.to_i64()?;
    let reset: Function = api.get("reset")?;
    let density: i32 = api.get("density")?;
    let bound = |n| {
        if n > 0 {
            Ok(n)
        } else {
            Err(Exception::throw_range(api.ctx(), "bound must be positive"))
        }
    };
    if let Some(point) = api.get::<_, Option<Object>>("point")? {
        let intensity: i32 = api.get("intensity")?;
        let mut rng = Random::new(seed);
        if intensity > 0
            && rng.bounded(bound(density.wrapping_mul(20))?)
                <= intensity.wrapping_mul(intensity) / 225
        {
            reset.call::<_, ()>((seed.wrapping_add(1).to_string(),))?;
            provider.candidate(&mut rng, point.get("x")?, point.get("y")?)?;
        }
        return Ok(());
    }
    let area: Object = api.get("area")?;
    let x: i32 = area.get("x")?;
    let y: i32 = area.get("y")?;
    let width: i32 = area.get("width")?;
    let height: i32 = area.get("height")?;
    let gx: i32 = api.get("gridX")?;
    let gy: i32 = api.get("gridY")?;
    let radius: i32 = api.get("radius")?;
    let present: Function = api.get("present")?;
    let value: Function = api.get("value")?;
    if gx == 0 || gy == 0 {
        return Err(Exception::throw_range(api.ctx(), "Invalid object grid"));
    }
    for cx in (x..x.wrapping_add(width)).step_by(16) {
        for cy in (y..y.wrapping_add(height)).step_by(16) {
            if !present.call::<_, bool>((cx >> 7, cy >> 7))? {
                continue;
            }
            let chunk = seed.wrapping_add(i64::from(cx >> 4) * 65537 + i64::from(cy >> 4) * 4099);
            let mut rng = Random::new(chunk);
            reset.call::<_, ()>((chunk.to_string(),))?;
            for xx in cx..cx.wrapping_add(16) {
                if xx.wrapping_rem(gx) != 0 {
                    continue;
                }
                for yy in cy..cy.wrapping_add(16) {
                    if yy.wrapping_rem(gy) != 0 {
                        continue;
                    }
                    let strength: i32 = value.call((xx, yy))?;
                    if strength <= 0
                        || rng.bounded(bound(density.wrapping_mul(64))?)
                            > strength.wrapping_mul(strength)
                    {
                        continue;
                    }
                    let (px, py) = if radius > 0 {
                        let pos = displace(&mut rng, xx, yy, radius);
                        if value.call::<_, i32>(pos)? <= 0 {
                            continue;
                        }
                        pos
                    } else {
                        (xx, yy)
                    };
                    provider.candidate(&mut rng, px, py)?;
                }
            }
        }
    }
    Ok(())
}

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__exportBo2", Func::from(export))
}
