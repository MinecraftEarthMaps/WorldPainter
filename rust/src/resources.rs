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
pub(crate) struct Settings {
    pub(crate) state: String,
    pub(crate) exact: Option<u16>,
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) chance: i32,
    pub(crate) offset: i64,
}
#[derive(Clone)]
struct Deposit {
    normal: MaterialId,
    deep: MaterialId,
    field: ResourceField,
}

/// Immutable per-material part of ResourcesExporter. Both entry points use
/// the settings' iteration order, stopping at the first matching field.
#[derive(Clone)]
pub struct ResourceField {
    min: i32,
    max: i32,
    scale: f32,
    noise: PerlinNoise,
    threshold: [f32; 16],
}
impl ResourceField {
    pub fn new(name: &str, seed: i64, min: i32, max: i32, chance: i32) -> Self {
        Self {
            min,
            max,
            scale: if matches!(name.trim_start_matches("minecraft:"), "dirt" | "gravel") {
                16.411
            } else {
                4.099
            },
            noise: PerlinNoise::new(seed),
            threshold: std::array::from_fn(|j| {
                level_for_promillage(chance.wrapping_mul(j as i32) as f32 / 8.)
            }),
        }
    }
    #[inline]
    pub fn contains(&self, x: i32, y: i32, z: i32, intensity: usize) -> bool {
        let Some(&threshold) = self.threshold.get(intensity) else {
            return false;
        };
        threshold <= 0.5
            && z >= self.min
            && z <= self.max
            && self.noise.scaled(x, y, z, self.scale, self.scale) >= threshold
    }
}
#[derive(Clone)]
pub struct ResourcesExporter {
    minimum_layer: bool,
    minimum: u8,
    deposits: Vec<Deposit>,
}
/// HashMap spreads Material.hashCode, which includes both Identity.hashCode
/// and the original numeric pair even when another key has the same name.
fn material_hash(row: &Settings) -> u32 {
    use crate::object_stream::string_hash as hash;
    let (name, fields) = row.state.split_once('[').unwrap_or((&row.state, ""));
    let properties = fields
        .trim_end_matches(']')
        .split(',')
        .filter_map(|field| field.split_once('='))
        .fold(0u32, |h, (key, value)| {
            h.wrapping_add(hash(key) ^ hash(value))
        });
    let identity = if name.contains(':') {
        hash(name)
    } else {
        hash(&format!("minecraft:{name}"))
    }
    .wrapping_mul(37)
    .wrapping_add(properties);
    let legacy = row
        .exact
        .or_else(|| crate::numbered::identity_number(&row.state))
        .map_or(1, |id| u32::from(id >> 4) * 17 + u32::from(id & 15));
    let h = legacy.wrapping_mul(4099).wrapping_add(identity);
    h ^ (h >> 16)
}
pub(crate) fn defaults(d: &Dimension, version: i32, legacy: bool) -> Vec<Settings> {
    let (min, limit) = d.build_limits();
    let max = limit - 1;
    // Disabled resources still have settings and consume a random offset.
    let mut rows = vec![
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
        ("nether_quartz_ore", min, max, 0),
        ("ancient_debris", min, max, 0),
    ];
    match if legacy { Realm::Normal } else { d.realm } {
        Realm::Normal => {}
        Realm::Nether => {
            rows.retain(|r| !matches!(r.0, "gold_ore" | "nether_quartz_ore" | "ancient_debris"));
            for row in &mut rows {
                row.3 = 0;
            }
            rows.splice(
                ..0,
                [
                    ("nether_quartz_ore", min, max, 7),
                    ("gold_ore", min, max, 3),
                    ("ancient_debris", min, max, 1),
                ],
            );
        }
        Realm::End => {
            for row in &mut rows {
                row.3 = 0;
            }
        }
    }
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
                exact: crate::numbered::numeric(state),
                min,
                max,
                chance,
                offset,
            }
        })
        .collect();
    // All three realms insert fourteen keys including the disabled entries.
    settings.sort_by_key(|row| material_hash(row) & 31);
    settings
}
// WorldIO.migrate and Dimension.readObject restore the pre-layer
// Resources terrain by changing only chance and maximum height. Existing
// minimum heights and seed offsets belong to the saved resource settings.
pub(crate) fn restore_terrain(rows: &mut [Settings], original_world: bool) {
    for row in rows {
        // The migration calls setChance and setMaxLevel with the
        // specific legacy constants, all of which have data value zero.
        let Some(id) = row.exact else { continue };
        if id & 15 != 0 {
            continue;
        }
        (row.chance, row.max) = match id >> 4 {
            14 | 21 => (1, 32),               // gold and lapis
            15 => (5, 48),                    // iron
            16 | 3 | 13 => (9, i32::MAX),     // coal, dirt and gravel
            56 => (1, 16),                    // diamond
            73 => (6, 16),                    // redstone
            9 => (1, i32::MAX),               // stationary water
            11 => (1, 80),                    // stationary lava
            129 if original_world => (0, 32), // emerald
            _ => continue,
        };
    }
}
// ResourceSettings maps can be LinkedHashMaps (including those created by
// clone and the integer migration) or ordinary HashMaps. Only the latter
// redistribute entries into buckets on load and after crossing a threshold.
fn map_mask(size: usize) -> u32 {
    ((size * 4).div_ceil(3).max(16).next_power_of_two() - 1) as u32
}

