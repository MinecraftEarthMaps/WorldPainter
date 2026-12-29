// SPDX-License-Identifier: GPL-3.0-or-later
//! Plants.ALL_PLANTS order is part of the serialized PlantLayer format.
use super::*;
pub(super) const PLANTS: &[&str] = &[
    "grass",
    "tall_grass",
    "fern",
    "large_fern",
    "dead_bush",
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "oak_sapling",
    "dark_oak_sapling",
    "spruce_sapling",
    "birch_sapling",
    "jungle_sapling",
    "acacia_sapling",
    "red_mushroom",
    "brown_mushroom",
    "wheat",
    "carrots",
    "potatoes",
    "pumpkin_stem",
    "melon_stem",
    "cactus",
    "sugar_cane",
    "lily_pad",
    "beetroots",
    "nether_wart",
    "chorus_plant",
    "tube_coral",
    "brain_coral",
    "bubble_coral",
    "fire_coral",
    "horn_coral",
    "tube_coral_fan",
    "brain_coral_fan",
    "bubble_coral_fan",
    "fire_coral_fan",
    "horn_coral_fan",
    "kelp",
    "seagrass",
    "tall_seagrass",
    "sea_pickle",
    "cornflower",
    "lily_of_the_valley",
    "wither_rose",
    "sweet_berry_bush",
    "bamboo",
    "azalea",
    "flowering_azalea",
    "crimson_fungus",
    "warped_fungus",
    "crimson_roots",
    "warped_roots",
    "nether_sprouts",
    "twisting_vines",
    "glow_lichen",
    "moss_carpet",
    "big_dripleaf",
    "pumpkin",
    "melon",
    "carved_pumpkin",
    "jack_o_lantern",
    "vine",
    "spore_blossom",
    "weeping_vines",
    "hanging_roots",
    "cave_vines",
    "small_dripleaf",
    "mangrove_propagule",
    "cherry_sapling",
    "pink_petals",
    "pitcher_crop",
    "pitcher_plant",
    "torchflower_crop",
    "torchflower",
    "closed_eyeblossom",
    "pale_hanging_moss",
    "pale_moss_carpet",
    "wildflowers",
    "leaf_litter",
    "bush",
    "firefly_bush",
    "cactus_flower",
    "short_dry_grass",
    "tall_dry_grass",
];

pub(super) fn height(name: &str, growth: i32) -> i32 {
    match name {
        "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony"
        | "tall_seagrass" | "small_dripleaf" | "pitcher_plant" => 2,
        "pitcher_crop" if growth >= 4 => 2,
        "cactus" | "sugar_cane" | "chorus_plant" | "kelp" | "bamboo" | "twisting_vines"
        | "big_dripleaf" | "vine" | "weeping_vines" | "cave_vines" | "pale_hanging_moss" => growth,
        _ => 1,
    }
}

pub(super) fn waterloggable(name: &str) -> bool {
    name.ends_with("_coral")
        || name.ends_with("_coral_fan")
        || matches!(
            name,
            "sea_pickle"
                | "glow_lichen"
                | "big_dripleaf"
                | "small_dripleaf"
                | "mangrove_propagule"
                | "hanging_roots"
        )
}

pub(super) fn realise(
    name: &str,
    growth: i32,
    p: &mut NamedPalette,
    random: &mut Random,
) -> Result<Object> {
    let len = height(name, growth);
    let mut blocks = Vec::with_capacity(len as usize);
    // Plants.RANDOM is independent of the tile-seeded object provider.
    let face = ["north", "east", "south", "west"][random.bounded(4) as usize];
    let age = growth - 1;
    for z in 0..len {
        let top = z == len - 1;
        let half = if z == 0 { "lower" } else { "upper" };
        let state=match name{
 "grass"=>crate::materials::legacy_state(31,1),
 "tall_grass"|"large_fern"|"sunflower"|"lilac"|"rose_bush"|"peony"|"tall_seagrass"|"pitcher_plant"=>format!("{name}[half={half}]"),
 "small_dripleaf"=>format!("small_dripleaf[facing={face},half={half},waterlogged=false]"),
 "pitcher_crop"=>format!("pitcher_crop[age={age},half={half}]"),
 "wheat"|"potatoes"|"carrots"|"beetroots"|"sweet_berry_bush"|"nether_wart"|"torchflower_crop"=>format!("{name}[age={age}]"),
 "pumpkin_stem"|"melon_stem"=>format!("{name}[age={age},facing={face}]"),
 "carved_pumpkin"|"jack_o_lantern"=>format!("{name}[facing={face}]"),
 "cactus"|"sugar_cane"=>format!("{name}[age=0]"),
 "chorus_plant" if top=>"chorus_flower[age=0]".into(),
 "chorus_plant"=>crate::materials::legacy_state(199,0),
 "kelp" if top=>format!("kelp[age={}]",random.bounded(26)),
 "kelp"=>"kelp_plant".into(),
 "sea_pickle"=>format!("sea_pickle[pickles={growth},waterlogged=true]"),
 "bamboo"=>{
 let leaves=match z{0=>"none",1|2 if growth<=4=>"small",1|2=>"none",_ if z>=growth-2=>"large",_ if z==growth-3=>"small",_=>"none"};
 format!("bamboo[age={},leaves={leaves},stage=0]",i32::from(growth>4))
 }
 "twisting_vines" if top=>"twisting_vines[age=25]".into(),
 "twisting_vines"|"weeping_vines" if !top=>format!("{name}_plant"),
 "glow_lichen"=>"glow_lichen[down=true,east=false,north=false,south=false,up=false,waterlogged=false,west=false]".into(),
 "big_dripleaf" if !top=>format!("big_dripleaf_stem[facing={face},waterlogged=false]"),
 "big_dripleaf"=>format!("big_dripleaf[facing={face},waterlogged=false]"),
 "vine"=>format!("vine[down={},east={},north={},south={},up=false,west={}]",z==0&&!top,face=="east",face=="north",face=="south",face=="west"),
 "cave_vines"=>format!("{}[berries={}]",if top{"cave_vines"}else{"cave_vines_plant"},random.bounded(4)==0),
 "pink_petals"|"wildflowers"=>format!("{name}[facing={face},flower_amount={growth}]"),
 "leaf_litter"=>format!("leaf_litter[facing={face},segment_amount={growth}]"),
 "pale_hanging_moss"=>format!("pale_hanging_moss[tip={top}]"),
 n if n.ends_with("_sapling")=>format!("{n}[stage=0]"),
 n if waterloggable(n)=>format!("{n}[waterlogged=false]"),
 _=>name.into()
 };
        blocks.push(Block {
            pos: [0, 0, z],
            material: p.intern(&state)?,
            choices: vec![],
        });
    }
    Ok(Object {
        size: [1, 1, len],
        offset: [0; 3],
        blocks,
        entities: vec![],
        tile_entities: vec![],
        attributes: Default::default(),
        replace: None,
    })
}
