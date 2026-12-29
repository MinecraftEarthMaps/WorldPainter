// SPDX-License-Identifier: GPL-3.0-or-later
//! Java1_2PostProcessor for MCRegion and numbered Anvil chunks.
use super::*;

// Block.java BLOCK_TRANSPARENCY and BLOCKS[].veryInsubstantial.
// Unknown IDs do not replace covered grass or trigger gravity.
fn opaque(block: u16) -> bool {
    matches!(block,1..=5|7|12..=17|19|21..=25|29|35|41..=49|52|53|56..=58|60..=62|67|73|74|80|82|84|87..=89|91|95|97..=100|103|108..=110|112|114|120|121|123..=126|128|129|133..=138|145|152|153|155|156|159|162..=164|168..=170|172..=174|179..=182|201..=206|208..=211|213..=216|235..=252|255)
}
fn very_insubstantial(block: u16) -> bool {
    matches!(block,0|6|8..=11|18|30..=32|37..=40|51|59|78|80|81|83|86|103..=106|111|115|127|141|142|161|175|199|200|207|217)
}

fn combined(p: &NamedPalette, id: MaterialId) -> Result<u16> {
    p.numbers()[id as usize]
        .ok_or_else(|| format!("no numeric block ID for {}", p.state(id)).into())
}

fn valid_legacy_plant(p: &NamedPalette, below: MaterialId, base: u16, n: u16, above: u16) -> bool {
    let block = n >> 4;
    let modded = base > 255 || p.name(below).starts_with("legacy:");
    // A double plant's two halves must be paired even on a modded foundation.
    if block == 175 {
        if n & 8 != 0 {
            return base == 175;
        }
        if above >> 4 != 175 || above & 8 == 0 {
            return false;
        }
    }
    if modded {
        return true;
    }
    match block {
        32 => matches!(base, 12 | 3 | 159 | 172), // Dead shrub
        31 | 37 | 38 | 175 => matches!(base, 2 | 3),
        39 | 40 => matches!(base, 2 | 3 | 110 | 1),
        59 => base == 60,
        81 => matches!(base, 12 | 81),
        83 => matches!(base, 2 | 3 | 12 | 83),
        115 => base == 88,
        199 | 200 => matches!(base, 121 | 199),
        111 => p.properties(below).contains_water,
        _ => true,
    }
}

impl PostProcessor {
    pub(super) fn legacy_column(
        &self,
        r: &Region,
        p: &mut NamedPalette,
        col: &mut [MaterialId],
        x: i32,
        y: i32,
        bounds: Bounds,
    ) -> Result<()> {
        let air = p.materials().air;
        let Some(top) = p.highest_non_air(col) else {
            return Ok(());
        };
        let range = bounds.vertical(0, top + 1);
        let mut below = if range.start == 0 {
            air
        } else {
            col[range.start - 1]
        };
        for i in range {
            let mut id = col[i];
            let n = combined(p, id)?;
            let block = n >> 4;
            let mut base = combined(p, below)? >> 4;
            let above = combined(p, col.get(i + 1).copied().unwrap_or(air))?;
            if matches!(base, 2 | 110 | 60) && (matches!(block, 8 | 9 | 79) || opaque(block)) {
                below = p.intern("dirt")?;
                col[i - 1] = below;
                base = 3;
            }
            match block {
                12 | 13 | 252 if very_insubstantial(base) => {
                    let mode = match block {
                        12 => self.sand,
                        13 => self.gravel,
                        _ => self.cement,
                    };
                    match mode {
                        FloatMode::Drop => {
                            drop_block(col, i, p, |_| {});
                            below = air;
                            continue;
                        }
                        FloatMode::Support => {
                            id = p.intern(match block {
                                12 if n & 15 == 1 => "red_sandstone",
                                12 => "sandstone",
                                _ => "stone",
                            })?;
                        }
                        FloatMode::Leave => (),
                    }
                }
                8 | 9 if !matches!(base, 8 | 9) && very_insubstantial(base) => {
                    drop_fluid(col, i, p, self.water)?
                }
                10 | 11 if !matches!(base, 10 | 11) && very_insubstantial(base) => {
                    drop_fluid(col, i, p, self.lava)?
                }
                78 if matches!(base, 0 | 79 | 78 | 174) => id = air,
                51 if base == 0
                    && above >> 4 == 0
                    && sides(x, y)
                        .into_iter()
                        // Java compares only the block type. Nonzero metadata
                        // on air does not support fire.
                        .all(|(a, b)| {
                            r.block(a, b, i as i32).is_none_or(|v| {
                                p.numbers()[v as usize].is_some_and(|n| n >> 4 == 0)
                            })
                        }) =>
                {
                    id = air
                }
                18 | 161 if self.persistent && n & 4 == 0 => id = p.exact_number(n | 4)?,
                _ => (),
            }
            if !self.leave_plants && !valid_legacy_plant(p, below, base, n, above) {
                id = air;
            }
            col[i] = id;
            below = id;
        }
        Ok(())
    }

    // Unlike modern LiquidTicks, the old engine triggers an update by
    // changing the block type while keeping all four data bits.
    pub(super) fn legacy_fluids(
        &self,
        r: &mut Region,
        p: &mut NamedPalette,
        keys: &[(i32, i32)],
        bounds: Bounds,
    ) -> Result<()> {
        for &key in keys {
            let mut edits = Vec::new();
            for (i, col) in r.chunks[&key].columns.iter().enumerate() {
                let x = key.0 * 16 + (i % 16) as i32;
                let y = key.1 * 16 + (i / 16) as i32;
                if !bounds.contains(x, y) {
                    continue;
                }
                let Some(top) = p.highest_non_air(col) else {
                    continue;
                };
                for z in bounds.vertical(0, top + 1).skip(1) {
                    let n = combined(p, col[z])?;
                    let water = match n >> 4 {
                        9 if self.flow_water => true,
                        11 if self.flow_lava => false,
                        _ => continue,
                    };
                    if !contained(r, p, x, y, z as i32, col[z - 1], water) {
                        edits.push((i, z, p.exact_number(n - 16)?));
                    }
                }
            }
            let c = r.chunks.get_mut(&key).unwrap();
            for (i, z, id) in edits {
                c.columns[i][z] = id;
            }
        }
        Ok(())
    }
}
