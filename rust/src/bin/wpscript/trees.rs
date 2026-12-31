// SPDX-License-Identifier: GPL-3.0-or-later
//! Bridge direct TreesExporter and TreeType calls to the native renderers.
use rquickjs::{
    function::{Func, MutFn, Opt},
    BigInt, Error, Exception, Function, Object,
};
use worldpainter::{
    anvil::Result,
    chunk_factory::MaterialId,
    materials::NamedPalette,
    random::Random,
    tile::{DECIDUOUS, JUNGLE, PINE, SWAMP},
    trees::{Kind, Pos, Tree, TreeBlocks, TreeTerrain, TreesExporter, World},
};

struct Blocks<'js> {
    read: Function<'js>,
    write: Function<'js>,
    states: Vec<MaterialId>,
    lookup: Function<'js>,
}
impl TreeBlocks for Blocks<'_> {
    fn read(&mut self, pos: Pos, p: &mut NamedPalette) -> Result<MaterialId> {
        let key: usize = self.read.call(pos)?;
        if key == self.states.len() {
            let name: String = self.lookup.call((key,))?;
            self.states.push(p.intern(&name)?);
        }
        self.states
            .get(key)
            .copied()
            .ok_or_else(|| "invalid tree material index".into())
    }
    fn write(&mut self, (x, y, z): Pos, id: MaterialId, p: &NamedPalette) -> Result<()> {
        Ok(self.write.call((x, y, z, p.state(id)))?)
    }
}
struct Terrain<'js> {
    height: Function<'js>,
    occupied: Function<'js>,
    min: i32,
    max: i32,
}
impl TreeTerrain for Terrain<'_> {
    fn minimum(&self) -> i32 {
        self.min
    }
    fn maximum(&self) -> i32 {
        self.max
    }
    fn height(&self, x: i32, y: i32) -> Result<i32> {
        Ok(self.height.call((x, y))?)
    }
    fn occupied(&self, x: i32, y: i32) -> Result<bool> {
        Ok(self.occupied.call((x, y))?)
    }
}

fn render(api: &Object<'_>, random: Option<&mut Random>) -> Result<()> {
    let mut blocks = Blocks {
        read: api.get("read")?,
        write: api.get("write")?,
        states: vec![],
        lookup: api.get("lookup")?,
    };
    let mut palette = NamedPalette::new(0);
    let mut world = World {
        region: &mut blocks,
        palette: &mut palette,
        min: api.get("min")?,
        max: api.get("max")?,
        floor: api.get("floor")?,
        dimension_max: api.get("dimensionMax")?,
    };
    if let Some(rng) = random {
        let kind = match api.get::<_, String>("kind")?.as_str() {
            "OakTree" => Kind::Oak,
            "BirchTree" => Kind::Birch,
            "PineTree" => Kind::Pine,
            "SwampTree" => Kind::Swamp,
            "JungleTree" => Kind::Jungle,
            "Bush" => Kind::Bush,
            _ => return Err("unknown tree type".into()),
        };
        let mut tree = Tree::new(kind, world.palette)?;
        if let Some(state) = api.get::<_, Option<String>>("leaves")? {
            tree.set_leaves(world.palette.intern(&state)?);
        }
        return tree.render(
            &mut world,
            (api.get("x")?, api.get("y")?, api.get("z")?),
            api.get("strength")?,
            rng,
        );
    }
    let layer = match api.get::<_, String>("layer")?.as_str() {
        "DeciduousForest" => DECIDUOUS,
        "PineForest" => PINE,
        "SwampLand" => SWAMP,
        "Jungle" => JUNGLE,
        _ => return Err("unknown tree layer".into()),
    };
    let pass = TreesExporter::configured(
        layer,
        api.get("hash")?,
        api.get("minimum")?,
        api.get("chance")?,
        api.get("depth")?,
        api.get("cap")?,
        api.get("incidence")?,
        api.get("threshold")?,
    )?;
    let terrain = Terrain {
        height: api.get("height")?,
        occupied: api.get("occupied")?,
        min: api.get("base")?,
        max: api.get("limit")?,
    };
    let seed = api.get::<_, BigInt>("seed")?.to_i64()?;
    let water: Function = api.get("water")?;
    if let Some(point) = api.get::<_, Option<Object>>("point")? {
        let x = point.get("x")?;
        let y = point.get("y")?;
        return pass.apply_at(
            &mut world,
            &terrain,
            seed,
            [x, y, point.get("z")?],
            api.get("intensity")?,
            || Ok(water.call((x, y))?),
        );
    }
    let area: Object = api.get("area")?;
    let left: i32 = area.get("x")?;
    let top: i32 = area.get("y")?;
    let right = left.wrapping_add(area.get("width")?);
    let bottom = top.wrapping_add(area.get("height")?);
    let strength: Function = api.get("value")?;
    let swamp: bool = api.get("swamp")?;
    for pads in [false, true] {
        if pads && !swamp {
            break;
        }
        for x in (left..right).step_by(16) {
            for y in (top..bottom).step_by(16) {
                pass.chunk(
                    &mut world,
                    &terrain,
                    seed,
                    [x, y],
                    pads,
                    |a, b| terrain.height(a, b),
                    |a, b| Ok(strength.call((a, b))?),
                    |a, b| Ok(water.call((a, b))?),
                )?;
            }
        }
    }
    Ok(())
}
fn run(api: Object<'_>, rng: Option<&mut Random>) -> rquickjs::Result<()> {
    render(&api, rng).map_err(|e| match e.downcast::<Error>() {
        Ok(original) => *original,
        Err(other) => Exception::throw_message(api.ctx(), &other.to_string()),
    })
}
pub fn install(globals: &Object<'_>) -> rquickjs::Result<()> {
    globals.set("__exportTrees", Func::from(|api: Object| run(api, None)))?;
    // Standalone TreeType.renderTree consumes the caller's java.util.Random,
    // including any previous pickTree draw and all branch and canopy draws.
    globals.set(
        "__treeRandom",
        Func::from(|seed: Option<String>| {
            let mut rng = seed
                .and_then(|s| s.parse().ok())
                .map_or_else(Random::unseeded, Random::new);
            Func::from(MutFn::from(
                move |bits: u32, api: Opt<Object>| -> rquickjs::Result<i32> {
                    if let Some(api) = api.0 {
                        run(api, Some(&mut rng))?;
                        Ok(0)
                    } else {
                        Ok(rng.next(bits.clamp(1, 32)) as i32)
                    }
                },
            ))
        }),
    )
}
