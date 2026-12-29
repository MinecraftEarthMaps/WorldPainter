// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractCavesExporter.decorateBlock and CaveDecorationSettings.
use super::*;
use crate::{mixed_material::NoiseHeightMap, object_stream::Node, random::Random};
use std::ops::RangeInclusive;

type Limits = Option<RangeInclusive<i32>>;
struct Patch {
    levels: Limits,
    noise: NoiseHeightMap,
    threshold: f64,
}
impl Patch {
    fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        enabled(&self.levels, z) && self.noise.value(x, y, (z * 2) as f32) >= self.threshold
    }
}
fn enabled(l: &Limits, z: i32) -> bool {
    l.as_ref().is_some_and(|range| range.contains(&z))
}
#[derive(Default)]
pub(super) struct Decorations {
    mushrooms: Limits,
    lichen: Limits,
    lush: Option<Patch>,
    drip: Option<Patch>,
}
impl Decorations {
    pub fn load(s: &Stream, setting: Handle, seed: i64) -> Result<Self> {
        let h = s.reference(setting, "decorationSettings");
        let mut out = Self::default();
        if h == Handle::default() {
            out.mushrooms = Some(i32::MIN..=i32::MAX);
            if setting == Handle::default() {
                out.lichen = out.mushrooms.clone();
            }
            return Ok(out);
        }
        let noises = s.entries(s.reference(h, "noiseSettingsMap"))?;
        for (k, v) in s.entries(s.reference(h, "enabledDecorations"))? {
            let levels = Some(match s.node(v) {
                Node::Null => i32::MIN..=i32::MAX,
                Node::PrimitiveArray(b'I', bytes) if bytes.len() >= 8 => {
                    i32::from_be_bytes(bytes[0..4].try_into()?)
                        ..=i32::from_be_bytes(bytes[4..8].try_into()?)
                }
                _ => return Err("invalid cave decoration height limits".into()),
            });
            match s.text(k) {
                Some("BROWN_MUSHROOM") => out.mushrooms = levels,
                Some("GLOW_LICHEN") => out.lichen = levels,
                Some("LUSH_CAVE_PATCHES" | "DRIPSTONE_CAVE_PATCHES") => {
                    let lush = s.text(k) == Some("LUSH_CAVE_PATCHES");
                    let (_, cfg) = noises
                        .iter()
                        .find(|(key, _)| s.text(*key) == s.text(k))
                        .ok_or("missing cave noise settings")?;
                    let patch = Patch {
                        levels,
                        noise: NoiseHeightMap::load(
                            s,
                            *cfg,
                            seed.wrapping_add(if lush { 1 } else { 2 }),
                        )?,
                        threshold: if lush { 600. } else { 675. },
                    };
                    if lush {
                        out.lush = Some(patch);
                    } else {
                        out.drip = Some(patch);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }
    pub fn active(&self) -> bool {
        self.mushrooms.is_some()
            || self.lichen.is_some()
            || self.lush.is_some()
            || self.drip.is_some()
    }
    pub fn decorate(
        &self,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
        rng: &mut Random,
        [x, y, z]: [i32; 3],
    ) -> Result<()> {
        let (min, max) = d.build_limits();
        let low = min + i32::from(!d.bottomless);
        if z < low || z >= max {
            return Ok(());
        }
        let Some(id) = r.block(x, y, z) else {
            return Ok(());
        };
        let wet = p.name(id) == "water";
        let lush = self.lush.as_ref().is_some_and(|a| a.contains(x, y, z));
        let drip = self.drip.as_ref().is_some_and(|a| a.contains(x, y, z));
        if lush || drip {
            if let Some(h) = d.int_height_at(x, y) {
                if z < ((h - d.top_layer.depth(x, y, h)) & !3) {
                    let c = r.chunks.get_mut(&(x >> 4, y >> 4)).unwrap();
                    c.biomes[((z >> 2) - (c.min >> 2)) as usize]
                        [((x & 15) / 4 + (y & 12)) as usize] = if lush { 175 } else { 174 };
                }
            }
        }
        if !wet && !p.properties(id).empty {
            return Ok(());
        }
        let lichen = enabled(&self.lichen, z);
        if r.block(x, y, z - 1).is_some_and(|i| support(p, i)) {
            let (space, water) = space(r, p, [x, y, z], 1, !wet);
            if enabled(&self.mushrooms, z) && rng.bounded(250) == 0 && !wet {
                r.set_block(x, y, z, p.intern("brown_mushroom")?);
                return Ok(());
            }
            if lichen && rng.bounded(250) == 0 {
                r.set_block(x, y, z, glow(p, "down", wet)?);
                return Ok(());
            }
            if drip && water <= 2 && rng.bounded(4) == 0 {
                for a in z + 1..=d.int_height_at(x, y).unwrap_or(z) {
                    let Some(i) = r.block(x, y, a) else { break };
                    if supports_drip(p.name(i)) || p.name(i) == "pointed_dripstone" {
                        let length = rng.bounded(space.min(5)) + 1;
                        spike(r, p, rng, [x, y, z], 1, length, low, max)?;
                        return Ok(());
                    }
                    if p.solid(i) {
                        break;
                    }
                }
            }
            if lush {
                if z > low {
                    r.set_block(x, y, z - 1, p.intern("moss_block")?);
                }
                floor(r, p, rng, [x, y, z], wet, space)?;
            }
        }
        if let Some(above) = r.block(x, y, z + 1).filter(|&i| support(p, i)) {
            let (space, dry) = space(r, p, [x, y, z], -1, !wet);
            if lichen && rng.bounded(250) == 0 {
                r.set_block(x, y, z, glow(p, "up", wet)?);
                return Ok(());
            }
            if drip && supports_drip(p.name(above)) && rng.bounded(4) == 0 {
                let length = rng.bounded(space.min(5)) + 1;
                spike(r, p, rng, [x, y, z], -1, length, low, max)?;
            }
            if lush {
                r.set_block(x, y, z + 1, p.intern("moss_block")?);
                if !wet {
                    match rng.bounded(50) {
                        0..=4 => {
                            let len = rng.bounded(dry.min(5)) + 1;
                            let mut plants = Random::unseeded();
                            for a in 0..len {
                                let berries = plants.bounded(4) == 0;
                                let state = if a == len - 1 {
                                    format!("cave_vines[age=0,berries={berries}]")
                                } else {
                                    format!("cave_vines_plant[berries={berries}]")
                                };
                                r.set_block(x, y, z - a, p.intern(&state)?);
                            }
                        }
                        5 => r.set_block(x, y, z, p.intern("spore_blossom")?),
                        _ => {}
                    }
                }
            }
        }
        if !lichen && !lush {
            return Ok(());
        }
        let mut dirs = [("", 0, 0); 4];
        let mut n = 0;
        for (face, a, b) in [
            ("north", x, y - 1),
            ("south", x, y + 1),
            ("east", x + 1, y),
            ("west", x - 1, y),
        ] {
            if r.block(a, b, z).is_some_and(|i| support(p, i)) {
                dirs[n] = (face, a, b);
                n += 1;
            }
        }
        if n > 0 && lichen && rng.bounded(250) == 0 {
            let face = dirs[rng.bounded(n as i32) as usize].0;
            r.set_block(x, y, z, glow(p, face, wet)?);
        }
        if lush {
            for &(_, a, b) in &dirs[..n] {
                r.set_block(a, b, z, p.intern("moss_block")?);
            }
        }
        Ok(())
    }
}
fn support(p: &NamedPalette, i: u16) -> bool {
    !p.properties(i).very_insubstantial && p.name(i) != "pointed_dripstone"
}
fn supports_drip(name: &str) -> bool {
    matches!(
        name,
        "bedrock"
            | "stone"
            | "granite"
            | "andesite"
            | "diorite"
            | "calcite"
            | "basalt"
            | "deepslate"
            | "nether_quartz_ore"
    ) || matches!(
        name.strip_prefix("deepslate_").unwrap_or(name),
        "coal_ore"
            | "iron_ore"
            | "gold_ore"
            | "redstone_ore"
            | "diamond_ore"
            | "lapis_ore"
            | "emerald_ore"
            | "copper_ore"
    )
}
fn space(r: &Region, p: &NamedPalette, [x, y, z]: [i32; 3], dir: i32, dry: bool) -> (i32, i32) {
    let mut count = 1;
    let mut depth = i32::from(dry);
    for i in 1..7 {
        let Some(id) = r.block(x, y, z + i * dir) else {
            break;
        };
        let wet = p.name(id) == "water";
        if !wet && !p.properties(id).empty {
            break;
        }
        if (dir == 1 && wet) || (dir == -1 && !wet && depth > 0) {
            depth += 1;
        }
        count += 1;
    }
    (count, depth)
}
fn glow(p: &mut NamedPalette, face: &str, wet: bool) -> Result<u16> {
    p.intern(&format!(
        "glow_lichen[down={},east={},north={},south={},up={},waterlogged={wet},west={}]",
        face == "down",
        face == "east",
        face == "north",
        face == "south",
        face == "up",
        face == "west"
    ))
}
fn floor(
    r: &mut Region,
    p: &mut NamedPalette,
    rng: &mut Random,
    [x, y, z]: [i32; 3],
    wet: bool,
    space: i32,
) -> Result<()> {
    if wet {
        let len = match rng.bounded(10) {
            0 | 1 if space > 1 => 2,
            2 | 3 if space > 2 => rng.bounded((space - 2).min(5)) + 3,
            _ => return Ok(()),
        };
        let face = ["north", "east", "south", "west"][Random::unseeded().bounded(4) as usize];
        for a in 0..len {
            let w = r.block(x, y, z + a).is_some_and(|i| p.name(i) == "water");
            let state = if len == 2 {
                let half = if a == 0 { "lower" } else { "upper" };
                format!("small_dripleaf[facing={face},half={half},waterlogged={w}]")
            } else if a == len - 1 {
                format!("big_dripleaf[facing={face},tilt=none,waterlogged={w}]")
            } else {
                format!("big_dripleaf_stem[facing={face},waterlogged={w}]")
            };
            r.set_block(x, y, z + a, p.intern(&state)?);
        }
    } else {
        match rng.bounded(20) {
            0..=2 => r.set_block(x, y, z, p.intern("grass")?),
            3..=5 if space > 1 => {
                r.set_block(x, y, z, p.intern("tall_grass[half=lower]")?);
                r.set_block(x, y, z + 1, p.intern("tall_grass[half=upper]")?);
            }
            6 => r.set_block(x, y, z, p.intern("flowering_azalea")?),
            7..=9 => r.set_block(x, y, z, p.intern("moss_carpet")?),
            _ => {}
        }
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn spike(
    r: &mut Region,
    p: &mut NamedPalette,
    rng: &mut Random,
    [x, y, z]: [i32; 3],
    dir: i32,
    mut len: i32,
    low: i32,
    max: i32,
) -> Result<()> {
    let stone = p.intern("dripstone_block")?;
    if (low..max).contains(&(z - dir)) {
        r.set_block(x, y, z - dir, stone);
    }
    let range = if dir > 0 { -2..=0 } else { 0..=2 };
    for dz in range {
        if !(low..max).contains(&(z + dz)) {
            continue;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                if dx == 0 && dy == 0 && dz == -dir || rng.bounded(3) == 0 {
                    continue;
                }
                if let Some(id) = r.block(x + dx, y + dy, z + dz) {
                    let props = p.properties(id);
                    if props.opacity == 15 && p.solid(id) && props.natural && id != stone {
                        r.set_block(x + dx, y + dy, z + dz, stone);
                    }
                }
            }
        }
    }
    for a in 0..if dir > 0 { len.max(3) } else { len } {
        let Some(i) = r.block(x, y, z + dir * a) else {
            len = a;
            break;
        };
        let props = p.properties(i);
        if !props.insubstantial && !props.empty && (dir < 0 || p.name(i) != "water") {
            len = a;
            break;
        }
    }
    let direction = if dir > 0 { "up" } else { "down" };
    for a in 0..len {
        let thickness = if a == len - 1 {
            "tip"
        } else if a == len - 2 {
            "frustum"
        } else if a == 0 {
            "base"
        } else {
            "middle"
        };
        let wet = r
            .block(x, y, z + dir * a)
            .is_some_and(|i| p.name(i) == "water");
        let state=format!("pointed_dripstone[thickness={thickness},vertical_direction={direction},waterlogged={wet}]");
        r.set_block(x, y, z + dir * a, p.intern(&state)?);
    }
    Ok(())
}
