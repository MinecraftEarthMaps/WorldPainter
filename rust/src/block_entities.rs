// SPDX-License-Identifier: GPL-3.0-or-later
//! MCNamedBlocksChunk.normalise and MCNumberedBlocksChunk.normalise.
use crate::{block_properties::entity_blocks, chunk_factory::Chunk, materials::NamedPalette};
use fastnbt::Value;
use std::collections::HashSet;

// MCNumberedBlocksChunk.LEGACY_TILE_ENTITY_MAP, including namespaced aliases.
fn legacy_blocks(id: &str) -> Option<&'static [u16]> {
    Some(match id {
        "Airportal" | "minecraft:end_portal" => &[119],
        "Beacon" | "minecraft:beacon" => &[138],
        "Cauldron" | "minecraft:brewing_stand" => &[117],
        "Chest" | "minecraft:chest" => &[54, 146],
        "Comparator" | "minecraft:comparator" => &[149, 150],
        "Control" | "minecraft:command_block" => &[137, 210, 211],
        "DLDetector" | "minecraft:daylight_detector" => &[151, 178],
        "Dropper" | "minecraft:dropper" => &[158],
        "EnchantTable" | "minecraft:enchanting_table" => &[116],
        "EnderChest" | "minecraft:ender_chest" => &[130],
        "FlowerPot" | "minecraft:flower_pot" => &[140],
        "Furnace" | "minecraft:furnace" => &[61, 62],
        "Hopper" | "minecraft:hopper" => &[154],
        "MobSpawner" | "minecraft:mob_spawner" => &[52],
        "Music" | "minecraft:noteblock" => &[25],
        "Piston" | "minecraft:piston" => &[34],
        "RecordPlayer" | "minecraft:jukebox" => &[84],
        "Sign" | "minecraft:sign" => &[63, 68],
        "Skull" | "minecraft:skull" => &[144],
        "Trap" | "minecraft:dispenser" => &[23],
        "Banner" | "minecraft:banner" => &[176, 177],
        "Structure" | "minecraft:structure_block" => &[255],
        "shulker_box" | "minecraft:shulker_box" => &[
            219, 220, 221, 222, 223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234,
        ],
        _ => return None,
    })
}

pub(crate) fn normalise(c: &mut Chunk, p: &NamedPalette) {
    if c.nbt.block_entities.is_empty() {
        return;
    }
    let mut occupied = HashSet::new();
    c.nbt.block_entities.retain(|tag| {
        let Value::Compound(fields) = &tag.value else {
            return false;
        };
        let [Some(Value::Int(x)), Some(Value::Int(y)), Some(Value::Int(z))] =
            ["x", "y", "z"].map(|k| fields.get(k))
        else {
            return false;
        };
        let material = if (c.min..c.max).contains(y) {
            c.columns[((x & 15) + 16 * (z & 15)) as usize][(y - c.min) as usize]
        } else {
            0
        };
        // Unknown entity IDs may be supplied by mods. Only reject a mismatch
        // when WorldPainter knows the associated block types.
        if let Some(Value::String(id)) = fields.get("id") {
            let valid = if p.numbered() {
                legacy_blocks(id).is_none_or(|blocks| {
                    p.numbers()[material as usize].is_some_and(|n| blocks.contains(&(n >> 4)))
                })
            } else {
                let builtin = entity_blocks(id);
                let custom = p.terrain_state.definitions.entity_blocks(id);
                let name = p.name(material);
                (builtin.is_none() && custom.is_none())
                    || builtin.is_some_and(|blocks| blocks.contains(&name))
                    || custom.is_some_and(|blocks| blocks.iter().any(|s| s == name))
            };
            if !valid {
                return false;
            }
        }
        occupied.insert((*x, *y, *z))
    });
}
