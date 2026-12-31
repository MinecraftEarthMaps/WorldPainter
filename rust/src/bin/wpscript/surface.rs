// SPDX-License-Identifier: GPL-3.0-or-later
//! Adapt script-provided MinecraftWorld and Dimension instances to the same
//! column scans used by region export. Callbacks can re-enter the script host.
use rquickjs::{function::Func, BigInt, Error, Function, Object, Result};
use worldpainter::{
    frost::{FrostBlock, FrostColumn, FrostPass, FrostWrite},
    river::{RiverBlock, RiverPass, RiverWorld},
    surface_layers::{Fluid, VoidEdge, VoidWorld},
};

fn coordinates(area: Object<'_>) -> Result<impl Iterator<Item = (i32, i32)>> {
    let x: i32 = area.get("x")?;
    let y: i32 = area.get("y")?;
    let right = x.wrapping_add(area.get("width")?);
    let bottom = y.wrapping_add(area.get("height")?);
    Ok((x..right).flat_map(move |i| (y..bottom).map(move |j| (i, j))))
}
fn columns(area: Object<'_>, mut visit: impl FnMut(i32, i32) -> Result<()>) -> Result<()> {
    for (x, y) in coordinates(area)? {
        visit(x, y)?;
    }
    Ok(())
}

struct ScriptRiver<'js> {
    min: i32,
    painted: Function<'js>,
    surface: Function<'js>,
    water: Function<'js>,
    lava: Function<'js>,
    flooded: Function<'js>,
    distance: Function<'js>,
    read: Function<'js>,
    write: Function<'js>,
}
impl RiverWorld for ScriptRiver<'_> {
    type Error = Error;
    fn minimum(&self) -> i32 {
        self.min
    }
    fn painted(&self, x: i32, y: i32) -> Result<bool> {
        self.painted.call((x, y))
    }
    fn surface(&self, x: i32, y: i32) -> Result<i32> {
        self.surface.call((x, y))
    }
    fn water(&self, x: i32, y: i32) -> Result<i32> {
        self.water.call((x, y))
    }
    fn lava(&self, x: i32, y: i32) -> Result<bool> {
        self.lava.call((x, y))
    }
    fn flooded(&self, x: i32, y: i32) -> Result<usize> {
        self.flooded.call((x, y))
    }
    fn distance(&self, x: i32, y: i32, limit: i32) -> Result<f32> {
        self.distance.call((x, y, limit))
    }
    fn read(&self, x: i32, y: i32, z: i32) -> Result<RiverBlock> {
        let flags: Object = self.read.call((x, y, z))?;
        Ok(RiverBlock {
            water: flags.get("water")?,
            ice: flags.get("ice")?,
            empty: flags.get("empty")?,
            very_insubstantial: flags.get("veryInsubstantial")?,
        })
    }
    fn write(&mut self, x: i32, y: i32, z: i32, block: u16) -> Result<()> {
        self.write.call((x, y, z, block))
    }
}
fn river(api: Object<'_>) -> Result<()> {
    // Indices into riverMaterials in layer_exporters.js.
    let mut pass = RiverPass::new(api.get::<_, BigInt>("seed")?.to_i64()?, 0, 1, [2, 3, 4, 5]);
    let mut world = ScriptRiver {
        min: api.get("min")?,
        painted: api.get("painted")?,
        surface: api.get("surface")?,
        water: api.get("water")?,
        lava: api.get("lava")?,
        flooded: api.get("flooded")?,
        distance: api.get("distance")?,
        read: api.get("read")?,
        write: api.get("write")?,
    };
    pass.render(&mut world, coordinates(api.get("area")?)?)
}

