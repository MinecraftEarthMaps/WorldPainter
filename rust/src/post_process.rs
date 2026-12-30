// SPDX-License-Identifier: GPL-3.0-or-later
//! Java1_15PostProcessor and the block and fluid drop rules of PostProcessor.
mod legacy;
use crate::export::progress::{Pass, Reporter};
use crate::{
    anvil::Result,
    chunk_factory::{Columns, MaterialId, TerrainPalette},
    export::Region,
    materials::{legacy_state, NamedPalette},
    object_stream::{Handle, Stream},
};

#[derive(Clone, Copy, PartialEq)]
enum FloatMode {
    Leave,
    Drop,
    Support,
}
#[derive(Clone, Copy)]
struct Bounds {
    lo: [i32; 3],
    hi: [i32; 3],
}
impl Bounds {
    fn contains(&self, x: i32, y: i32) -> bool {
        (self.lo[0]..=self.hi[0]).contains(&x) && (self.lo[1]..=self.hi[1]).contains(&y)
    }
    fn vertical(&self, min: i32, len: usize) -> std::ops::Range<usize> {
        let start = self.lo[2].saturating_sub(min).max(0) as usize;
        let end = self.hi[2].saturating_sub(min).saturating_add(1).max(0) as usize;
        start.min(len)..end.min(len)
    }
}
pub struct PostProcessor {
    sand: FloatMode,
    gravel: FloatMode,
    cement: FloatMode,
    water: FloatMode,
    lava: FloatMode,
    flow_water: bool,
    flow_lava: bool,
    persistent: bool,
    leave_plants: bool,
}

// MC115AnvilChunk and MC118AnvilChunk each have a static RANDOM. A new
// tick consumes one draw even when scheduled during a later object fixup.
fn fluid_tick_delay(named_biomes: bool) -> i32 {
    use crate::random::Random;
    use std::sync::{LazyLock, Mutex};
    static MC115: LazyLock<Mutex<Random>> = LazyLock::new(|| Mutex::new(Random::unseeded()));
    static MC118: LazyLock<Mutex<Random>> = LazyLock::new(|| Mutex::new(Random::unseeded()));
    let random = if named_biomes { &MC118 } else { &MC115 };
    random.lock().unwrap_or_else(|e| e.into_inner()).bounded(30) + 1
}

fn large(name: &str) -> bool {
    matches!(
        name,
        "sunflower" | "lilac" | "tall_grass" | "large_fern" | "rose_bush" | "peony"
    )
}
// Java1_15PostProcessor repairs the legacy ID (175:8..15), not every
// modern upper flower. A modern mismatched pair must go through the normal
// half checks, even when the lower half belongs to a different species.
fn legacy_upper(p: &NamedPalette, id: MaterialId, below: MaterialId) -> bool {
    p.name(id) == "legacy:block_175"
        && crate::numbered::identity_number(p.state(id)).is_some_and(|n| n & 8 != 0)
        && crate::numbered::identity_number(p.state(below)).is_some_and(|n| n >> 4 == 175)
}

fn concrete_powder(name: &str) -> bool {
    matches!(
        name.strip_suffix("_concrete_powder"),
        Some(
            "white"
                | "orange"
                | "magenta"
                | "light_blue"
                | "yellow"
                | "lime"
                | "pink"
                | "gray"
                | "light_gray"
                | "cyan"
                | "purple"
                | "blue"
                | "brown"
                | "green"
                | "red"
                | "black"
        )
    )
}

fn property<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    state
        .split_once('[')?
        .1
        .trim_end_matches(']')
        .split(',')
        .filter_map(|f| f.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}
