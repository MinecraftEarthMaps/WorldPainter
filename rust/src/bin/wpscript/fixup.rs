// SPDX-License-Identifier: GPL-3.0-or-later
//! Run WorldPainter post-processing on columns supplied by scripts.
use rquickjs::{function::Func, Exception, Function, Object, Result};
use worldpainter::{
    anvil::Result as WorldResult,
    chunk_factory::MaterialId,
    materials::NamedPalette,
    post_process::{ColumnContext, PostProcessor},
};

fn processor(api: &Object<'_>) -> Result<PostProcessor> {
    let modes: [String; 5] = api
        .get::<_, Vec<String>>("modes")?
        .try_into()
        .map_err(|_| Exception::throw_message(api.ctx(), "Invalid post-processing modes"))?;
    Ok(PostProcessor::from_settings(
        modes.each_ref().map(String::as_str),
        api.get("flowWater")?,
        api.get("flowLava")?,
        api.get("persistent")?,
        api.get("removePlants")?,
    ))
}

struct ScriptColumn<'js> {
    x: i32,
    y: i32,
    min: i32,
    ids: Vec<MaterialId>,
    read: Function<'js>,
    lookup: Function<'js>,
    write: Function<'js>,
    highest: Function<'js>,
    isolated: Function<'js>,
    data: Function<'js>,
}
impl ScriptColumn<'_> {
    fn fetch(&mut self, p: &mut NamedPalette, i: usize, method: &str) -> WorldResult<MaterialId> {
        let key: usize = self
            .read
            .call((self.x, self.y, self.min + i as i32, method))?;
        if key == self.ids.len() {
            let row: Object = self.lookup.call((key,))?;
            let state: String = row.get("state")?;
            self.ids.push(p.script_material(&state, row.get("index")?)?);
        }
        self.ids
            .get(key)
            .copied()
            .ok_or_else(|| "Unknown column material".into())
    }
    fn put(&self, p: &NamedPalette, i: usize, id: MaterialId, data_only: bool) -> WorldResult<()> {
        self.write.call::<_, ()>((
            self.x,
            self.y,
            self.min + i as i32,
            p.state(id),
            p.script_index(id),
            data_only,
        ))?;
        Ok(())
    }
}
impl ColumnContext for ScriptColumn<'_> {
    fn read(&mut self, p: &mut NamedPalette, i: usize) -> WorldResult<MaterialId> {
        self.fetch(p, i, "scan")
    }
    fn material(&mut self, p: &mut NamedPalette, i: usize) -> WorldResult<MaterialId> {
        self.fetch(p, i, "material")
    }
    fn supported_sand(&mut self, p: &mut NamedPalette, i: usize) -> WorldResult<MaterialId> {
        self.fetch(p, i, "type")
    }
    fn upper_data(&mut self, i: usize, cached: u16) -> WorldResult<u16> {
        let data: u16 = self.data.call((self.x, self.y, self.min + i as i32))?;
        Ok((cached & !15) | (data & 15))
    }
    fn write(&mut self, p: &NamedPalette, i: usize, id: MaterialId) -> WorldResult<()> {
        self.put(p, i, id, false)
    }
    fn persistent_leaf(&mut self, p: &NamedPalette, i: usize, id: MaterialId) -> WorldResult<()> {
        self.put(p, i, id, true)
    }
    fn height(&mut self, _: &NamedPalette) -> WorldResult<usize> {
        let top: i32 = self.highest.call((self.x, self.y))?;
        Ok((i64::from(top) - i64::from(self.min) + 1).max(0) as usize)
    }
    fn isolated(&mut self, _: &NamedPalette, i: usize) -> WorldResult<bool> {
        Ok(self.isolated.call((self.x, self.y, self.min + i as i32))?)
    }
}

fn process_columns(api: Object<'_>) -> Result<()> {
    let fail = |msg: &str| Exception::throw_message(api.ctx(), msg);
    let post = processor(&api)?;
    let mut palette = NamedPalette::for_platform(api.get("version")?);
    let min: i32 = api.get("min")?;
    let max: i32 = api.get("max")?;
    let [x0, y0, low]: [i32; 3] = api
        .get::<_, Vec<i32>>("lo")?
        .try_into()
        .map_err(|_| fail("Invalid lower bounds"))?;
    let [x1, y1, high]: [i32; 3] = api
        .get::<_, Vec<i32>>("hi")?
        .try_into()
        .map_err(|_| fail("Invalid upper bounds"))?;
    let progress: Function = api.get("progress")?;
    let len = max
        .checked_sub(min)
        .filter(|&n| n >= 0)
        .ok_or_else(|| fail("Invalid column height"))? as usize;
    let range = low.saturating_sub(min).max(0) as usize
        ..high.saturating_sub(min).saturating_add(1).max(0) as usize;
    let mut column = ScriptColumn {
        x: x0,
        y: y0,
        min,
        ids: Vec::new(),
        read: api.get("read")?,
        lookup: api.get("lookup")?,
        write: api.get("write")?,
        highest: api.get("highest")?,
        isolated: api.get("isolated")?,
        data: api.get("data")?,
    };
    for x in x0..=x1 {
        column.x = x;
        for y in y0..=y1 {
            column.y = y;
            post.process_column(&mut column, &mut palette, len, range.clone())
                .map_err(|e| match e.downcast::<rquickjs::Error>() {
                    Ok(js) => *js,
                    Err(other) => fail(&other.to_string()),
                })?;
        }
        progress.call::<_, ()>((x,))?;
    }
    Ok(())
}

pub fn install(globals: &Object<'_>) -> Result<()> {
    globals.set("__postProcessColumns", Func::from(process_columns))
}
