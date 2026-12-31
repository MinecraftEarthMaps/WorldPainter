// SPDX-License-Identifier: GPL-3.0-or-later
//! Terrain.java declaration order. Tile storage uses enum ordinals, not the
//! palette order exposed by the scripting API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Terrain(pub u8);
impl Terrain {
    pub const GRASS: Self = Self(0);
    pub const DIRT: Self = Self(1);
    pub const SAND: Self = Self(2);
    pub const SANDSTONE: Self = Self(3);
    pub const STONE: Self = Self(4);
    pub const ROCK: Self = Self(5);
    pub const WATER: Self = Self(6);
    pub const LAVA: Self = Self(7);
    pub const SNOW: Self = Self(8);
    pub const DEEP_SNOW: Self = Self(9);
    pub const GRAVEL: Self = Self(10);
    pub const CLAY: Self = Self(11);
    pub const COBBLESTONE: Self = Self(12);
    pub const MOSSY_COBBLESTONE: Self = Self(13);
    pub const NETHERRACK: Self = Self(14);
    pub const SOUL_SAND: Self = Self(15);
    pub const OBSIDIAN: Self = Self(16);
    pub const BEDROCK: Self = Self(17);
    pub const DESERT: Self = Self(18);
    pub const NETHERLIKE: Self = Self(19);
    pub const RESOURCES: Self = Self(20);
    pub const BEACHES: Self = Self(21);
    pub const CUSTOM_1: Self = Self(22);
    pub const CUSTOM_2: Self = Self(23);
    pub const CUSTOM_3: Self = Self(24);
    pub const CUSTOM_4: Self = Self(25);
    pub const CUSTOM_5: Self = Self(26);
    pub const MYCELIUM: Self = Self(27);
    pub const END_STONE: Self = Self(28);
    pub const BARE_GRASS: Self = Self(29);
    pub const CUSTOM_6: Self = Self(30);
    pub const CUSTOM_7: Self = Self(31);
    pub const CUSTOM_8: Self = Self(32);
    pub const CUSTOM_9: Self = Self(33);
    pub const CUSTOM_10: Self = Self(34);
    pub const CUSTOM_11: Self = Self(35);
    pub const CUSTOM_12: Self = Self(36);
    pub const CUSTOM_13: Self = Self(37);
    pub const CUSTOM_14: Self = Self(38);
    pub const CUSTOM_15: Self = Self(39);
    pub const CUSTOM_16: Self = Self(40);
    pub const CUSTOM_17: Self = Self(41);
    pub const CUSTOM_18: Self = Self(42);
    pub const CUSTOM_19: Self = Self(43);
    pub const CUSTOM_20: Self = Self(44);
    pub const CUSTOM_21: Self = Self(45);
    pub const CUSTOM_22: Self = Self(46);
    pub const CUSTOM_23: Self = Self(47);
    pub const CUSTOM_24: Self = Self(48);
    pub const PERMADIRT: Self = Self(49);
    pub const PODZOL: Self = Self(50);
    pub const RED_SAND: Self = Self(51);
    pub const HARDENED_CLAY: Self = Self(52);
    pub const WHITE_STAINED_CLAY: Self = Self(53);
    pub const ORANGE_STAINED_CLAY: Self = Self(54);
    pub const MAGENTA_STAINED_CLAY: Self = Self(55);
    pub const LIGHT_BLUE_STAINED_CLAY: Self = Self(56);
    pub const YELLOW_STAINED_CLAY: Self = Self(57);
    pub const LIME_STAINED_CLAY: Self = Self(58);
    pub const PINK_STAINED_CLAY: Self = Self(59);
    pub const GREY_STAINED_CLAY: Self = Self(60);
    pub const LIGHT_GREY_STAINED_CLAY: Self = Self(61);
    pub const CYAN_STAINED_CLAY: Self = Self(62);
    pub const PURPLE_STAINED_CLAY: Self = Self(63);
    pub const BLUE_STAINED_CLAY: Self = Self(64);
    pub const BROWN_STAINED_CLAY: Self = Self(65);
    pub const GREEN_STAINED_CLAY: Self = Self(66);
    pub const RED_STAINED_CLAY: Self = Self(67);
    pub const BLACK_STAINED_CLAY: Self = Self(68);
    pub const MESA: Self = Self(69);
    pub const RED_DESERT: Self = Self(70);
    pub const RED_SANDSTONE: Self = Self(71);
    pub const GRANITE: Self = Self(72);
    pub const DIORITE: Self = Self(73);
    pub const ANDESITE: Self = Self(74);
    pub const STONE_MIX: Self = Self(75);
    pub const CUSTOM_25: Self = Self(76);
    pub const CUSTOM_26: Self = Self(77);
    pub const CUSTOM_27: Self = Self(78);
    pub const CUSTOM_28: Self = Self(79);
    pub const CUSTOM_29: Self = Self(80);
    pub const CUSTOM_30: Self = Self(81);
    pub const CUSTOM_31: Self = Self(82);
    pub const CUSTOM_32: Self = Self(83);
    pub const CUSTOM_33: Self = Self(84);
    pub const CUSTOM_34: Self = Self(85);
    pub const CUSTOM_35: Self = Self(86);
    pub const CUSTOM_36: Self = Self(87);
    pub const CUSTOM_37: Self = Self(88);
    pub const CUSTOM_38: Self = Self(89);
    pub const CUSTOM_39: Self = Self(90);
    pub const CUSTOM_40: Self = Self(91);
    pub const CUSTOM_41: Self = Self(92);
    pub const CUSTOM_42: Self = Self(93);
    pub const CUSTOM_43: Self = Self(94);
    pub const CUSTOM_44: Self = Self(95);
    pub const CUSTOM_45: Self = Self(96);
    pub const CUSTOM_46: Self = Self(97);
    pub const CUSTOM_47: Self = Self(98);
    pub const CUSTOM_48: Self = Self(99);
    pub const GRASS_PATH: Self = Self(100);
    pub const MAGMA: Self = Self(101);
    pub const CUSTOM_49: Self = Self(102);
    pub const CUSTOM_50: Self = Self(103);
    pub const CUSTOM_51: Self = Self(104);
    pub const CUSTOM_52: Self = Self(105);
    pub const CUSTOM_53: Self = Self(106);
    pub const CUSTOM_54: Self = Self(107);
    pub const CUSTOM_55: Self = Self(108);
    pub const CUSTOM_56: Self = Self(109);
    pub const CUSTOM_57: Self = Self(110);
    pub const CUSTOM_58: Self = Self(111);
    pub const CUSTOM_59: Self = Self(112);
    pub const CUSTOM_60: Self = Self(113);
    pub const CUSTOM_61: Self = Self(114);
    pub const CUSTOM_62: Self = Self(115);
    pub const CUSTOM_63: Self = Self(116);
    pub const CUSTOM_64: Self = Self(117);
    pub const CUSTOM_65: Self = Self(118);
    pub const CUSTOM_66: Self = Self(119);
    pub const CUSTOM_67: Self = Self(120);
    pub const CUSTOM_68: Self = Self(121);
    pub const CUSTOM_69: Self = Self(122);
    pub const CUSTOM_70: Self = Self(123);
    pub const CUSTOM_71: Self = Self(124);
    pub const CUSTOM_72: Self = Self(125);
    pub const CUSTOM_73: Self = Self(126);
    pub const CUSTOM_74: Self = Self(127);
    pub const CUSTOM_75: Self = Self(128);
    pub const CUSTOM_76: Self = Self(129);
    pub const CUSTOM_77: Self = Self(130);
    pub const CUSTOM_78: Self = Self(131);
    pub const CUSTOM_79: Self = Self(132);
    pub const CUSTOM_80: Self = Self(133);
    pub const CUSTOM_81: Self = Self(134);
    pub const CUSTOM_82: Self = Self(135);
    pub const CUSTOM_83: Self = Self(136);
    pub const CUSTOM_84: Self = Self(137);
    pub const CUSTOM_85: Self = Self(138);
    pub const CUSTOM_86: Self = Self(139);
    pub const CUSTOM_87: Self = Self(140);
    pub const CUSTOM_88: Self = Self(141);
    pub const CUSTOM_89: Self = Self(142);
    pub const CUSTOM_90: Self = Self(143);
    pub const CUSTOM_91: Self = Self(144);
    pub const CUSTOM_92: Self = Self(145);
    pub const CUSTOM_93: Self = Self(146);
    pub const CUSTOM_94: Self = Self(147);
    pub const CUSTOM_95: Self = Self(148);
    pub const CUSTOM_96: Self = Self(149);
    pub const DEEPSLATE: Self = Self(150);
    pub const TUFF: Self = Self(151);
    pub const BASALT: Self = Self(152);
    pub const BLACKSTONE: Self = Self(153);
    pub const SOUL_SOIL: Self = Self(154);
    pub const WARPED_NYLIUM: Self = Self(155);
    pub const CRIMSON_NYLIUM: Self = Self(156);
    pub const CALCITE: Self = Self(157);
    pub const MUD: Self = Self(158);
    pub const BARE_BEACHES: Self = Self(159);
    pub const MOSS: Self = Self(160);
    pub const PALE_MOSS: Self = Self(161);
    // Terrain.VALUES order is part of the wpscript API. It differs from
    // ordinal order and excludes PALE_MOSS in this version of WorldPainter.
    pub const SCRIPT_VALUES: [Self; 161] = [
        Self::GRASS,
        Self::BARE_GRASS,
        Self::DIRT,
        Self::PERMADIRT,
        Self::PODZOL,
        Self::SAND,
        Self::RED_SAND,
        Self::DESERT,
        Self::RED_DESERT,
        Self::MESA,
        Self::HARDENED_CLAY,
        Self::WHITE_STAINED_CLAY,
        Self::ORANGE_STAINED_CLAY,
        Self::MAGENTA_STAINED_CLAY,
        Self::LIGHT_BLUE_STAINED_CLAY,
        Self::YELLOW_STAINED_CLAY,
        Self::LIME_STAINED_CLAY,
        Self::PINK_STAINED_CLAY,
        Self::GREY_STAINED_CLAY,
        Self::LIGHT_GREY_STAINED_CLAY,
        Self::CYAN_STAINED_CLAY,
        Self::PURPLE_STAINED_CLAY,
        Self::BLUE_STAINED_CLAY,
        Self::BROWN_STAINED_CLAY,
        Self::GREEN_STAINED_CLAY,
        Self::RED_STAINED_CLAY,
        Self::BLACK_STAINED_CLAY,
        Self::SANDSTONE,
        Self::STONE,
        Self::ROCK,
        Self::COBBLESTONE,
        Self::MOSSY_COBBLESTONE,
        Self::OBSIDIAN,
        Self::BEDROCK,
        Self::GRAVEL,
        Self::CLAY,
        Self::BEACHES,
        Self::WATER,
        Self::LAVA,
        Self::SNOW,
        Self::DEEP_SNOW,
        Self::NETHERRACK,
        Self::SOUL_SAND,
        Self::NETHERLIKE,
        Self::MYCELIUM,
        Self::END_STONE,
        Self::RESOURCES,
        Self::CUSTOM_1,
        Self::CUSTOM_2,
        Self::CUSTOM_3,
        Self::CUSTOM_4,
        Self::CUSTOM_5,
        Self::CUSTOM_6,
        Self::CUSTOM_7,
        Self::CUSTOM_8,
        Self::CUSTOM_9,
        Self::CUSTOM_10,
        Self::CUSTOM_11,
        Self::CUSTOM_12,
        Self::CUSTOM_13,
        Self::CUSTOM_14,
        Self::CUSTOM_15,
        Self::CUSTOM_16,
        Self::CUSTOM_17,
        Self::CUSTOM_18,
        Self::CUSTOM_19,
        Self::CUSTOM_20,
        Self::CUSTOM_21,
        Self::CUSTOM_22,
        Self::CUSTOM_23,
        Self::CUSTOM_24,
        Self::RED_SANDSTONE,
        Self::GRANITE,
        Self::DIORITE,
        Self::ANDESITE,
        Self::STONE_MIX,
        Self::CUSTOM_25,
        Self::CUSTOM_26,
        Self::CUSTOM_27,
        Self::CUSTOM_28,
        Self::CUSTOM_29,
        Self::CUSTOM_30,
        Self::CUSTOM_31,
        Self::CUSTOM_32,
        Self::CUSTOM_33,
        Self::CUSTOM_34,
        Self::CUSTOM_35,
        Self::CUSTOM_36,
        Self::CUSTOM_37,
        Self::CUSTOM_38,
        Self::CUSTOM_39,
        Self::CUSTOM_40,
        Self::CUSTOM_41,
        Self::CUSTOM_42,
        Self::CUSTOM_43,
        Self::CUSTOM_44,
        Self::CUSTOM_45,
        Self::CUSTOM_46,
        Self::CUSTOM_47,
        Self::CUSTOM_48,
        Self::GRASS_PATH,
        Self::MAGMA,
        Self::CUSTOM_49,
        Self::CUSTOM_50,
        Self::CUSTOM_51,
        Self::CUSTOM_52,
        Self::CUSTOM_53,
        Self::CUSTOM_54,
        Self::CUSTOM_55,
        Self::CUSTOM_56,
        Self::CUSTOM_57,
        Self::CUSTOM_58,
        Self::CUSTOM_59,
        Self::CUSTOM_60,
        Self::CUSTOM_61,
        Self::CUSTOM_62,
        Self::CUSTOM_63,
        Self::CUSTOM_64,
        Self::CUSTOM_65,
        Self::CUSTOM_66,
        Self::CUSTOM_67,
        Self::CUSTOM_68,
        Self::CUSTOM_69,
        Self::CUSTOM_70,
        Self::CUSTOM_71,
        Self::CUSTOM_72,
        Self::CUSTOM_73,
        Self::CUSTOM_74,
        Self::CUSTOM_75,
        Self::CUSTOM_76,
        Self::CUSTOM_77,
        Self::CUSTOM_78,
        Self::CUSTOM_79,
        Self::CUSTOM_80,
        Self::CUSTOM_81,
        Self::CUSTOM_82,
        Self::CUSTOM_83,
        Self::CUSTOM_84,
        Self::CUSTOM_85,
        Self::CUSTOM_86,
        Self::CUSTOM_87,
        Self::CUSTOM_88,
        Self::CUSTOM_89,
        Self::CUSTOM_90,
        Self::CUSTOM_91,
        Self::CUSTOM_92,
        Self::CUSTOM_93,
        Self::CUSTOM_94,
        Self::CUSTOM_95,
        Self::CUSTOM_96,
        Self::DEEPSLATE,
        Self::TUFF,
        Self::BASALT,
        Self::BLACKSTONE,
        Self::SOUL_SOIL,
        Self::WARPED_NYLIUM,
        Self::CRIMSON_NYLIUM,
        Self::CALCITE,
        Self::MUD,
        Self::BARE_BEACHES,
        Self::MOSS,
    ];
    const SCRIPT_INDICES: [i32; 256] = {
        let mut indices = [-1; 256];
        let mut i = 0;
        while i < Self::SCRIPT_VALUES.len() {
            indices[Self::SCRIPT_VALUES[i].0 as usize] = i as i32;
            i += 1;
        }
        indices
    };