fn valid_plant(p: &NamedPalette, below: MaterialId, id: MaterialId, above: MaterialId) -> bool {
    let (name, base) = (p.name(id), p.name(below));
    let ground = p.properties(below);
    let natural = !ground.very_insubstantial && ground.opacity == 15 && ground.natural;
    let dirt = matches!(
        base,
        "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "rooted_dirt" | "moss_block" | "mud"
    );
    let soil = dirt || base == "farmland";
    if !base.contains(':') {
        let supported = match name {
            "dead_bush" => {
                dirt || matches!(base, "sand" | "red_sand" | "terracotta")
                    || base.ends_with("_terracotta")
            }
            "grass" | "fern" | "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet"
            | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy"
            | "cornflower" | "lily_of_the_valley" | "wither_rose" | "sweet_berry_bush" => soil,
            "red_mushroom" | "brown_mushroom" => matches!(
                base,
                "grass_block"
                    | "dirt"
                    | "podzol"
                    | "coarse_dirt"
                    | "mycelium"
                    | "stone"
                    | "granite"
                    | "diorite"
                    | "andesite"
            ),
            "wheat" => base == "farmland",
            n if large(n) => property(p.state(id), "half") != Some("lower") || soil,
            // These Java rules compare canonical Material constants by
            // identity, while their other alternatives match only the name.
            "cactus" => matches!(p.state(below), "sand" | "red_sand") || base == "cactus",
            "sugar_cane" => dirt || matches!(base, "sand" | "red_sand" | "sugar_cane"),
            "nether_wart" => p.state(below) == "soul_sand",
            "chorus_flower" | "chorus_plant" => {
                p.state(below) == "end_stone" || base == "chorus_plant"
            }
            "kelp" | "kelp_plant" | "tall_seagrass" => {
                natural || matches!(base, "kelp" | "kelp_plant" | "tall_seagrass")
            }
            "seagrass" | "sea_pickle" => natural,
            n if n
                .strip_prefix("dead_")
                .unwrap_or(n)
                .split_once('_')
                .is_some_and(|(kind, suffix)| {
                    matches!(kind, "tube" | "brain" | "bubble" | "fire" | "horn")
                        && matches!(suffix, "coral" | "coral_fan")
                }) =>
            {
                natural
            }
            "lily_pad" => ground.contains_water,
            _ => true,
        };
        if !supported {
            return false;
        }
    }
    let state = p.state(id);
    if p.properties(id).vegetation {
        let Some(half) = property(state, "half") else {
            return true;
        };
        if half == "upper" {
            return base == name && property(p.state(below), "half") == Some("lower");
        }
        let young = name == "pitcher_crop"
            && property(state, "age")
                .and_then(|age| age.parse::<i32>().ok())
                .is_some_and(|age| age < 3);
        return young
            || (p.name(above) == name && property(p.state(above), "half") == Some("upper"));
    }
    true
}
fn drop_block(r: &mut impl ColumnContext, i: usize, p: &mut NamedPalette) -> Result<()> {
    let air = p.materials().air;
    if i == 0 {
        return r.write(p, i, air);
    }
    let mut floor = i - 1;
    while floor > 0 {
        let id = r.material(p, floor)?;
        if p.properties(id).insubstantial {
            r.write(p, floor, air)?;
        } else if !matches!(p.name(id), "air" | "water" | "lava") {
            break;
        }
        floor -= 1;
    }
    if floor + 1 < i {
        let falling = r.material(p, i)?;
        r.write(p, i, air)?;
        r.write(p, floor + 1, falling)?;
    }
    Ok(())
}
fn drop_fluid(
    i: usize,
    p: &mut NamedPalette,
    mode: FloatMode,
    kind: &'static str,
    r: &mut impl ColumnContext,
) -> Result<()> {
    if mode == FloatMode::Support {
        return Err(
            format!("UnsupportedOperationException: Don't know how to support {kind} yet").into(),
        );
    }
    if mode != FloatMode::Drop {
        return Ok(());
    }
    let source = r.material(p, i)?;
    if i < 2 {
        return Ok(());
    }
    let lava = p.properties(source).lava;
    let fluid = if lava { "lava" } else { "water" };
    let falling = if p.numbered() {
        p.exact_number(if lava { (11 << 4) | 10 } else { (9 << 4) | 9 })?
    } else {
        p.intern(&if lava {
            legacy_state(11, 10)
        } else {
            legacy_state(9, 9)
        })?
    };
    let mut floor = i - 1;
    while floor > 0 {
        let old = r.material(p, floor)?;
        let info = p.properties(old);
        if !(info.empty || info.insubstantial && p.name(old) != fluid) {
            break;
        }
        r.write(p, floor, falling)?;
        floor -= 1;
    }
    if floor + 1 < i {
        let base = r.material(p, floor)?;
        if matches!(p.name(base), "grass_block" | "mycelium" | "farmland") {
            let dirt = p.intern("dirt")?;
            r.write(p, floor, dirt)?;
        }
    }
    Ok(())
}
fn sides(x: i32, y: i32) -> [(i32, i32); 4] {
    [
        (x.wrapping_sub(1), y),
        (x.wrapping_add(1), y),
        (x, y.wrapping_sub(1)),
        (x, y.wrapping_add(1)),
    ]
}
/// Synchronous world access. Indices are relative to the world's minimum height.
/// Numbered worlds use block type/data for scanning and material access for gravity.
pub trait ColumnContext {
    fn read(&mut self, p: &mut NamedPalette, i: usize) -> Result<MaterialId>;
    fn material(&mut self, p: &mut NamedPalette, i: usize) -> Result<MaterialId> {
        self.read(p, i)
    }
    fn write(&mut self, p: &NamedPalette, i: usize, id: MaterialId) -> Result<()>;
    fn isolated(&mut self, p: &NamedPalette, i: usize) -> Result<bool>;
    fn height(&mut self, p: &NamedPalette) -> Result<usize>;
    fn supported_sand(&mut self, p: &mut NamedPalette, i: usize) -> Result<MaterialId> {
        self.read(p, i)
    }
    fn upper_data(&mut self, _i: usize, cached: u16) -> Result<u16> {
        Ok(cached)
    }
    fn persistent_leaf(&mut self, p: &NamedPalette, i: usize, id: MaterialId) -> Result<()> {
        self.write(p, i, id)
    }
}

