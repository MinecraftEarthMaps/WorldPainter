// SPDX-License-Identifier: GPL-3.0-or-later
//! Category.isValidFoundation and individual Plants overrides.
use super::*;
use std::sync::LazyLock;

// The Java catalogue preserves category preference, including plants which
// have both dry and flooded variants. Indices match Plants.ALL_PLANTS.
static CATEGORIES: LazyLock<Vec<Vec<&'static str>>> = LazyLock::new(|| {
    include_str!("../bin/wpscript/plants.tsv")
        .lines()
        .skip(1)
        .map(|row| row.rsplit('\t').next().unwrap().split(',').collect())
        .collect()
});

pub struct Foundation<'a> {
    pub soil: &'a str,
    pub solid: bool,
    pub opaque: bool,
    pub natural: bool,
    pub wet: bool,
    pub lava: bool,
    /// Sugar cane requires adjacent water, cactus requires empty sides.
    pub sides_valid: bool,
}

impl Foundation<'_> {
    pub fn category(&self, index: usize, realised: bool, check: bool) -> Option<&'static str> {
        let soil = self.soil.strip_prefix("minecraft:").unwrap_or(self.soil);
        let free = !check || soil.contains(':');
        let wet = self.wet;
        let dry = !wet && !self.lava;
        let natural = free || self.solid && self.opaque && self.natural;
        let earth = matches!(
            soil,
            "grass_block"
                | "dirt"
                | "coarse_dirt"
                | "podzol"
                | "rooted_dirt"
                | "moss_block"
                | "mud"
        );
        let flower = (free || earth || soil == "farmland") && dry;
        let sand = matches!(soil, "sand" | "red_sand");
        match *catalog::PLANTS.get(index)? {
            "nether_wart" if realised => return (free || soil == "soul_sand").then_some("NETHER"),
            "pumpkin" | "melon" => return (free || self.solid).then_some("PLANTS_AND_FLOWERS"),
            "carved_pumpkin" | "jack_o_lantern" if realised => {
                return (free || self.solid).then_some("MUSHROOMS")
            }
            _ => {}
        }
        CATEGORIES
            .get(index)?
            .iter()
            .copied()
            .find(|&category| match category {
                "PLANTS_AND_FLOWERS" | "SAPLINGS" => flower,
                "MUSHROOMS" | "HANGING_DRY_PLANTS" => natural && dry,
                "CROPS" => {
                    dry && (free
                        || matches!(
                            soil,
                            "farmland"
                                | "grass_block"
                                | "dirt"
                                | "coarse_dirt"
                                | "rooted_dirt"
                                | "grass_path"
                                | "dirt_path"
                        ))
                }
                "SUGAR_CANE" => dry && (free || earth || sand) && self.sides_valid,
                "CACTUS" => dry && (free || sand) && self.sides_valid,
                "FLOATING_PLANTS" => wet,
                "NETHER" => flower || dry && soil == "soul_soil",
                "END" => dry && (free || matches!(soil, "end_stone" | "chorus_plant")),
                "WATER_PLANTS" => natural && wet,
                "HANGING_WATER_PLANTS" => natural && !dry,
                "DRIPLEAF" => {
                    free || matches!(soil, "clay" | "moss_block")
                        || wet && (earth || matches!(soil, "farmland" | "mycelium"))
                }
                "DESERT_PLANTS" => {
                    free || earth || sand || soil == "terracotta" || soil.ends_with("_terracotta")
                }
                "LITTER" => dry && (free || self.solid),
                _ => unreachable!("unknown WorldPainter plant category {category}"),
            })
    }
}

pub(super) fn foundation(
    index: usize,
    w: &Renderer,
    [x, y, z]: Point,
    check: bool,
) -> Option<&'static str> {
    let p = &w.p;
    let base = w.id([x, y, z]);
    let above = w.id([x, y, z + 1]);
    let props = p.properties(base);
    let around = [
        (x.wrapping_sub(1), y),
        (x, y.wrapping_sub(1)),
        (x.wrapping_add(1), y),
        (x, y.wrapping_add(1)),
    ];
    let sides_valid = match catalog::PLANTS[index] {
        "sugar_cane" => around
            .into_iter()
            .any(|(a, b)| p.properties(w.id([a, b, z])).contains_water),
        "cactus" => around.into_iter().all(|(a, b)| {
            let id = w.id([a, b, z + 1]);
            p.name(id) != "cactus" && p.properties(id).very_insubstantial
        }),
        _ => true,
    };
    Foundation {
        soil: p.name(base),
        solid: p.solid(base),
        opaque: props.opacity == 15,
        natural: props.natural,
        wet: p.properties(above).contains_water,
        lava: p.name(above) == "lava",
        sides_valid,
    }
    .category(index, true, check)
}
