// SPDX-License-Identifier: GPL-3.0-or-later
//! MCEM scrub layer applied after WorldPainter terrain decoration.
use super::*;

const FLOWERS: [&str; 14] = [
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
];
pub fn flower(n: &str) -> bool {
    FLOWERS.contains(&n.trim_start_matches("minecraft:"))
}
impl Map {
    pub fn decorate(&mut self, dir: &Path) -> Result<()> {
        let scrub = raster(self.grid, &dir.join("scrub_plants.tif"))?;
        let grass = self.register(state("grass"))?;
        let shrub = self.register(state("dead_bush"))?;
        let props = self.properties();
        for (i, kind) in scrub.into_iter().enumerate() {
            let h = self.heights[i];
            if kind == 0 || h + 1 >= H {
                continue;
            }
            let col = &mut self.columns[i];
            let soil = trees::name(&self.palette[col[h] as usize]).trim_start_matches("minecraft:");
            let earth = matches!(
                soil,
                "grass_block"
                    | "dirt"
                    | "coarse_dirt"
                    | "podzol"
                    | "rooted_dirt"
                    | "moss_block"
                    | "mud"
                    | "farmland"
            );
            let above = props[col[h + 1] as usize];
            if above.contains_water || above.lava || !above.very_insubstantial {
                continue;
            }
            let plant = match kind {
                1 if earth => grass,
                2 if earth
                    || matches!(soil, "sand" | "red_sand" | "terracotta")
                    || soil.ends_with("_terracotta") =>
                {
                    shrub
                }
                _ => continue,
            };
            // PlantLayerExporter removes the existing vegetation column,
            // including the upper half of any double-height surface plant.
            for id in &mut col[h + 1..] {
                let info = props[*id as usize];
                if !info.vegetation {
                    break;
                }
                *id = if info.contains_water { WATER } else { AIR };
            }
            col[h + 1] = plant;
        }
        Ok(())
    }
}