// Only skip a bottom prefix of inert, dry solids. No block in the
// prefix can change its predecessor, require support or admit a drop.
// A custom material definition may override even a built-in name.
fn stable_ground(p: &NamedPalette, id: MaterialId) -> bool {
    let m = p.properties(id);
    !m.very_insubstantial
        && !m.insubstantial
        && !m.empty
        && !m.any_water
        && !m.lava
        && !m.leaf
        && !m.vegetation
        && m.snowy.is_none()
        && matches!(
            p.name(id),
            "bedrock"
                | "stone"
                | "dirt"
                | "deepslate"
                | "andesite"
                | "granite"
                | "diorite"
                | "tuff"
                | "sandstone"
                | "netherrack"
                | "end_stone"
                | "clay"
        )
}

struct FluidColumn {
    x: i32,
    y: i32,
    levels: std::ops::Range<usize>,
}

struct RegionColumn<'a> {
    region: &'a mut Region,
    columns: &'a mut Columns,
    index: usize,
    height: usize,
    x: i32,
    y: i32,
    min: i32,
}
impl ColumnContext for RegionColumn<'_> {
    fn read(&mut self, _: &mut NamedPalette, i: usize) -> Result<MaterialId> {
        Ok(self.columns[self.index][i])
    }
    fn height(&mut self, _: &NamedPalette) -> Result<usize> {
        Ok(self.height)
    }
    fn isolated(&mut self, p: &NamedPalette, i: usize) -> Result<bool> {
        let z = self.min + i as i32;
        // Only fire needs horizontal reads. Make the current chunk visible
        // to the same region lookup used across chunk boundaries.
        let key = (self.x >> 4, self.y >> 4);
        std::mem::swap(
            self.columns,
            &mut self.region.chunks.get_mut(&key).unwrap().columns,
        );
        let isolated = sides(self.x, self.y).into_iter().all(|(a, b)| {
            self.region.block(a, b, z).is_none_or(|v| {
                if p.numbered() {
                    // Nonzero metadata on air does not support fire.
                    p.numbers()[v as usize].is_some_and(|n| n >> 4 == 0)
                } else {
                    p.properties(v).empty
                }
            })
        });
        std::mem::swap(
            self.columns,
            &mut self.region.chunks.get_mut(&key).unwrap().columns,
        );
        Ok(isolated)
    }
    fn write(&mut self, p: &NamedPalette, i: usize, id: MaterialId) -> Result<()> {
        if !p.numbered() && id == p.materials().air && self.columns[self.index][i] != id {
            self.region
                .chunks
                .get_mut(&(self.x >> 4, self.y >> 4))
                .unwrap()
                .nbt
                .mark_removed_block(self.min, self.min + i as i32);
        }
        self.columns[self.index][i] = id;
        Ok(())
    }
}