fn put(rows: &mut Vec<Settings>, row: Settings) {
    if let Some(old) = rows
        .iter_mut()
        .find(|r| r.state == row.state && r.exact == row.exact)
    {
        *old = row;
    } else {
        rows.push(row);
    }
}

fn legacy_settings(s: &Stream, h: Handle) -> Result<Vec<Settings>> {
    fn put_number(table: &mut Vec<(i64, i64)>, id: i64, value: i64) {
        if let Some(old) = table.iter_mut().find(|r| r.0 == id) {
            old.1 = value;
        } else {
            table.push((id, value));
        }
    }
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
    let mut max = numbers("maxLevels")?;
    let mut chances = numbers("chances")?;
    let mut offsets = numbers("seedOffsets")?;
    let mut mins = numbers("minLevels")?;
    let hashed = s.class_name(s.reference(h, "maxLevels")) == Some("java.util.HashMap");
    let mut mask = map_mask(max.len());
    let bucket = |id: i64| {
        let n = id as u32;
        n ^ (n >> 16)
    };
    if hashed {
        max.sort_by_key(|&(id, _)| bucket(id) & mask);
    }
    // readObject first moved stationary water/lava to the flowing IDs.
    // minLevels was not part of that conversion.
    if !max.iter().any(|r| r.0 == 8) {
        for table in [&mut max, &mut chances, &mut offsets] {
            for (from, to) in [(9, 8), (11, 10)] {
                if let Some(&(_, value)) = table.iter().find(|r| r.0 == from) {
                    put_number(table, to, value);
                }
            }
        }
        // Java inserts both new keys before removing either old one.
        mask = mask.max(map_mask(max.len()));
        for table in [&mut max, &mut chances, &mut offsets] {
            table.retain(|r| !matches!(r.0, 9 | 11));
        }
    }
    let mut random = Random::unseeded();
    if !max.iter().any(|r| r.0 == 129) {
        max.push((129, 31));
        put_number(&mut chances, 129, 0);
    }
    if !offsets.iter().any(|r| r.0 == 129) {
        offsets.push((129, random.next_long()));
    }
    if s.reference(h, "minLevels") == Handle::default() {
        mins = max.iter().map(|&(id, _)| (id, 0)).collect();
    }
    if !mins.iter().any(|r| r.0 == 153) {
        mins.push((153, 0));
        put_number(&mut max, 153, 255);
        put_number(&mut chances, 153, 0);
        put_number(&mut offsets, 153, random.next_long());
    }
    if hashed {
        mask = mask.max(map_mask(max.len()));
        max.sort_by_key(|&(id, _)| bucket(id) & mask);
    }
    max.into_iter()
        .map(|(block, ceiling)| {
            let get = |table: &[(i64, i64)]| table.iter().find(|r| r.0 == block).map_or(0, |r| r.1);
            if !(0..4096).contains(&block) {
                return Err("invalid resource block ID".into());
            }
            Ok(Settings {
                state: legacy_state(block, 0)
                    .trim_start_matches("minecraft:")
                    .to_owned(),
                exact: Some((block as u16) << 4),
                min: get(&mins) as i32,
                max: ceiling as i32,
                chance: get(&chances) as i32,
                offset: get(&offsets),
            })
        })
        .collect()
}

