// SPDX-License-Identifier: GPL-3.0-or-later
//! Java1_15PostProcessor and the block and fluid drop rules of PostProcessor.
mod legacy;
use crate::export::progress::{Pass, Reporter};
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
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
fn drop_block(
    col: &mut [MaterialId],
    i: usize,
    p: &NamedPalette,
    mut write: impl FnMut(usize, MaterialId),
) {
    let air = p.materials().air;
    if i == 0 {
        write(i, air);
        col[i] = air;
        return;
    }
    let mut floor = i - 1;
    while floor > 0 {
        let id = col[floor];
        if p.properties(id).insubstantial {
            if id != air {
                write(floor, air);
            }
            col[floor] = air;
        } else if !matches!(p.name(id), "air" | "water" | "lava") {
            break;
        }
        floor -= 1;
    }
    if floor + 1 < i {
        let falling = col[i];
        write(i, air);
        col[i] = air;
        write(floor + 1, falling);
        col[floor + 1] = falling;
    }
}
fn drop_fluid(
    col: &mut [MaterialId],
    i: usize,
    p: &mut NamedPalette,
    mode: FloatMode,
    r: &mut impl ColumnContext,
) -> Result<()> {
    if mode == FloatMode::Support {
        return Err("WorldPainter does not support the SUPPORT mode for fluids".into());
    }
    if mode != FloatMode::Drop || i < 2 {
        return Ok(());
    }
    let lava = p.properties(col[i]).lava;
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
        let old = col[floor];
        let info = p.properties(old);
        if !(info.empty || info.insubstantial && p.name(old) != fluid) {
            break;
        }
        col[floor] = falling;
        r.record(floor, falling);
        floor -= 1;
    }
    if floor + 1 < i && matches!(p.name(col[floor]), "grass_block" | "mycelium" | "farmland") {
        col[floor] = p.intern("dirt")?;
        r.record(floor, col[floor]);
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
// Only unsupported fire needs adjacent columns in the first pass.
// Script worlds supply the isolated levels, while exported regions also
// track removed blocks for section bookkeeping.
trait ColumnContext {
    fn isolated(&self, p: &NamedPalette, x: i32, y: i32, z: i32) -> bool;
    fn record(&mut self, _i: usize, _id: MaterialId) {}
    fn removed(&mut self, _x: i32, _y: i32, _min: i32, _z: i32) {}
}

impl ColumnContext for Region {
    fn isolated(&self, p: &NamedPalette, x: i32, y: i32, z: i32) -> bool {
        sides(x, y).into_iter().all(|(a, b)| {
            self.block(a, b, z).is_none_or(|v| {
                if p.numbered() {
                    // Nonzero metadata on air does not support fire.
                    p.numbers()[v as usize].is_some_and(|n| n >> 4 == 0)
                } else {
                    p.properties(v).empty
                }
            })
        })
    }
    fn removed(&mut self, x: i32, y: i32, min: i32, z: i32) {
        self.chunks
            .get_mut(&(x >> 4, y >> 4))
            .unwrap()
            .nbt
            .mark_removed_block(min, z);
    }
}

struct ScriptColumn<'a> {
    isolated: &'a [i32],
    edits: &'a mut Vec<(usize, MaterialId)>,
}
impl ColumnContext for ScriptColumn<'_> {
    fn record(&mut self, i: usize, id: MaterialId) {
        self.edits.push((i, id));
    }
    fn isolated(&self, _: &NamedPalette, _: i32, _: i32, z: i32) -> bool {
        self.isolated.contains(&z)
    }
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
        // Neighbour checks (notably unsupported fire) see the results of
        // earlier columns even across chunk boundaries.
        for (key, dx) in crate::export::column_strips(&keys) {
            if report.observer.is_some() {
                emit(key.0 * 16 + dx as i32 - bounds.lo[0], false)?;
            }
            let min = r.chunks[&key].min;
            for dy in 0..16 {
                let i = dx + 16 * dy;
                let (x, y) = (key.0 * 16 + dx as i32, key.1 * 16 + dy as i32);
                if !bounds.contains(x, y) {
                    continue;
                }
                let mut col = std::mem::take(&mut r.chunks.get_mut(&key).unwrap().columns[i]);
                let result = if p.numbered() {
                    self.legacy_column(r, p, &mut col, x, y, min, bounds)
                } else {
                    self.column(r, p, &mut col, x, y, min, bounds)
                };
                r.chunks.get_mut(&key).unwrap().columns[i] = col;
                result?;
            }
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
            let mut random = crate::random::Random::unseeded();
            for key in keys {
                if report.observer.is_some() {
                    emit(512 + key.0 * 16 - bounds.lo[0], true)?;
                }
                let mut ticks =
                    std::mem::take(&mut r.chunks.get_mut(&key).unwrap().nbt.fluid_ticks);
                self.fluid_ticks(r, key, p, &mut random, bounds, &mut ticks);
                r.chunks.get_mut(&key).unwrap().nbt.fluid_ticks = ticks;
            }
            emit(1024, true)
        } else {
            report.fraction(Pass::Post, 1.)
        }
    }

    // PostProcessor.isWaterContained/isLavaContained and MC118AnvilChunk.addFluidTick.
    // This is a separate pass so containment sees all neighbouring columns after drops.
    fn fluid_ticks(
        &self,
        r: &Region,
        key: (i32, i32),
        p: &NamedPalette,
        random: &mut crate::random::Random,
        bounds: Bounds,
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
        for dx in 0..16 {
            for dy in 0..16 {
                let (x, y) = (key.0 * 16 + dx, key.1 * 16 + dy);
                if !bounds.contains(x, y) {
                    continue;
                }
                let col = &c.columns[(dx + dy * 16) as usize];
                let Some(top) = p.highest_non_air(col) else {
                    continue;
                };
                for i in bounds.vertical(c.min, top + 1).skip(1) {
                    let id = col[i];
                    let m = p.properties(id);
                    let water = self.flow_water && m.any_water;
                    if !water && !(self.flow_lava && m.lava) {
                        continue;
                    }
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
                    } else if property(p.state(id), "level")
                        .is_none_or(|v| v.parse::<i32>() == Ok(0))
                    {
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
                    let tick =
                        nbt!({"x":x,"y":z,"z":y,"i":fluid,"p":0i32,"t":(random.bounded(30)+1)});
                    if let Some(index) = old {
                        removed.push(index);
                    }
                    ticks.push(tick);
                }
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
    /// Apply the same first pass to one script column, including its
    /// foundation below the requested inclusive height range.
    pub fn script_column(
        &self,
        p: &mut NamedPalette,
        col: &mut [MaterialId],
        min: i32,
        [low, high]: [i32; 2],
        isolated: &[i32],
        edits: &mut Vec<(usize, MaterialId)>,
    ) -> Result<()> {
        let bounds = Bounds {
            lo: [0, 0, low],
            hi: [0, 0, high],
        };
        let mut context = ScriptColumn { isolated, edits };
        if p.numbered() {
            self.legacy_column(&mut context, p, col, 0, 0, min, bounds)
        } else {
            self.column(&mut context, p, col, 0, 0, min, bounds)
        }
    }

    fn column(
        &self,
        r: &mut impl ColumnContext,
        p: &mut NamedPalette,
        col: &mut [MaterialId],
        x: i32,
        y: i32,
        min: i32,
        bounds: Bounds,
    ) -> Result<()> {
        let ids = p.materials();
        let Some(top) = p.highest_non_air(col) else {
            return Ok(());
        };
        let range = bounds.vertical(min, top + 1);
        let mut below = if range.start == 0 {
            ids.air
        } else {
            col[range.start - 1]
        };
        for i in range {
            let mut id = col[i];
            let above = col.get(i + 1).copied().unwrap_or(ids.air);
            let info = p.properties(id);
            let base = p.name(below);
            if matches!(
                base,
                "grass_block" | "mycelium" | "farmland" | "dirt_path" | "grass_path"
            ) && (info.contains_water || p.state(id) == "ice" || info.opacity == 15)
            {
                below = p.intern("dirt")?;
                col[i - 1] = below;
                r.record(i - 1, below);
            } else if matches!(base, "warped_nylium" | "crimson_nylium") && info.opacity == 15 {
                below = p.intern("netherrack")?;
                col[i - 1] = below;
                r.record(i - 1, below);
            } else if self.persistent
                && info.leaf
                && property(p.state(id), "persistent") != Some("true")
            {
                id = p.with_property(id, "persistent", "true")?;
            }
            if let Some(snowy) = p.properties(below).snowy {
                let covered = matches!(p.name(id), "snow" | "snow_block" | "powder_snow");
                if covered != snowy {
                    below =
                        p.with_property(below, "snowy", if covered { "true" } else { "false" })?;
                    col[i - 1] = below;
                    r.record(i - 1, below);
                }
            }
            if legacy_upper(p, id, below) {
                id = p.with_property(below, "half", "upper")?;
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
                    drop_block(col, i, p, |j, value| {
                        if value == ids.air {
                            r.removed(x, y, min, min + j as i32);
                        }
                        r.record(j, value);
                    });
                    below = ids.air;
                    continue;
                }
                id = p.intern(match name {
                    "red_sand" if p.state(id) == "red_sand" => "red_sandstone",
                    "sand" | "red_sand" => "sandstone",
                    _ => "stone",
                })?;
            } else if name == "lava" && ground.very_insubstantial && !ground.lava {
                drop_fluid(col, i, p, self.lava, r)?;
            } else if (name == "snow"
                && (ground.empty
                    || p.name(below) == "snow"
                    || matches!(p.state(below), "ice" | "packed_ice")))
                || (name == "fire"
                    && ground.empty
                    && p.properties(above).empty
                    && r.isolated(p, x, y, min + i as i32))
            {
                id = if p.properties(id).contains_water {
                    ids.water
                } else {
                    ids.air
                };
            }
            // Java checks support by block name even for non-vegetation such as dead coral.
            if !self.leave_plants && !valid_plant(p, below, id, above) {
                id = if p.properties(id).contains_water {
                    ids.water
                } else {
                    ids.air
                };
            }
            if id == ids.air && col[i] != ids.air {
                r.removed(x, y, min, min + i as i32);
            }
            if col[i] != id {
                r.record(i, id);
            }
            col[i] = id;
            if p.properties(id).contains_water
                && ground.very_insubstantial
                && !ground.contains_water
            {
                drop_fluid(col, i, p, self.water, r)?;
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