fn clear_block(r: &mut impl ColumnContext, p: &mut NamedPalette, i: usize) -> Result<MaterialId> {
    let current = r.material(p, i)?;
    let ids = p.materials();
    let id = if p.properties(current).contains_water {
        ids.water
    } else {
        ids.air
    };
    r.write(p, i, id)?;
    Ok(id)
}

impl PostProcessor {
    pub fn load(s: &Stream, dimension: Handle) -> Self {
        let settings = s.reference(dimension, "exportSettings");
        // Both Java post-processors fall back to JavaExportSettings defaults
        // when a different platform's settings object is attached.
        let h = if s.instance_of(
            settings,
            "org.pepsoft.worldpainter.platforms.JavaExportSettings",
        ) {
            settings
        } else {
            Handle::default()
        };
        Self::from_settings(
            [
                "waterMode",
                "lavaMode",
                "sandMode",
                "gravelMode",
                "cementMode",
            ]
            .map(|key| s.string_field(h, key).unwrap_or("")),
            s.int(h, "flowWater", 1) != 0,
            s.int(h, "flowLava", 1) != 0,
            s.int(h, "makeAllLeavesPersistent", 0) != 0,
            s.int(h, "leavePlants", 0) == 0,
        )
    }

    pub fn from_settings(
        [water, lava, sand, gravel, cement]: [&str; 5],
        flow_water: bool,
        flow_lava: bool,
        persistent: bool,
        remove_plants: bool,
    ) -> Self {
        let mode = |value: &str, default| match value {
            "DROP" => FloatMode::Drop,
            "SUPPORT" => FloatMode::Support,
            "LEAVE_FLOATING" => FloatMode::Leave,
            _ => default,
        };
        Self {
            sand: mode(sand, FloatMode::Leave),
            gravel: mode(gravel, FloatMode::Leave),
            cement: mode(cement, FloatMode::Leave),
            water: mode(water, FloatMode::Drop),
            lava: mode(lava, FloatMode::Drop),
            flow_water,
            flow_lava,
            persistent,
            leave_plants: !remove_plants,
        }
    }
    pub(crate) fn with_settings(
        mut self,
        options: &crate::export_settings::WorldExportSettings,
    ) -> Self {
        self.persistent |= options.skips(crate::export_settings::Step::Leaves);
        if options.leave_sand_floating {
            self.sand = FloatMode::Leave;
        }
        self
    }
    pub fn apply(&self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        self.apply_observed(r, p, Reporter::default())
    }
    pub(crate) fn apply_observed(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        report: Reporter<'_>,
    ) -> Result<()> {
        let (x, y) = (r.coords.0 * 512, r.coords.1 * 512);
        self.apply_bounds(
            r,
            p,
            Bounds {
                lo: [x, y, i32::MIN],
                hi: [x + 511, y + 511, i32::MAX],
            },
            report,
        )
    }
    pub fn after_object(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        mut lo: [i32; 3],
        mut hi: [i32; 3],
    ) -> Result<()> {
        lo[2] = lo[2].saturating_sub(1);
        hi[2] = hi[2].saturating_add(1);
        self.apply_bounds(r, p, Bounds { lo, hi }, Reporter::default())
    }
    fn apply_bounds(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        bounds: Bounds,
        report: Reporter<'_>,
    ) -> Result<()> {
        report.message(Pass::Post, "Post processing exported blocks (first pass)")?;
        let scale = if p.numbered() { 1. } else { 0.75 };
        let mut row = 0;
        let mut emit = |to: i32, fluids: bool| -> Result<()> {
            if report.observer.is_some() {
                while row < to {
                    row += 1;
                    let fraction = (row - if fluids { 512 } else { 0 }) as f32 / 512.;
                    report.fraction(
                        Pass::Post,
                        if fluids {
                            0.75 + 0.25 * fraction
                        } else {
                            scale * fraction
                        },
                    )?;
                }
            }
            Ok(())
        };
        let keys: Vec<_> = r
            .chunks
            .keys()
            .copied()
            .filter(|&(cx, cy)| {
                (bounds.lo[0] >> 4..=bounds.hi[0] >> 4).contains(&cx)
                    && (bounds.lo[1] >> 4..=bounds.hi[1] >> 4).contains(&cy)
            })
            .collect();
        let ground: Vec<_> = if p.numbered() || bounds.lo[2] != i32::MIN {
            Vec::new()
        } else {
            (0..p.state_count())
                .map(|id| stable_ground(p, id as MaterialId))
                .collect()
        };
        let schedule = !p.numbered() && (self.flow_water || self.flow_lava);
        let water = p.materials().water;
        let m = p.properties(water);
        let ordinary_water = !ground.is_empty()
            && m.contains_water
            && m.any_water
            && !m.leaf
            && !m.lava
            && !m.vegetation
            && m.snowy.is_none()
            && p.name(water) == "water";
        let mut wet = std::collections::BTreeMap::new();
        // Neighbour checks (notably unsupported fire) see the results of
        // earlier columns even across chunk boundaries.
        for (key, dx) in crate::export::column_strips(&keys) {
            if report.observer.is_some() {
                emit(key.0 * 16 + dx as i32 - bounds.lo[0], false)?;
            }
            let mut pending = schedule.then(|| wet.entry(key).or_insert_with(Vec::new));
            let chunk = r.chunks.get_mut(&key).unwrap();
            let min = chunk.min;
            let mut columns = std::mem::take(&mut chunk.columns);
            let len = columns.height();
            let result = (0..16).try_for_each(|dy| -> Result<()> {
                let index = dx + 16 * dy;
                let (x, y) = (key.0 * 16 + dx as i32, key.1 * 16 + dy as i32);
                if !bounds.contains(x, y) {
                    return Ok(());
                }
                let height = p.highest_non_air(&columns[index]).map_or(0, |i| i + 1);
                let mut range = bounds.vertical(min, height);
                // Java skips the bottom of the requested volume for ticks.
                // The first level above a skipped prefix is still eligible.
                let first_tick = range.start + 1;
                if !ground.is_empty() && range.start == 0 {
                    range.start = columns[index][..range.end]
                        .iter()
                        .position(|&id| !ground[id as usize])
                        .unwrap_or(range.end);
                }
                if range.is_empty() {
                    return Ok(());
                }
                // Plain water resting on an inert prefix cannot drop or
                // change its bed. Every level except the bottom is contained
                // by the one below. Still schedule the bottom in the usual
                // order, after adjacent columns have finished settling.
                if ordinary_water
                    && range.start > 0
                    && columns[index][range.clone()].iter().all(|&id| id == water)
                {
                    range.end = range.start + 1;
                } else {
                    self.process_column(
                        &mut RegionColumn {
                            region: r,
                            columns: &mut columns,
                            index,
                            height,
                            x,
                            y,
                            min,
                        },
                        p,
                        len,
                        range.clone(),
                    )?;
                }
                // Drops only write downwards and stop at the solid prefix.
                // Remember wet columns in chunk-local X/Y order. No later
                // column can edit this one, but its neighbours may change.
                if let Some(list) = &mut pending {
                    let col = &columns[index];
                    let start = first_tick.max(range.start);
                    if let Some(first) =
                        (start..range.end).find(|&i| self.flows(p.properties(col[i])))
                    {
                        list.push(FluidColumn {
                            x,
                            y,
                            levels: first..range.end,
                        });
                    }
                }
                Ok(())
            });
            r.chunks.get_mut(&key).unwrap().columns = columns;
            result?;
        }
        emit(512, false)?;
        if self.flow_water || self.flow_lava {
            report.message(Pass::Post, "Post processing exported blocks (fluids pass)")?;
            if p.numbered() {
                for strip in keys.chunk_by(|a, b| a.0 == b.0) {
                    if report.observer.is_some() {
                        emit(512 + strip[0].0 * 16 - bounds.lo[0], true)?;
                    }
                    self.legacy_fluids(r, p, strip, bounds)?;
                }
                return emit(1024, true);
            }
            for (key, pending) in wet {
                if report.observer.is_some() {
                    emit(512 + key.0 * 16 - bounds.lo[0], true)?;
                }
                if pending.is_empty() {
                    continue;
                }
                let mut ticks =
                    std::mem::take(&mut r.chunks.get_mut(&key).unwrap().nbt.fluid_ticks);
                self.fluid_ticks(r, key, p, pending, &mut ticks);
                r.chunks.get_mut(&key).unwrap().nbt.fluid_ticks = ticks;
            }
            emit(1024, true)
        } else {
            report.fraction(Pass::Post, 1.)
        }
    }

