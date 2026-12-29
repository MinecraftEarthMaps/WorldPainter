// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractWorldExporter.secondPass and createGoodiesChest.
use crate::{
    anvil::Result,
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    world_io::World2,
};
use fastnbt::{nbt, Value};

// InventoryItem order is the slot order. Numeric IDs are used by MCRegion.
const ITEMS: [(&str, i16, i8); 24] = [
    ("diamond_sword", 276, 1),
    ("diamond_shovel", 277, 1),
    ("diamond_pickaxe", 278, 1),
    ("diamond_axe", 279, 1),
    ("oak_sapling", 6, 64),
    ("spruce_sapling", 6, 64),
    ("birch_sapling", 6, 64),
    ("brown_mushroom", 39, 64),
    ("red_mushroom", 40, 64),
    ("bone", 352, 64),
    ("water_bucket", 326, 1),
    ("water_bucket", 326, 1),
    ("coal", 263, 64),
    ("iron_ingot", 265, 64),
    ("cactus", 81, 64),
    ("sugar_cane", 338, 64),
    ("torch", 50, 64),
    ("red_bed", 355, 1),
    ("obsidian", 49, 64),
    ("flint_and_steel", 259, 1),
    ("oak_log", 17, 64),
    ("crafting_table", 58, 1),
    ("end_portal_frame", 120, 12),
    ("ender_eye", 381, 12),
];

#[derive(Clone)]
pub(crate) struct GoodiesChest {
    position: [i32; 3],
    version: i32,
}

impl GoodiesChest {
    pub(crate) fn load(w: &World2, version: i32) -> Option<Self> {
        // World.readObject enables the chest for files predating the
        // subsurface material field.
        let original_defaults = w.stream.legacy_world(w.source)
            && w.stream
                .string_field(w.source, "subsurfaceMaterial")
                .is_none();
        if !original_defaults && w.stream.int(w.source, "createGoodiesChest", 0) == 0 {
            return None;
        }
        // Tile selection may relocate the player, but Java uses the project's
        // original spawn for the chest and places it on land even under water.
        let [x, z] = w.spawn.map(|v| v.wrapping_add(3));
        let (land, _) = w.spawn_levels(x, z, false)?;
        Some(Self {
            position: [x, land + 1, z],
            version,
        })
    }
    fn inventory(&self) -> Vec<Value> {
        ITEMS
            .iter()
            .enumerate()
            .map(|(slot, &(name, number, count))| {
                let slot = slot as i8;
                let damage = if (4..=6).contains(&slot) {
                    i16::from(slot - 4)
                } else {
                    0
                };
                if self.version == 0 {
                    return nbt!({"id":number,"Damage":damage,"Count":count,"Slot":slot});
                }
                let name = if self.version == 1343 {
                    match slot {
                        4..=6 => "sapling",
                        15 => "reeds",
                        17 => "bed",
                        20 => "log",
                        _ => name,
                    }
                } else {
                    name
                };
                let id = format!("minecraft:{name}");
                if self.version == 1343 && (4..=6).contains(&slot) {
                    nbt!({"id":id,"Damage":damage,"Count":count,"Slot":slot})
                } else {
                    nbt!({"id":id,"Count":count,"Slot":slot})
                }
            })
            .collect()
    }
}

impl SecondPassLayerExporter for GoodiesChest {
    fn priority(&self) -> i32 {
        i32::MAX
    }
    fn supports(&self, stage: Stage) -> bool {
        stage == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        _: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let [x, y, z] = self.position;
        let Some(c) = r.chunks.get_mut(&(x >> 4, z >> 4)) else {
            return Ok(());
        };
        if !(c.min..c.max).contains(&y) {
            return Ok(());
        }
        let block = p.legacy_material(54, 2)?;
        c.columns[((x & 15) + 16 * (z & 15)) as usize][(y - c.min) as usize] = block;
        let id = if self.version == 0 {
            "Chest"
        } else {
            "minecraft:chest"
        };
        let items = self.inventory();
        c.nbt
            .block_entities
            .push(nbt!({"id":id,"x":x,"y":y,"z":z,"Items":items}).into());
        Ok(())
    }
}
