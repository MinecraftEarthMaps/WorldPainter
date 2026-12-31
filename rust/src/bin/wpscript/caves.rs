// SPDX-License-Identifier: GPL-3.0-or-later
//! Chunk traversal and script callbacks for the three cave exporters.
use rquickjs::{
    function::{Func, MutFn},
    BigInt, Error, Exception, Function, Object,
};
use worldpainter::{
    anvil::Result,
    caves::{Carver, CaveWorld, Decorations, Excavation, TunnelPass, TunnelWorld},
    export::Stage,
    materials::NamedPalette,
    mixed_material::NoiseHeightMap,
    plants::RealisedPlant,
    random::Random,
};

struct World<'js> {
    min: i32,
    max: i32,
    bottomless: bool,
    terrain: Function<'js>,
    depth: Function<'js>,
    ceiling: Function<'js>,
    read: Function<'js>,
    lookup: Function<'js>,
    write: Function<'js>,
    biome: Function<'js>,
    plant: Function<'js>,
    states: Vec<u16>,
    present: Function<'js>,
    painted: Function<'js>,
}
impl TunnelWorld for World<'_> {
    fn present(&self, cx: i32, cy: i32) -> Result<bool> {
        Ok(self.present.call((cx, cy))?)
    }
    fn painted(&self, x: i32, y: i32) -> Result<bool> {
        Ok(self.painted.call((x, y))?)
    }
}
impl CaveWorld for World<'_> {
    fn limits(&self) -> (i32, i32, bool) {
        (self.min, self.max, self.bottomless)
    }
    fn terrain(&self, x: i32, y: i32) -> Result<Option<i32>> {
        let h: i32 = self.terrain.call((x, y))?;
        Ok((h != i32::MIN).then_some(h))
    }
    fn depth(&self, x: i32, y: i32, h: i32) -> Result<i32> {
        Ok(self.depth.call((x, y, h))?)
    }
    fn ceiling(&self, x: i32, y: i32) -> Result<i32> {
        Ok(self.ceiling.call((x & 15, y & 15))?)
    }
    fn block(&mut self, x: i32, y: i32, z: i32, p: &mut NamedPalette) -> Result<Option<u16>> {
        if !(self.min..self.max).contains(&z) {
            return Ok(None);
        }
        let key: usize = self.read.call((x, y, z))?;
        if key == self.states.len() {
            let state: String = self.lookup.call((key,))?;
            self.states.push(p.intern(&state)?);
        }
        Ok(Some(*self.states.get(key).ok_or("invalid cave material")?))
    }
    fn set(&mut self, x: i32, y: i32, z: i32, id: u16, p: &NamedPalette) -> Result<()> {
        Ok(self.write.call((x, y, z, p.state(id)))?)
    }
    fn biome(&mut self, x: i32, y: i32, z: i32, id: u8) -> Result<()> {
        Ok(self.biome.call((x, y, z, id))?)
    }
    fn plant(
        &mut self,
        _: &mut NamedPalette,
        [x, y, z]: [i32; 3],
        name: &str,
        growth: i32,
    ) -> Result<()> {
        let index = RealisedPlant::catalog_index(name).ok_or("unknown cave plant")?;
        Ok(self
            .plant
            .call((x, y, z, index, growth, name == "cave_vines"))?)
    }
}

fn decorations(api: &Object, seed: i64) -> Result<Decorations> {
    let mut out = Decorations::default();
    let Some(settings) = api.get::<_, Option<Object>>("decorations")? else {
        return Ok(out);
    };
    let modern: bool = api.get("modern")?;
    let enabled: Object = settings.get("enabled")?;
    for (i, name) in [
        "BROWN_MUSHROOM",
        "GLOW_LICHEN",
        "LUSH_CAVE_PATCHES",
        "DRIPSTONE_CAVE_PATCHES",
    ]
    .into_iter()
    .enumerate()
    {
        if (i > 0 && !modern) || !enabled.contains_key(name)? {
            continue;
        }
        let limits = match enabled.get::<_, Option<Vec<i32>>>(name)? {
            None => i32::MIN..=i32::MAX,
            Some(pair) if pair.len() == 2 => pair[0]..=pair[1],
            _ => return Err("invalid cave decoration limits".into()),
        };
        let noise = if i >= 2 {
            let config: Object = settings.get::<_, Object>("noise")?.get(name)?;
            Some(NoiseHeightMap::configured(
                seed.wrapping_add(i as i64 - 1),
                config.get("range")?,
                config.get("roughness")?,
                config.get("scale")?,
            )?)
        } else {
            None
        };
        out.enable(name, limits, noise)?;
    }
    Ok(out)
}

fn rectangle(r: Object) -> Result<[i32; 4]> {
    Ok([r.get("x")?, r.get("y")?, r.get("width")?, r.get("height")?])
}