pub(crate) fn saved(s: &Stream, h: Handle) -> Result<Vec<Settings>> {
    let version = s.int(h, "version", 0);
    let map = s.reference(h, "settings");
    let hashed = version >= 1 && s.class_name(map) == Some("java.util.HashMap");
    let mut rows = Vec::new();
    let mut mask = 15;
    if version < 1 {
        rows = legacy_settings(s, h)?;
    } else {
        let entries = s.entries(map)?;
        mask = map_mask(entries.len());
        for (key, value) in entries {
            let (state, exact) = s.material_key(key)?;
            put(
                &mut rows,
                Settings {
                    state: state.trim_start_matches("minecraft:").to_owned(),
                    exact,
                    min: s.int(value, "minLevel", 0),
                    max: s.int(value, "maxLevel", 0),
                    chance: s.int(value, "chance", 0),
                    offset: s.number(value, "seedOffset").unwrap_or(0),
                },
            );
        }
        if hashed {
            rows.sort_by_key(|r| material_hash(r) & mask);
        }
    }
    if version < 2 {
        let mut random = Random::unseeded();
        for (state, min, max) in [("copper_ore", 0, 88), ("ancient_debris", -64, 319)] {
            put(
                &mut rows,
                Settings {
                    state: state.into(),
                    exact: None,
                    min,
                    max,
                    chance: 0,
                    offset: random.next_long(),
                },
            );
        }
    }
    if version < 3 {
        // Only the exact WATER and LAVA constants are replaced, never
        // already stationary or nonzero-level entries with the same name.
        for block in [8, 10] {
            if let Some(i) = rows.iter().position(|r| r.exact == Some(block << 4)) {
                let mut row = rows.remove(i);
                row.exact = Some((block + 1) << 4);
                put(&mut rows, row);
                mask = mask.max(map_mask(rows.len() + 1));
            }
        }
    }
    if hashed && version < 3 {
        mask = mask.max(map_mask(rows.len()));
        rows.sort_by_key(|r| material_hash(r) & mask);
    }
    Ok(rows)
}
// None means the dimension has no settings for Resources. An exporter
// created solely for a painted tile still has its own platform defaults.
pub(crate) fn configured_minimum(s: &Stream, source: Handle, settings: Handle) -> Option<u8> {
    if let Some(level) = s.number(source, "importResourcesMinimumLevel") {
        return Some(level.clamp(0, 15) as u8);
    }
    let resources = s.string_field(source, "subsurfaceMaterial") == Some("RESOURCES");
    let saved = || s.int(settings, "minimumLevel", 8).clamp(0, 15) as u8;
    if s.legacy_world(source) {
        // WorldIO.migrate copies the old settings, then disables automatic
        // deposits unless the world used Resources as its subsurface.
        Some(if resources { saved() } else { 0 })
    } else if s.int(source, "wpVersion", 0) < 1 && resources {
        // Dimension.readObject replaces the entire settings entry.
        Some(8)
    } else {
        (settings != Handle::default()).then(saved)
    }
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
        let configured = configured_minimum(s, source, settings);
        let minimum_layer = configured.is_some_and(|level| level > 0);
        if !minimum_layer && !d.has_layer(RESOURCES) {
            return Ok(None);
        }
        let minimum = configured.unwrap_or(if d.cave_floor { 0 } else { 8 });
        let rows = if s.int(source, "wpVersion", 0) < 1
            && s.string_field(source, "subsurfaceMaterial") == Some("RESOURCES")
        {
            let mut rows = defaults(d, 1343, true);
            restore_terrain(&mut rows, false);
            rows
        } else if settings == Handle::default() {
            defaults(d, version, false)
        } else {
            saved(s, settings)?
        };
        let mut deposits = Vec::new();
        for row in rows.into_iter().filter(|r| r.chance > 0) {
            let state = row.state.trim_start_matches("minecraft:");
            let name = state.split('[').next().unwrap();
            let normal = if d.realm == Realm::Nether && name == "gold_ore" {
                palette.intern("nether_gold_ore")?
            } else if let Some(n) = row.exact.filter(|_| palette.numbered()) {
                palette.exact_number(n)?
            } else {
                palette.by_identity(state)?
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
                field: ResourceField::new(
                    name,
                    d.seed().wrapping_add(row.offset),
                    row.min,
                    row.max,
                    row.chance,
                ),
            });
        }
        Ok(Some(Self {
            // Default exporter intensity on a painted tile does not add the
            // layer to Dimension.getMinimumLayers on unpainted tiles.
            minimum_layer,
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
                    .min(chunk.write_limit() - 1);
                let column = &mut chunk.columns[(x + 16 * z) as usize];
                let min = bottoms[(x + 16 * z) as usize].max(chunk.min);
                for y in (min..=top).rev() {
                    for deposit in &self.deposits {
                        if deposit.field.contains(wx, wy, y, intensity) {
                            let block = &mut column[(y - chunk.min) as usize];
                            let replacement =
                                palette.stored(if palette.properties(*block).deepslate {
                                    deposit.deep
                                } else {
                                    deposit.normal
                                });
                            chunk.nbt.replace_block(chunk.min, y, block, replacement);
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
