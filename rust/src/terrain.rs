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