    fn flows(&self, m: crate::block_properties::Properties) -> bool {
        (self.flow_water && m.any_water) || (self.flow_lava && m.lava)
    }

    // PostProcessor.isWaterContained/isLavaContained and MC118AnvilChunk.addFluidTick.
    // This is a separate pass so containment sees all neighbouring columns after drops.
    fn fluid_ticks(
        &self,
        r: &Region,
        key: (i32, i32),
        p: &NamedPalette,
        pending: Vec<FluidColumn>,
        ticks: &mut Vec<fastnbt::Value>,
    ) {
        use fastnbt::{nbt, Value};
        let c = &r.chunks[&key];
        // MC115 and MC118 remove the first conflicting tick and append
        // the replacement. Delay compaction so stored indices remain valid.
        let mut removed = Vec::new();
        let mut positions = std::collections::HashMap::new();
        for (index, tick) in ticks.iter().enumerate() {
            if let Value::Compound(fields) = tick {
                if let (Some(Value::Int(x)), Some(Value::Int(y)), Some(Value::Int(z))) =
                    (fields.get("x"), fields.get("y"), fields.get("z"))
                {
                    positions.entry((*x, *y, *z)).or_insert(index);
                }
            }
        }
        for FluidColumn { x, y, levels } in pending {
            let col = &c.columns[((x & 15) + (y & 15) * 16) as usize];
            for i in levels {
                let id = col[i];
                let m = p.properties(id);
                if !self.flows(m) {
                    continue;
                }
                let water = self.flow_water && m.any_water;
                let z = c.min + i as i32;
                if contained(r, p, x, y, z, col[i - 1], water) {
                    continue;
                }
                let fluid = if water {
                    if m.contains_water {
                        "minecraft:water"
                    } else {
                        "minecraft:flowing_water"
                    }
                } else if property(p.state(id), "level").is_none_or(|v| v.parse::<i32>() == Ok(0)) {
                    "minecraft:lava"
                } else {
                    "minecraft:flowing_lava"
                };
                let old = positions.get(&(x, z, y)).copied();
                if let Some(index) = old {
                    if let Value::Compound(fields) = &ticks[index] {
                        if matches!(fields.get("i"),Some(Value::String(name)) if name==fluid) {
                            continue;
                        }
                    }
                }
                let delay = fluid_tick_delay(c.nbt.named_biomes);
                let tick = nbt!({"x":x,"y":z,"z":y,"i":fluid,"p":0i32,"t":delay});
                if let Some(index) = old {
                    removed.push(index);
                }
                ticks.push(tick);
            }
        }
        if !removed.is_empty() {
            let mut keep = vec![true; ticks.len()];
            for index in removed {
                keep[index] = false;
            }
            let mut keep = keep.into_iter();
            ticks.retain(|_| keep.next().unwrap());
        }
    }
    /// Prime the one-block lookahead before asking for the column height.
    /// A write may change any subsequent read on a script-provided world.
    pub fn process_column(
        &self,
        r: &mut impl ColumnContext,
        p: &mut NamedPalette,
        len: usize,
        mut range: std::ops::Range<usize>,
    ) -> Result<()> {
        if range.start >= len {
            return Ok(());
        }
        let ids = p.materials();
        let mut below = if range.start == 0 {
            ids.air
        } else {
            r.read(p, range.start - 1)?
        };
        let mut next = r.read(p, range.start)?;
        range.end = range.end.min(r.height(p)?).min(len);
        if p.numbered() {
            return self.legacy_column(r, p, len, range, below, next);
        }
        for i in range {
            let mut id = next;
            let above = if i + 1 < len {
                r.read(p, i + 1)?
            } else {
                ids.air
            };
            next = above;
            let info = p.properties(id);
            let base = p.name(below);
            if matches!(
                base,
                "grass_block" | "mycelium" | "farmland" | "dirt_path" | "grass_path"
            ) && (info.contains_water || p.state(id) == "ice" || info.opacity == 15)
            {
                below = p.intern("dirt")?;
                r.write(p, i - 1, below)?;
            } else if matches!(base, "warped_nylium" | "crimson_nylium") && info.opacity == 15 {
                below = p.intern("netherrack")?;
                r.write(p, i - 1, below)?;
            } else if self.persistent
                && info.leaf
                && property(p.state(id), "persistent") != Some("true")
            {
                id = p.with_property(id, "persistent", "true")?;
                r.write(p, i, id)?;
            }
            if let Some(snowy) = p.properties(below).snowy {
                let covered = matches!(p.name(id), "snow" | "snow_block" | "powder_snow");
                if covered != snowy {
                    below =
                        p.with_property(below, "snowy", if covered { "true" } else { "false" })?;
                    r.write(p, i - 1, below)?;
                }
            }
            if legacy_upper(p, id, below) {
                id = p.with_property(below, "half", "upper")?;
                r.write(p, i, id)?;
            }
            let ground = p.properties(below);
            let name = p.name(id);
            let float = match name {
                "sand" | "red_sand" => self.sand,
                "gravel" => self.gravel,
                n if concrete_powder(n) => self.cement,
                _ => FloatMode::Leave,
            };
            if ground.very_insubstantial && float != FloatMode::Leave {
                if float == FloatMode::Drop {
                    drop_block(r, i, p)?;
                    below = ids.air;
                    continue;
                }
                let sand = matches!(name, "sand" | "red_sand");
                id = p.intern(match name {
                    "red_sand" if p.state(id) == "red_sand" => "red_sandstone",
                    "sand" | "red_sand" => "sandstone",
                    _ => "stone",
                })?;
                r.write(p, i, id)?;
                if sand {
                    id = r.supported_sand(p, i)?;
                }
            } else if name == "lava" && ground.very_insubstantial && !ground.lava {
                drop_fluid(i, p, self.lava, "lava", r)?;
            } else if (name == "snow"
                && (ground.empty
                    || p.name(below) == "snow"
                    || matches!(p.state(below), "ice" | "packed_ice")))
                || (name == "fire"
                    && ground.empty
                    && p.properties(above).empty
                    && r.isolated(p, i)?)
            {
                id = clear_block(r, p, i)?;
            }
            if !self.leave_plants && !valid_plant(p, below, id, above) {
                id = clear_block(r, p, i)?;
            }
            if p.properties(id).contains_water
                && ground.very_insubstantial
                && !ground.contains_water
            {
                drop_fluid(i, p, self.water, "water", r)?;
            }
            below = id;
        }
        Ok(())
    }
}

fn contained(
    r: &Region,
    p: &NamedPalette,
    x: i32,
    y: i32,
    z: i32,
    below: MaterialId,
    water: bool,
) -> bool {
    let matches = |id| {
        if water {
            p.properties(id).any_water
        } else {
            p.properties(id).lava
        }
    };
    matches(below)
        || (!p.properties(below).very_insubstantial
            && sides(x, y).into_iter().all(|(a, b)| {
                r.block(a, b, z)
                    .is_some_and(|v| matches(v) || !p.properties(v).very_insubstantial)
            }))
}