fn tunnels(
    api: &Object,
    w: &mut World,
    seed: i64,
    excavated: &mut Excavation,
    decorations: &Decorations,
) -> Result<()> {
    let mut p = NamedPalette::new(seed);
    let mut pass = TunnelPass {
        area: rectangle(api.get("area")?)?,
        exported: rectangle(api.get("exported")?)?,
        seed,
        bottom: api
            .get::<_, i32>("minimum")?
            .max(api.get::<_, i32>("dimensionMin")? + i32::from(!w.bottomless)),
        top: api
            .get::<_, i32>("maximum")?
            .min(api.get::<_, i32>("worldMax")? - 1),
        everywhere: api.get("everywhere")?,
        breaking: api.get("breaking")?,
        lava: api.get("lava")?,
        water: api.get("water")?,
        decorations,
        excavated,
    };
    if !api.get::<_, bool>("carving")? {
        return pass.decorate(w, &mut p);
    }
    let tile: Function = api.get("tile")?;
    let value: Function = api.get("strength")?;
    let height: Function = api.get("height")?;
    let ([left, top], [right, bottom]) = pass.spawn_bounds();
    for tx in left..=right {
        for ty in top..=bottom {
            if tile.call::<_, bool>((tx, ty))? {
                pass.spawn_tile(
                    w,
                    &mut p,
                    [tx, ty],
                    |u, v| Ok(value.call((u, v))?),
                    |u, v| Ok(height.call((u, v))?),
                )?;
            }
        }
    }
    Ok(())
}

fn render(api: &Object, excavated: &mut Excavation, decoration: &Decorations) -> Result<()> {
    let seed = api.get::<_, BigInt>("seed")?.to_i64()?;
    let mut w = World {
        min: api.get("min")?,
        max: api.get("max")?,
        bottomless: api.get("bottomless")?,
        terrain: api.get("terrain")?,
        depth: api.get("depth")?,
        ceiling: api.get("ceiling")?,
        read: api.get("read")?,
        lookup: api.get("lookup")?,
        write: api.get("write")?,
        biome: api.get("biome")?,
        plant: api.get("plant")?,
        states: vec![],
        present: api.get("present")?,
        painted: api.get("painted")?,
    };
    if api.get::<_, bool>("tunnels")? {
        return tunnels(api, &mut w, seed, excavated, decoration);
    }
    let carving = api.get::<_, bool>("carving")?;
    let stage = if carving {
        Stage::Carve
    } else {
        Stage::AddFeatures
    };
    let glass: bool = api.get("glass")?;
    let pass = Carver::configured(
        seed,
        api.get("chasms")?,
        api.get("minimum")?,
        api.get::<_, i32>("maximum")?.min(w.max - 1),
        api.get::<_, i32>("water")?.max(w.min - 1),
        api.get("lava")?,
        glass,
        api.get("breaking")?,
        api.get("leaveWater")?,
        decoration.clone(),
    );
    let mut rng = Random::new(seed.wrapping_add(38));
    let mut palette = NamedPalette::new(seed);
    let tile: Function = api.get("tile")?;
    let chunk: Function = api.get("chunk")?;
    let strength: Function = api.get("strength")?;
    let height: Function = api.get("height")?;
    let set_height: Function = api.get("setHeight")?;
    let area: Object = api.get("area")?;
    let x: i32 = area.get("x")?;
    let y: i32 = area.get("y")?;
    let right = x.wrapping_add(area.get("width")?).wrapping_sub(1) >> 4;
    let bottom = y.wrapping_add(area.get("height")?).wrapping_sub(1) >> 4;
    // AbstractLayerExporter visits tile X/Y before chunk X/Y. Decorations
    // share a single RNG across this traversal, even across tile boundaries.
    for tx in (x >> 7)..=(right >> 3) {
        for ty in (y >> 7)..=(bottom >> 3) {
            if !tile.call::<_, bool>((tx, ty))? {
                continue;
            }
            for cx in (tx * 8).max(x >> 4)..=(tx * 8 + 7).min(right) {
                for cy in (ty * 8).max(y >> 4)..=(ty * 8 + 7).min(bottom) {
                    if !chunk.call::<_, bool>((cx, cy))? {
                        continue;
                    }
                    for a in cx * 16..=cx * 16 + 15 {
                        for b in cy * 16..=cy * 16 + 15 {
                            let local = (a & 127, b & 127);
                            let Some(value) = strength.call::<_, Option<i32>>(local)? else {
                                continue;
                            };
                            if value > 0 {
                                let h = height.call(local)?;
                                pass.column(
                                    &mut w,
                                    &mut palette,
                                    &mut rng,
                                    stage,
                                    [a, b, h],
                                    value,
                                )?;
                            }
                            if carving && glass {
                                set_height.call::<_, ()>((a & 15, b & 15))?;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
fn script_error(api: &Object, e: Box<dyn std::error::Error>) -> Error {
    match e.downcast::<Error>() {
        Ok(err) => *err,
        Err(e) => Exception::throw_message(api.ctx(), &e.to_string()),
    }
}
pub fn install(globals: &Object<'_>) -> rquickjs::Result<()> {
    globals.set(
        "__newCaveExporter",
        Func::from(|api: Object| {
            let seed = api.get::<_, BigInt>("seed")?.to_i64()?;
            let decoration = decorations(&api, seed).map_err(|e| script_error(&api, e))?;
            let mut excavated = Excavation::default();
            // Repeated addFeatures calls see the same BitSet, as in Java. The
            // closure holds no JS references and dies with the exporter.
            Ok::<_, Error>(Func::from(MutFn::from(move |api: Object| {
                render(&api, &mut excavated, &decoration).map_err(|e| script_error(&api, e))
            })))
        }),
    )
}
