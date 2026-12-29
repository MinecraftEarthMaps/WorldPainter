// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter ResourcesExporter for MCEM normal dimensions at intensity 8.
use super::*;
use std::collections::BTreeMap;
use wp_slope::random::Random;

// Material order in the exported settings controls precedence when fields overlap.
// Last field is the draw index in ResourcesExporterSettings.defaultSettings.
const DEPOSITS: [(&str, i32, i32, f32, usize); 12] = [
    ("gold_ore", -64, 31, 0.3581543, 2),
    ("dirt", 0, 319, 0.21627688, 0),
    ("coal_ore", 0, 319, 0.2927792, 4),
    ("lava", -64, 15, 0.34024334, 9),
    ("copper_ore", 0, 88, 0.30928707, 11),
    ("diamond_ore", -64, 15, 0.3581543, 6),
    ("redstone_ore", -64, 15, 0.30025578, 7),
    ("emerald_ore", 64, 319, 0.3581543, 10),
    ("lapis_ore", -64, 31, 0.3581543, 5),
    ("iron_ore", -64, 319, 0.30928707, 3),
    ("gravel", -64, 319, 0.25153995, 1),
    ("water", -64, 319, 0.3581543, 8),
];

struct Deposit {
    material: u16,
    field: noise::Noise,
    threshold: f32,
    large: bool,
    min: usize,
    max: usize,
}

fn offsets(seed: i64) -> [i64; 12] {
    let mut random = Random::new(seed);
    std::array::from_fn(|_| {
        let high = (random.next(32) as i64) << 32;
        high.wrapping_add(i64::from(random.next(32) as i32))
    })
}

impl Map {
    pub fn resources(&mut self, seed: i64, replay: Option<&Path>, lava: bool) -> Result<()> {
        let captured: Option<BTreeMap<String, i64>> = replay
            .map(|path| -> Result<_> { Ok(serde_json::from_reader(File::open(path)?)?) })
            .transpose()?;
        let seeds = offsets(seed);
        let mut layers = Vec::new();
        for (name, low, high, threshold, index) in DEPOSITS {
            if name == "lava" && !lava {
                continue;
            }
            let offset = match &captured {
                Some(values) => *values
                    .get(name)
                    .ok_or_else(|| format!("missing offset for {name}"))?,
                None => seeds[index],
            };
            let material = match name {
                "water" => WATER,
                "lava" => LAVA,
                "redstone_ore" => self.register(state("redstone_ore[lit=false]"))?,
                _ => self.register(state(name))?,
            };
            layers.push(Deposit {
                material,
                field: noise::Noise::new(offset),
                threshold,
                large: matches!(name, "gravel" | "dirt"),
                min: (low + 64) as usize,
                max: (high + 64) as usize,
            });
        }
        let depth = noise::Noise::new(180728193);
        for (i, col) in self.columns.iter_mut().enumerate() {
            let x = self.grid.x + (i % self.grid.w) as i32;
            let z = self.grid.z + (i / self.grid.w) as i32;
            let bottom = self.grid.subsurface(&self.heights, i, x, z, &depth);
            for (h, block) in col.iter_mut().enumerate().take(bottom + 1).skip(1) {
                let y = h as i32 - 64;
                for layer in &layers {
                    if h < layer.min || h > layer.max {
                        continue;
                    }
                    let n = if layer.large {
                        layer.field.sample(x, z, y)
                    } else {
                        layer.field.tiny(x, z, y)
                    };
                    if n >= layer.threshold {
                        *block = layer.material;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}

#[test]
fn java_resource_seed_sequence() {
    assert_eq!(
        &offsets(8844)[..3],
        &[
            -707556497437602981,
            5309187862935604281,
            6487223716211799371
        ]
    );
}

#[test]
fn deposits_stop_under_the_surface_and_repeat_across_windows() {
    let build = |width: u32, x: i32| {
        let grid = Grid::new((width, 16), x, 0).unwrap();
        let mut column = [DIRT; H];
        column[0] = 1;
        column[151..].fill(AIR);
        let mut map = Map {
            grid,
            columns: vec![column; grid.len()],
            heights: vec![150; grid.len()],
            habitat: vec![],
            biomes: vec![],
            layered: vec![],
            deferred: Default::default(),
            palette: base_palette(),
        };
        map.resources(8844, None, true).unwrap();
        map
    };
    let both = build(32, -16);
    let east = build(16, 0);
    assert!(east.columns.iter().any(|col| col.contains(&LAVA)));
    for (i, col) in east.columns.iter().enumerate() {
        assert_eq!(col, &both.columns[(i / 16) * 32 + 16 + i % 16]);
        assert_eq!(col[0], 1);
        assert_eq!(col[150], DIRT);
        assert_eq!(col[151], AIR);
        assert!(!col[80..].contains(&LAVA));
    }
}