struct Frost<'js> {
    x: i32,
    y: i32,
    min: i32,
    max: i32,
    read: Function<'js>,
    write: Function<'js>,
    surface: Function<'js>,
    height: Function<'js>,
    nearby: Function<'js>,
}
impl FrostColumn for Frost<'_> {
    type Error = Error;
    fn limits(&self) -> (i32, i32) {
        (self.min, self.max)
    }
    fn read(&mut self, z: i32) -> Result<FrostBlock> {
        let flags: Object = self.read.call((self.x, self.y, z))?;
        Ok(FrostBlock {
            empty: flags.get("empty")?,
            insubstantial: flags.get("insubstantial")?,
            freezes: flags.get("freezes")?,
            supports: flags.get("supports")?,
            canopy: flags.get("canopy")?,
            replaceable: flags.get("replaceable")?,
        })
    }
    fn write(&mut self, z: i32, value: FrostWrite) -> Result<()> {
        let (name, layers) = match value {
            FrostWrite::Air => ("AIR", 0),
            FrostWrite::Ice => ("ICE", 0),
            FrostWrite::CanopySnow => ("SNOW", 1),
            FrostWrite::Snow(n) => ("layers", n),
        };
        self.write.call((self.x, self.y, z, name, layers))
    }
    fn surface(&self) -> Result<i32> {
        self.surface.call((self.x, self.y))
    }
    fn height(&self) -> Result<f32> {
        self.height.call((self.x, self.y))
    }
    fn nearby(&self) -> Result<i32> {
        self.nearby.call((self.x, self.y))
    }
}

fn frost(api: Object<'_>) -> Result<()> {
    let everywhere = api.get("everywhere")?;
    let mut pass = FrostPass::new(everywhere, api.get("mode")?, api.get("underTrees")?);
    let painted: Function = api.get("painted")?;
    let highest: Function = api.get("highest")?;
    let mut column = Frost {
        x: 0,
        y: 0,
        min: api.get("min")?,
        max: api.get("max")?,
        read: api.get("read")?,
        write: api.get("write")?,
        surface: api.get("surface")?,
        height: api.get("height")?,
        nearby: api.get("nearby")?,
    };
    columns(api.get("area")?, |x, y| {
        if everywhere || painted.call::<_, bool>((x, y))? {
            column.x = x;
            column.y = y;
            pass.paint_column(&mut column, highest.call((x, y))?)?;
        }
        Ok(())
    })
}

struct Void<'js> {
    min: i32,
    painted: Function<'js>,
    height: Function<'js>,
    highest: Function<'js>,
    fluid: Function<'js>,
    clear: Function<'js>,
    spill: Function<'js>,
}
impl VoidWorld for Void<'_> {
    type Error = Error;
    fn minimum(&self) -> i32 {
        self.min
    }
    fn is_void(&self, x: i32, y: i32) -> Result<bool> {
        self.painted.call((x, y))
    }
    fn height(&self, x: i32, y: i32) -> Result<f32> {
        self.height.call((x, y))
    }
    fn highest(&self, x: i32, y: i32) -> Result<i32> {
        self.highest.call((x, y))
    }
    fn fluid(&self, x: i32, y: i32, z: i32) -> Result<Option<Fluid>> {
        Ok(match self.fluid.call::<_, Option<bool>>((x, y, z))? {
            Some(true) => Some(Fluid::Water),
            Some(false) => Some(Fluid::Lava),
            None => None,
        })
    }
    fn clear(&mut self, x: i32, y: i32, depth: i32) -> Result<()> {
        self.clear.call((x, y, depth))
    }
    fn spill(&mut self, x: i32, y: i32, z: i32, fluid: Fluid) -> Result<()> {
        self.spill.call((x, y, z, fluid == Fluid::Water))
    }
}
fn void(api: Object<'_>) -> Result<()> {
    let pass = VoidEdge::new(
        api.get::<_, BigInt>("seed")?.to_i64()?,
        api.get("inverted")?,
    );
    let mut world = Void {
        min: api.get("min")?,
        painted: api.get("painted")?,
        height: api.get("height")?,
        highest: api.get("highest")?,
        fluid: api.get("fluid")?,
        clear: api.get("clear")?,
        spill: api.get("spill")?,
    };
    let distance: Function = api.get("distance")?;
    columns(api.get("area")?, |x, y| {
        if world.is_void(x, y)? && distance.call::<_, f32>((x, y))? < 2. {
            pass.process_edge(&mut world, x, y)?;
        }
        Ok(())
    })
}
pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__paintRiver", Func::from(river))?;
    globals.set("__paintFrost", Func::from(frost))?;
    globals.set("__carveVoid", Func::from(void))
}