    /// Resolve a scripting index, including the non-contiguous custom slots.
    pub fn from_script_index(index: i32) -> Option<Self> {
        Self::SCRIPT_VALUES.get(index as usize).copied()
    }

    /// Return -1 for terrain absent from Terrain.VALUES.
    pub fn script_index(self) -> i32 {
        Self::SCRIPT_INDICES[self.0 as usize]
    }

    pub fn from_enum_name(name: &str) -> Option<Self> {
        Some(match name {
            "GRASS" => Self::GRASS,
            "DIRT" => Self::DIRT,
            "SAND" => Self::SAND,
            "SANDSTONE" => Self::SANDSTONE,
            "STONE" => Self::STONE,
            "ROCK" => Self::ROCK,
            "WATER" => Self::WATER,
            "LAVA" => Self::LAVA,
            "SNOW" => Self::SNOW,
            "DEEP_SNOW" => Self::DEEP_SNOW,
            "GRAVEL" => Self::GRAVEL,
            "CLAY" => Self::CLAY,
            "COBBLESTONE" => Self::COBBLESTONE,
            "MOSSY_COBBLESTONE" => Self::MOSSY_COBBLESTONE,
            "NETHERRACK" => Self::NETHERRACK,
            "SOUL_SAND" => Self::SOUL_SAND,
            "OBSIDIAN" => Self::OBSIDIAN,
            "BEDROCK" => Self::BEDROCK,
            "DESERT" => Self::DESERT,
            "NETHERLIKE" => Self::NETHERLIKE,
            "RESOURCES" => Self::RESOURCES,
            "BEACHES" => Self::BEACHES,
            "CUSTOM_1" => Self::CUSTOM_1,
            "CUSTOM_2" => Self::CUSTOM_2,
            "CUSTOM_3" => Self::CUSTOM_3,
            "CUSTOM_4" => Self::CUSTOM_4,
            "CUSTOM_5" => Self::CUSTOM_5,
            "MYCELIUM" => Self::MYCELIUM,
            "END_STONE" => Self::END_STONE,
            "BARE_GRASS" => Self::BARE_GRASS,
            "CUSTOM_6" => Self::CUSTOM_6,
            "CUSTOM_7" => Self::CUSTOM_7,
            "CUSTOM_8" => Self::CUSTOM_8,
            "CUSTOM_9" => Self::CUSTOM_9,
            "CUSTOM_10" => Self::CUSTOM_10,
            "CUSTOM_11" => Self::CUSTOM_11,
            "CUSTOM_12" => Self::CUSTOM_12,
            "CUSTOM_13" => Self::CUSTOM_13,
            "CUSTOM_14" => Self::CUSTOM_14,
            "CUSTOM_15" => Self::CUSTOM_15,
            "CUSTOM_16" => Self::CUSTOM_16,
            "CUSTOM_17" => Self::CUSTOM_17,
            "CUSTOM_18" => Self::CUSTOM_18,
            "CUSTOM_19" => Self::CUSTOM_19,
            "CUSTOM_20" => Self::CUSTOM_20,
            "CUSTOM_21" => Self::CUSTOM_21,
            "CUSTOM_22" => Self::CUSTOM_22,
            "CUSTOM_23" => Self::CUSTOM_23,
            "CUSTOM_24" => Self::CUSTOM_24,
            "PERMADIRT" => Self::PERMADIRT,
            "PODZOL" => Self::PODZOL,
            "RED_SAND" => Self::RED_SAND,
            "HARDENED_CLAY" => Self::HARDENED_CLAY,
            "WHITE_STAINED_CLAY" => Self::WHITE_STAINED_CLAY,
            "ORANGE_STAINED_CLAY" => Self::ORANGE_STAINED_CLAY,
            "MAGENTA_STAINED_CLAY" => Self::MAGENTA_STAINED_CLAY,
            "LIGHT_BLUE_STAINED_CLAY" => Self::LIGHT_BLUE_STAINED_CLAY,
            "YELLOW_STAINED_CLAY" => Self::YELLOW_STAINED_CLAY,
            "LIME_STAINED_CLAY" => Self::LIME_STAINED_CLAY,
            "PINK_STAINED_CLAY" => Self::PINK_STAINED_CLAY,
            "GREY_STAINED_CLAY" => Self::GREY_STAINED_CLAY,
            "LIGHT_GREY_STAINED_CLAY" => Self::LIGHT_GREY_STAINED_CLAY,
            "CYAN_STAINED_CLAY" => Self::CYAN_STAINED_CLAY,
            "PURPLE_STAINED_CLAY" => Self::PURPLE_STAINED_CLAY,
            "BLUE_STAINED_CLAY" => Self::BLUE_STAINED_CLAY,
            "BROWN_STAINED_CLAY" => Self::BROWN_STAINED_CLAY,
            "GREEN_STAINED_CLAY" => Self::GREEN_STAINED_CLAY,
            "RED_STAINED_CLAY" => Self::RED_STAINED_CLAY,
            "BLACK_STAINED_CLAY" => Self::BLACK_STAINED_CLAY,
            "MESA" => Self::MESA,
            "RED_DESERT" => Self::RED_DESERT,
            "RED_SANDSTONE" => Self::RED_SANDSTONE,
            "GRANITE" => Self::GRANITE,
            "DIORITE" => Self::DIORITE,
            "ANDESITE" => Self::ANDESITE,
            "STONE_MIX" => Self::STONE_MIX,
            "CUSTOM_25" => Self::CUSTOM_25,
            "CUSTOM_26" => Self::CUSTOM_26,
            "CUSTOM_27" => Self::CUSTOM_27,
            "CUSTOM_28" => Self::CUSTOM_28,
            "CUSTOM_29" => Self::CUSTOM_29,
            "CUSTOM_30" => Self::CUSTOM_30,
            "CUSTOM_31" => Self::CUSTOM_31,
            "CUSTOM_32" => Self::CUSTOM_32,
            "CUSTOM_33" => Self::CUSTOM_33,
            "CUSTOM_34" => Self::CUSTOM_34,
            "CUSTOM_35" => Self::CUSTOM_35,
            "CUSTOM_36" => Self::CUSTOM_36,
            "CUSTOM_37" => Self::CUSTOM_37,
            "CUSTOM_38" => Self::CUSTOM_38,
            "CUSTOM_39" => Self::CUSTOM_39,
            "CUSTOM_40" => Self::CUSTOM_40,
            "CUSTOM_41" => Self::CUSTOM_41,
            "CUSTOM_42" => Self::CUSTOM_42,
            "CUSTOM_43" => Self::CUSTOM_43,
            "CUSTOM_44" => Self::CUSTOM_44,
            "CUSTOM_45" => Self::CUSTOM_45,
            "CUSTOM_46" => Self::CUSTOM_46,
            "CUSTOM_47" => Self::CUSTOM_47,
            "CUSTOM_48" => Self::CUSTOM_48,
            "GRASS_PATH" => Self::GRASS_PATH,
            "MAGMA" => Self::MAGMA,
            "CUSTOM_49" => Self::CUSTOM_49,
            "CUSTOM_50" => Self::CUSTOM_50,
            "CUSTOM_51" => Self::CUSTOM_51,
            "CUSTOM_52" => Self::CUSTOM_52,
            "CUSTOM_53" => Self::CUSTOM_53,
            "CUSTOM_54" => Self::CUSTOM_54,
            "CUSTOM_55" => Self::CUSTOM_55,
            "CUSTOM_56" => Self::CUSTOM_56,
            "CUSTOM_57" => Self::CUSTOM_57,
            "CUSTOM_58" => Self::CUSTOM_58,
            "CUSTOM_59" => Self::CUSTOM_59,
            "CUSTOM_60" => Self::CUSTOM_60,
            "CUSTOM_61" => Self::CUSTOM_61,
            "CUSTOM_62" => Self::CUSTOM_62,
            "CUSTOM_63" => Self::CUSTOM_63,
            "CUSTOM_64" => Self::CUSTOM_64,
            "CUSTOM_65" => Self::CUSTOM_65,
            "CUSTOM_66" => Self::CUSTOM_66,
            "CUSTOM_67" => Self::CUSTOM_67,
            "CUSTOM_68" => Self::CUSTOM_68,
            "CUSTOM_69" => Self::CUSTOM_69,
            "CUSTOM_70" => Self::CUSTOM_70,
            "CUSTOM_71" => Self::CUSTOM_71,
            "CUSTOM_72" => Self::CUSTOM_72,
            "CUSTOM_73" => Self::CUSTOM_73,
            "CUSTOM_74" => Self::CUSTOM_74,
            "CUSTOM_75" => Self::CUSTOM_75,
            "CUSTOM_76" => Self::CUSTOM_76,
            "CUSTOM_77" => Self::CUSTOM_77,
            "CUSTOM_78" => Self::CUSTOM_78,
            "CUSTOM_79" => Self::CUSTOM_79,
            "CUSTOM_80" => Self::CUSTOM_80,
            "CUSTOM_81" => Self::CUSTOM_81,
            "CUSTOM_82" => Self::CUSTOM_82,
            "CUSTOM_83" => Self::CUSTOM_83,
            "CUSTOM_84" => Self::CUSTOM_84,
            "CUSTOM_85" => Self::CUSTOM_85,
            "CUSTOM_86" => Self::CUSTOM_86,
            "CUSTOM_87" => Self::CUSTOM_87,
            "CUSTOM_88" => Self::CUSTOM_88,
            "CUSTOM_89" => Self::CUSTOM_89,
            "CUSTOM_90" => Self::CUSTOM_90,
            "CUSTOM_91" => Self::CUSTOM_91,
            "CUSTOM_92" => Self::CUSTOM_92,
            "CUSTOM_93" => Self::CUSTOM_93,
            "CUSTOM_94" => Self::CUSTOM_94,
            "CUSTOM_95" => Self::CUSTOM_95,
            "CUSTOM_96" => Self::CUSTOM_96,
            "DEEPSLATE" => Self::DEEPSLATE,
            "TUFF" => Self::TUFF,
            "BASALT" => Self::BASALT,
            "BLACKSTONE" => Self::BLACKSTONE,
            "SOUL_SOIL" => Self::SOUL_SOIL,
            "WARPED_NYLIUM" => Self::WARPED_NYLIUM,
            "CRIMSON_NYLIUM" => Self::CRIMSON_NYLIUM,
            "CALCITE" => Self::CALCITE,
            "MUD" => Self::MUD,
            "BARE_BEACHES" => Self::BARE_BEACHES,
            "MOSS" => Self::MOSS,
            "PALE_MOSS" => Self::PALE_MOSS,
            _ => return None,
        })
    }
    pub const fn default_biome(self) -> Option<u8> {
        match self {
            Self::GRASS
            | Self::DIRT
            | Self::SAND
            | Self::SANDSTONE
            | Self::STONE
            | Self::ROCK
            | Self::LAVA
            | Self::GRAVEL
            | Self::CLAY
            | Self::COBBLESTONE
            | Self::MOSSY_COBBLESTONE
            | Self::NETHERRACK
            | Self::OBSIDIAN
            | Self::BEDROCK
            | Self::RESOURCES
            | Self::BARE_GRASS
            | Self::PERMADIRT
            | Self::PODZOL
            | Self::MAGENTA_STAINED_CLAY
            | Self::LIGHT_BLUE_STAINED_CLAY
            | Self::LIME_STAINED_CLAY
            | Self::PINK_STAINED_CLAY
            | Self::GREY_STAINED_CLAY
            | Self::CYAN_STAINED_CLAY
            | Self::PURPLE_STAINED_CLAY
            | Self::BLUE_STAINED_CLAY
            | Self::GREEN_STAINED_CLAY
            | Self::BLACK_STAINED_CLAY
            | Self::GRANITE
            | Self::DIORITE
            | Self::ANDESITE
            | Self::STONE_MIX
            | Self::GRASS_PATH
            | Self::MAGMA
            | Self::DEEPSLATE
            | Self::TUFF
            | Self::CALCITE
            | Self::MUD
            | Self::MOSS
            | Self::PALE_MOSS => Some(1),
            Self::WATER => Some(7),
            Self::SNOW | Self::DEEP_SNOW => Some(12),
            Self::SOUL_SAND
            | Self::NETHERLIKE
            | Self::BASALT
            | Self::BLACKSTONE
            | Self::SOUL_SOIL
            | Self::WARPED_NYLIUM
            | Self::CRIMSON_NYLIUM => Some(8),
            Self::DESERT => Some(2),
            Self::BEACHES | Self::BARE_BEACHES => Some(16),
            Self::MYCELIUM => Some(14),
            Self::END_STONE => Some(9),
            Self::RED_SAND
            | Self::HARDENED_CLAY
            | Self::WHITE_STAINED_CLAY
            | Self::ORANGE_STAINED_CLAY
            | Self::YELLOW_STAINED_CLAY
            | Self::LIGHT_GREY_STAINED_CLAY
            | Self::BROWN_STAINED_CLAY
            | Self::RED_STAINED_CLAY
            | Self::MESA
            | Self::RED_DESERT
            | Self::RED_SANDSTONE => Some(37),
            _ => None,
        }
    }
}

