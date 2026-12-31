// SPDX-License-Identifier: GPL-3.0-or-later
//! Script adapters for Plant.isValidFoundation and PlantLayerExporter.
use rquickjs::{function::Func, BigInt, Error, Function, Object, Result};
use worldpainter::plants::{
    placement::{self, PlantColumn},
    Foundation,
};

fn category(site: Object<'_>) -> Result<Option<&'static str>> {
    let soil: String = site.get("soil")?;
    Ok(Foundation {
        soil: &soil,
        solid: site.get("solid")?,
        opaque: site.get("opaque")?,
        natural: site.get("natural")?,
        wet: site.get("wet")?,
        lava: site.get("lava")?,
        sides_valid: site.get("sides")?,
    }
    .category(
        site.get("index")?,
        site.get("realised")?,
        site.get("check")?,
    ))
}

struct Column<'js> {
    clear: Function<'js>,
    floating: Function<'js>,
    fit: Function<'js>,
    farmland: Function<'js>,
}
impl PlantColumn for Column<'_> {
    type Error = Error;
    fn clear_vegetation(&mut self, z: i32) -> Result<bool> {
        self.clear.call((z,))
    }
    fn floating(&self, z: i32) -> Result<Option<bool>> {
        self.floating.call((z,))
    }
    fn fit_water(&mut self) -> Result<bool> {
        self.fit.call(())
    }
    fn farmland(&mut self, z: i32) -> Result<bool> {
        self.farmland.call((z,))
    }
}

fn export(api: Object<'_>) -> Result<()> {
    let seed = api.get::<_, BigInt>("seed")?.to_i64()?;
    let mut column = Column {
        clear: api.get("clear")?,
        floating: api.get("floating")?,
        fit: api.get("fit")?,
        farmland: api.get("farmland")?,
    };
    let select: Function = api.get("select")?;
    let render: Function = api.get("render")?;
    let reset: Function = api.get("reset")?;
    let max: i32 = api.get("max")?;
    let disabled: bool = api.get("disabled")?;
    let mut place = |x: i32, y: i32, h: i32, painted: bool| -> Result<()> {
        let kind: Option<String> = select.call((x, y, h))?;
        if let Some(z) = placement::anchor(&mut column, kind.as_deref(), h, max, painted, disabled)?
        {
            render.call::<_, ()>((z,))?;
        }
        Ok(())
    };
    if let Some(point) = api.get::<_, Option<Object>>("point")? {
        if placement::incidental(seed, api.get("intensity")?) {
            reset.call::<_, ()>((seed.wrapping_add(1).to_string(),))?;
            place(
                point.get("x")?,
                point.get("y")?,
                point.get::<_, i32>("z")?.wrapping_sub(1),
                false,
            )?;
        }
        return Ok(());
    }
    let tile: Function = api.get("tile")?;
    let height: Function = api.get("height")?;
    let min: i32 = api.get("min")?;
    let area: Object = api.get("area")?;
    let x: i32 = area.get("x")?;
    let y: i32 = area.get("y")?;
    let right = x.wrapping_add(area.get("width")?).wrapping_sub(1);
    let bottom = y.wrapping_add(area.get("height")?).wrapping_sub(1);
    for tx in (x >> 7)..=(right >> 7) {
        for ty in (y >> 7)..=(bottom >> 7) {
            if !tile.call::<_, bool>((tx, ty))? {
                continue;
            }
            reset.call::<_, ()>((placement::tile_seed(seed, tx, ty).to_string(),))?;
            for u in 0..128 {
                for v in 0..128 {
                    if let Some(h) = height.call::<_, Option<i32>>((u, v))? {
                        if h >= min && h < max - 1 {
                            place((tx << 7) | u, (ty << 7) | v, h, true)?
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__plantCategory", Func::from(category))?;
    globals.set("__exportPlants", Func::from(export))
}
