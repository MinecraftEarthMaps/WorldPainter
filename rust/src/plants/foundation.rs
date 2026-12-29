// SPDX-License-Identifier: GPL-3.0-or-later
//! Category.isValidFoundation and individual Plants overrides.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Category {
    Unrestricted,
    Land,
    Crops,
    Floating,
    Aquatic,
}
pub(super) fn foundation(
    name: &str,
    w: &Renderer,
    [x, y, z]: Point,
    check: bool,
) -> Option<Category> {
    use Category::*;
    let p = &w.p;
    let base = w.id([x, y, z]);
    let above = w.id([x, y, z + 1]);
    let soil = p.name(base);
    let props = p.properties(base);
    let free = !check || soil.contains(':');
    let wet = p.properties(above).contains_water;
    let dry = !wet && p.name(above) != "lava";
    let natural = free || p.solid(base) && props.opacity == 15 && props.natural;
    let earth = matches!(
        soil,
        "grass_block" | "dirt" | "coarse_dirt" | "podzol" | "rooted_dirt" | "moss_block" | "mud"
    );
    let flower = (free || earth || soil == "farmland") && dry;
    let sand = matches!(soil, "sand" | "red_sand");
    let around = [(x - 1, y), (x, y - 1), (x + 1, y), (x, y + 1)];
    let valid = match name {
        "lily_pad" => return wet.then_some(Floating),
        "wheat" | "potatoes" | "carrots" | "pumpkin_stem" | "melon_stem" | "beetroots"
        | "pitcher_crop" | "torchflower_crop" => {
            return (dry
                && (free
                    || matches!(
                        soil,
                        "farmland"
                            | "grass_block"
                            | "dirt"
                            | "coarse_dirt"
                            | "rooted_dirt"
                            | "grass_path"
                            | "dirt_path"
                    )))
            .then_some(Crops)
        }
        "nether_wart" => free || soil == "soul_sand",
        "pumpkin" | "melon" | "carved_pumpkin" | "jack_o_lantern" => free || p.solid(base),
        "brown_mushroom" | "red_mushroom" | "moss_carpet" | "pale_moss_carpet"
        | "twisting_vines" | "vine" | "spore_blossom" | "weeping_vines" | "cave_vines"
        | "pale_hanging_moss" => natural && dry,
        "sugar_cane" => {
            dry && (free || earth || sand)
                && around
                    .iter()
                    .any(|&(a, b)| p.properties(w.id([a, b, z])).contains_water)
        }
        "cactus" => {
            dry && (free || sand)
                && around.iter().all(|&(a, b)| {
                    let id = w.id([a, b, z + 1]);
                    p.name(id) != "cactus" && p.properties(id).very_insubstantial
                })
        }
        "chorus_plant" => dry && (free || matches!(soil, "end_stone" | "chorus_plant")),
        "crimson_fungus" | "warped_fungus" | "crimson_roots" | "warped_roots"
        | "nether_sprouts" | "wither_rose" => flower || dry && soil == "soul_soil",
        "big_dripleaf" if flower => true,
        "big_dripleaf" | "small_dripleaf" => {
            return (free
                || matches!(soil, "clay" | "moss_block")
                || wet && (earth || matches!(soil, "farmland" | "mycelium")))
            .then_some(Aquatic)
        }
        "mangrove_propagule" if flower => true,
        "glow_lichen" | "hanging_roots" if natural && dry => true,
        "glow_lichen" | "hanging_roots" => return natural.then_some(Aquatic),
        "mangrove_propagule" | "kelp" | "seagrass" | "tall_seagrass" | "sea_pickle" => {
            return (natural && wet).then_some(Aquatic)
        }
        n if n.ends_with("_coral") || n.ends_with("_coral_fan") => {
            return (natural && wet).then_some(Aquatic)
        }
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => {
            flower || free || earth || sand || soil == "terracotta" || soil.ends_with("_terracotta")
        }
        "leaf_litter" | "cactus_flower" => flower || dry && (free || p.solid(base)),
        _ => flower,
    };
    valid.then_some(Land)
}