impl Terrain {
    /// Fixed surface and underlying materials in Terrain.java declaration
    /// order. Overridden samplers and custom slots have no fixed output.
    pub fn fixed_layers(self) -> Option<[&'static str; 2]> {
        let surface = match self {
            Terrain::GRASS => "grass_block[snowy=false]",
            Terrain::DIRT => "dirt",
            Terrain::SAND => "sand",
            Terrain::SANDSTONE => "sandstone",
            Terrain::STONE => "stone",
            Terrain::WATER => "water[level=0]",
            Terrain::LAVA => "lava[level=0]",
            Terrain::DEEP_SNOW => "snow_block",
            Terrain::GRAVEL => "gravel",
            Terrain::CLAY => "clay",
            Terrain::COBBLESTONE => "cobblestone",
            Terrain::MOSSY_COBBLESTONE => "mossy_cobblestone",
            Terrain::NETHERRACK => "netherrack",
            Terrain::SOUL_SAND => "soul_sand",
            Terrain::OBSIDIAN => "obsidian",
            Terrain::BEDROCK => "bedrock",
            Terrain::DESERT => "sand",
            Terrain::MYCELIUM => "mycelium[snowy=false]",
            Terrain::END_STONE => "end_stone",
            Terrain::BARE_GRASS => "grass_block[snowy=false]",
            Terrain::PERMADIRT => "coarse_dirt",
            Terrain::PODZOL => "podzol[snowy=false]",
            Terrain::RED_SAND => "red_sand",
            Terrain::HARDENED_CLAY => "terracotta",
            Terrain::WHITE_STAINED_CLAY => "white_terracotta",
            Terrain::ORANGE_STAINED_CLAY => "orange_terracotta",
            Terrain::MAGENTA_STAINED_CLAY => "magenta_terracotta",
            Terrain::LIGHT_BLUE_STAINED_CLAY => "light_blue_terracotta",
            Terrain::YELLOW_STAINED_CLAY => "yellow_terracotta",
            Terrain::LIME_STAINED_CLAY => "lime_terracotta",
            Terrain::PINK_STAINED_CLAY => "pink_terracotta",
            Terrain::GREY_STAINED_CLAY => "gray_terracotta",
            Terrain::LIGHT_GREY_STAINED_CLAY => "light_gray_terracotta",
            Terrain::CYAN_STAINED_CLAY => "cyan_terracotta",
            Terrain::PURPLE_STAINED_CLAY => "purple_terracotta",
            Terrain::BLUE_STAINED_CLAY => "blue_terracotta",
            Terrain::BROWN_STAINED_CLAY => "brown_terracotta",
            Terrain::GREEN_STAINED_CLAY => "green_terracotta",
            Terrain::RED_STAINED_CLAY => "red_terracotta",
            Terrain::BLACK_STAINED_CLAY => "black_terracotta",
            Terrain::RED_DESERT => "red_sand",
            Terrain::RED_SANDSTONE => "red_sandstone",
            Terrain::GRANITE => "granite",
            Terrain::DIORITE => "diorite",
            Terrain::ANDESITE => "andesite",
            Terrain::MAGMA => "magma_block",
            Terrain::DEEPSLATE => "deepslate[axis=y]",
            Terrain::TUFF => "tuff",
            Terrain::BASALT => "basalt",
            Terrain::BLACKSTONE => "blackstone",
            Terrain::SOUL_SOIL => "soul_soil",
            Terrain::WARPED_NYLIUM => "warped_nylium",
            Terrain::CRIMSON_NYLIUM => "crimson_nylium",
            Terrain::CALCITE => "calcite",
            Terrain::MUD => "mud",
            Terrain::MOSS => "moss_block",
            Terrain::PALE_MOSS => "pale_moss_block",
            _ => return None,
        };
        let below = match self {
            Self::MYCELIUM | Self::PODZOL => "dirt",
            Self::WARPED_NYLIUM | Self::CRIMSON_NYLIUM => "netherrack",
            _ => surface,
        };
        Some([surface, below])
    }
}
