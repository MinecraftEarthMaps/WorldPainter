// SPDX-License-Identifier: GPL-3.0-or-later
//! WPCore ResourcesExporter. Preserve the project's resource iteration order
//! because the first matching deposit wins at overlapping coordinates.
use crate::{
    anvil::Result,
    chunk_factory::{Chunk, FirstPassLayerExporter, MaterialId},
    dimension::{Dimension, Realm},
    materials::{legacy_state, NamedPalette},
    object_stream::{Handle, Stream},
    perlin::{level_for_promillage, PerlinNoise},
    random::Random,
    tile::{Layer, Tile, RESOURCES, VOID},
};
struct Settings {
    state: String,
    min: i32,
    max: i32,
    chance: i32,
    offset: i64,
}
#[derive(Clone)]
struct Deposit {
    normal: MaterialId,
    deep: MaterialId,
    min: i32,
    max: i32,
    scale: f32,
    noise: PerlinNoise,
    threshold: [f32; 16],
}
#[derive(Clone)]
pub struct ResourcesExporter {
    minimum_layer: bool,
    minimum: u8,
    deposits: Vec<Deposit>,
}
/// Material.hashCode and Material.Identity.hashCode for the stock resource keys.
/// Default settings put fourteen entries (including disabled deposits) into
/// a Java HashMap, which grows to 32 buckets. Iteration preserves insertion
/// order within each bucket. Saved projects supply their own iteration order.
fn default_bucket(row: &Settings) -> u32 {
    fn hash(s: &str) -> u32 {
        s.encode_utf16()
            .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
    }
    let (name, fields) = row.state.split_once('[').unwrap_or((&row.state, ""));
    let properties = fields
        .trim_end_matches(']')
        .split(',')
        .filter_map(|field| field.split_once('='))
        .fold(0u32, |h, (key, value)| {
            h.wrapping_add(hash(key) ^ hash(value))
        });
    let identity = hash(&format!("minecraft:{name}"))
        .wrapping_mul(37)
        .wrapping_add(properties);
    let legacy = crate::numbered::numeric(&row.state)
        .map_or(1, |id| u32::from(id >> 4) * 17 + u32::from(id & 15));
    let h = legacy.wrapping_mul(4099).wrapping_add(identity);
    (h ^ (h >> 16)) & 31
}
fn defaults(d: &Dimension, version: i32, legacy: bool) -> Vec<Settings> {
    let (min, limit) = d.build_limits();
    let max = limit - 1;
    let rows = match if legacy { Realm::Normal } else { d.realm } {
        Realm::Normal => vec![
            ("dirt", 0, max, 57),
            ("gravel", min, max, 28),
            ("gold_ore", min, 31, 1),
            ("iron_ore", min, max, 6),
            ("coal_ore", 0, max, 10),
            ("lapis_ore", min, 31, 1),
            ("diamond_ore", min, 15, 1),
            ("redstone_ore[lit=false]", min, 15, 8),
            ("water[level=0]", min, max, 1),
            ("lava[level=0]", min, 15, 2),
            ("emerald_ore", 64, max, 1),
            ("copper_ore", 0, 88, 6),
        ],
        Realm::Nether => vec![
            ("nether_quartz_ore", min, max, 7),
            ("gold_ore", min, max, 3),
            ("ancient_debris", min, max, 1),
        ],
        Realm::End => vec![],
    };
    let mut random = Random::unseeded();
    let mut settings: Vec<_> = rows
        .into_iter()
        .map(|(state, min, max, chance)| {
            let offset = random.next_long();
            // ResourcesExporterSettings.VERSION_MAP gates defaults only.
            // Keep advancing Random for disabled entries as putResource does.
            let chance = match state {
                "emerald_ore" if version < 1343 => 0,
                "ancient_debris" if version < 2230 => 0,
                "copper_ore" if version < 2724 => 0,
                _ => chance,
            };
            Settings {
                state: state.into(),
                min,
                max,
                chance,
                offset,
            }
        })
        .collect();
    settings.sort_by_key(default_bucket);
    settings
}
// WorldIO.migrate and Dimension.readObject restore the pre-layer
// Resources terrain by changing only chance and maximum height. Existing
// minimum heights and seed offsets belong to the saved resource settings.
fn restore_terrain(rows: &mut [Settings], original_world: bool) {
    for row in rows {
        let name = row
            .state
            .trim_start_matches("minecraft:")
            .split('[')
            .next()
            .unwrap();
        (row.chance, row.max) = match name {
            "gold_ore" | "lapis_ore" => (1, 32),
            "iron_ore" => (5, 48),
            "coal_ore" | "dirt" | "gravel" => (9, i32::MAX),
            "diamond_ore" => (1, 16),
            "redstone_ore" => (6, 16),
            "water" => (1, i32::MAX),
            "lava" => (1, 80),
            "emerald_ore" if original_world => (0, 32),
            _ => continue,
        };
    }
}
fn saved(s: &Stream, h: Handle) -> Result<Vec<Settings>> {
    let mut rows = Vec::new();
    if s.int(h, "version", 0) < 1 && s.reference(h, "settings") == Handle::default() {
        let numbers = |name: &str| -> Result<Vec<(i64, i64)>> {
            s.entries(s.reference(h, name))?
                .into_iter()
                .map(|(k, v)| {
                    Ok((
                        s.number(k, "value").ok_or("invalid resource ID")?,
                        s.number(v, "value").ok_or("invalid resource setting")?,
                    ))
                })
                .collect()
        };
        let mins = numbers("minLevels")?;
        let chances = numbers("chances")?;
        let offsets = numbers("seedOffsets")?;
        for (block, max) in numbers("maxLevels")? {
            let get = |table: &[(i64, i64)]| {
                table
                    .iter()
                    .find(|(k, _)| *k == block)
                    .map_or(0, |entry| entry.1)
            };
            let state = match block {
                8 | 9 => "water[level=0]".into(),
                10 | 11 => "lava[level=0]".into(),
                _ => legacy_state(block, 0),
            };
            rows.push(Settings {
                state,
                min: get(&mins) as i32,
                max: max as i32,
                chance: get(&chances) as i32,
                offset: get(&offsets),
            });
        }
    } else {
        for (key, value) in s.entries(s.reference(h, "settings"))? {
            let chance = s.int(value, "chance", 0);
            let mut state = s.material_state(key)?;
            if s.int(h, "version", 0) < 3 {
                match state
                    .split('[')
                    .next()
                    .unwrap()
                    .trim_start_matches("minecraft:")
                {
                    "water" => state = "water[level=0]".into(),
                    "lava" => state = "lava[level=0]".into(),
                    _ => (),
                }
            }
            rows.push(Settings {
                state,
                min: s.int(value, "minLevel", 0),
                max: s.int(value, "maxLevel", 0),
                chance,
                offset: s.number(value, "seedOffset").unwrap_or(0),
            });
        }
    }
    if s.int(h, "version", 0) < 3 {
        // ResourcesExporterSettings.readObject replaces WATER then LAVA
        // with stationary entries in a LinkedHashMap. Re-insertion changes
        // which deposit wins where the noise fields overlap.
        for name in ["water", "lava"] {
            let state = format!("{name}[level=0]");
            if let Some(index) = rows.iter().position(|r| r.state == state) {
                let fluid = rows.remove(index);
                if let Some(old) = rows.iter_mut().find(|r| r.state == fluid.state) {
                    *old = fluid;
                } else {
                    rows.push(fluid);
                }
            }
        }
    }
    Ok(rows)
}
impl ResourcesExporter {
    pub fn load(
        d: &Dimension,
        s: &Stream,
        source: Handle,
        palette: &mut NamedPalette,
    ) -> Result<Option<Self>> {
        Self::load_for_version(
            d,
            s,
            source,
            palette,
            if palette.numbered() { 1343 } else { 2860 },
        )
    }
    pub(crate) fn load_for_version(
        d: &Dimension,
        s: &Stream,
        source: Handle,
        palette: &mut NamedPalette,
        version: i32,
    ) -> Result<Option<Self>> {
        let settings = s
            .entries(s.reference(source, "layerSettings"))?
            .into_iter()
            .find(|(k, _)| s.class_name(*k) == Some("org.pepsoft.worldpainter.layers.Resources"))
            .map(|(_, v)| v)
            .unwrap_or_default();
        let resources = s.string_field(source, "subsurfaceMaterial") == Some("RESOURCES");
        // WorldIO and Dimension.readObject can install settings even when
        // no Resources entry was present in the serialized layer map.
        let migrated = s.legacy_world(source) || (s.int(source, "wpVersion", 0) < 1 && resources);
        let (minimum, rows) = if s.legacy_world(source) {
            // WorldIO copies the old world's layer settings on top of a new
            // MCRegion dimension before restoring its resource distribution.
            let minimum = if resources {
                s.int(settings, "minimumLevel", 8).clamp(0, 15) as u8
            } else {
                0
            };
            if minimum == 0 && !d.has_layer(RESOURCES) {
                return Ok(None);
            }
            let mut rows = if settings == Handle::default() {
                defaults(d, 0, true)
            } else {
                saved(s, settings)?
            };
            restore_terrain(&mut rows, true);
            (minimum, rows)
        } else if s.int(source, "wpVersion", 0) < 1 && resources {
            let mut rows = defaults(d, 1343, true);
            restore_terrain(&mut rows, false);
            (8, rows)
        } else if settings == Handle::default() {
            if !d.has_layer(RESOURCES) {
                return Ok(None);
            }
            let cave_floor =
                s.string_field(s.reference(source, "anchor"), "role") == Some("CAVE_FLOOR");
            (if cave_floor { 0 } else { 8 }, defaults(d, version, false))
        } else {
            let minimum = s.int(settings, "minimumLevel", 8).clamp(0, 15) as u8;
            if minimum == 0 && !d.has_layer(RESOURCES) {
                return Ok(None);
            }
            (minimum, saved(s, settings)?)
        };
        let mut deposits = Vec::new();
        for row in rows.into_iter().filter(|r| r.chance > 0) {
            let state = row.state.trim_start_matches("minecraft:");
            let name = state.split('[').next().unwrap();
            let normal = if d.realm == Realm::Nether && name == "gold_ore" {
                palette.intern("nether_gold_ore")?
            } else {
                palette.intern(state)?
            };
            let deep = match name {
                "coal_ore" | "copper_ore" | "lapis_ore" | "iron_ore" | "gold_ore"
                | "redstone_ore" | "diamond_ore" | "emerald_ore" => {
                    // ORE_TO_DEEPSLATE_VARIANT stores fixed Material constants,
                    // including a redstone ore without an explicit lit property.
                    palette.intern(&format!("deepslate_{name}"))?
                }
                _ => normal,
            };
            deposits.push(Deposit {
                normal,
                deep,
                min: row.min,
                max: row.max,
                scale: if matches!(name, "dirt" | "gravel") {
                    16.411
                } else {
                    4.099
                },
                noise: PerlinNoise::new(d.seed().wrapping_add(row.offset)),
                threshold: std::array::from_fn(|j| {
                    level_for_promillage(row.chance as f32 * j as f32 / 8.)
                }),
            });
        }
        Ok(Some(Self {
            // Default exporter intensity on a painted tile does not add the
            // layer to Dimension.getMinimumLayers on unpainted tiles.
            minimum_layer: minimum > 0 && (migrated || settings != Handle::default()),
            minimum,
            deposits,
        }))
    }
}
impl FirstPassLayerExporter for ResourcesExporter {
    fn layer(&self) -> Layer {
        RESOURCES
    }
    fn priority(&self) -> i32 {
        10
    }
    fn apply_everywhere(&self) -> bool {
        self.minimum_layer
    }
    fn render(
        &mut self,
        d: &Dimension,
        tile: &Tile,
        chunk: &mut Chunk,
        p: &mut dyn crate::chunk_factory::TerrainPalette,
    ) -> Result<()> {
        let min = chunk.min + i32::from(!d.bottomless);
        self.render_above(d, tile, chunk, p, &[min; 256])
    }
    fn render_above(
        &mut self,
        d: &Dimension,
        tile: &Tile,
        chunk: &mut Chunk,
        palette: &mut dyn crate::chunk_factory::TerrainPalette,
        bottoms: &[i32; 256],
    ) -> Result<()> {
        if self.deposits.is_empty() {
            return Ok(());
        }
        for x in 0..16 {
            for z in 0..16 {
                let (wx, wy) = (chunk.x * 16 + x, chunk.z * 16 + z);
                let (u, v) = ((wx & 127) as usize, (wy & 127) as usize);
                if tile.bit(VOID, u, v) {
                    continue;
                }
                let intensity = tile.value(RESOURCES, u, v).max(self.minimum) as usize;
                if intensity == 0 {
                    continue;
                }
                let top = d
                    .top_layer
                    .subsurface(wx, wy, tile.int_height(u, v), |a, b| d.int_height_at(a, b))
                    .min(chunk.max - 1);
                let column = &mut chunk.columns[(x + 16 * z) as usize];
                let min = bottoms[(x + 16 * z) as usize].max(chunk.min);
                for y in (min..=top).rev() {
                    for deposit in &self.deposits {
                        if deposit.threshold[intensity] > 0.5 || y < deposit.min || y > deposit.max
                        {
                            continue;
                        }
                        let scale = deposit.scale;
                        if deposit.noise.scaled(wx, wy, y, scale, scale)
                            >= deposit.threshold[intensity]
                        {
                            let block = &mut column[(y - chunk.min) as usize];
                            *block = if palette.properties(*block).deepslate {
                                deposit.deep
                            } else {
                                deposit.normal
                            };
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
