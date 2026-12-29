// SPDX-License-Identifier: GPL-3.0-or-later
//! JavaWorldExporter settings and native detail dimension export.
use crate::{
    anvil::{self, Result},
    chunk_factory::{FirstPassLayerExporter, WorldPainterChunkFactory},
    export::{export_pipeline, ExportStats},
    export_settings::{Step, WorldExportSettings},
    jnbt::TypedTag,
    materials::{NamedPalette, TerrainState},
    mc118::AnvilWriter,
    object_stream::{Field, Handle},
    world_io::{ProjectDimension, World2},
};
use fastnbt::{nbt, Value};
use flate2::{write::GzEncoder, Compression};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub mod backup;

pub(crate) const MC_26_1: i32 = 4786;

fn write_nbt(file: &File, tag: &TypedTag) -> Result<()> {
    let mut gz = GzEncoder::new(file, Compression::default());
    if tag.empty_lists.is_empty() {
        fastnbt::to_writer(&mut gz, &tag.value)?;
    } else {
        let mut bytes = vec![fastnbt::Tag::Compound as u8, 0, 0];
        tag.write_payload(&mut bytes)?;
        gz.write_all(&bytes)?;
    }
    gz.finish()?;
    Ok(())
}

/// The main exporter combines layers in a set. TunnelLayerExporter
/// appends minimum layers to a list, while FloatingLayerExporter uses
/// a per-tile TreeSet for its first pass only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayerScope {
    Main,
    CaveFloor,
    FloatingFloor,
}

impl LayerScope {
    // Only AbstractWorldExporter filters excluded custom layers. Floor
    // exporters enumerate the dimension or tile layers directly.
    pub(crate) fn includes_custom(
        self,
        s: &crate::object_stream::Stream,
        h: crate::object_stream::Handle,
    ) -> bool {
        self != Self::Main || s.exports_custom_layer(h)
    }

    pub(crate) fn feature_count(
        self,
        d: &crate::dimension::Dimension,
        layer: crate::tile::Layer,
        minimum: bool,
    ) -> usize {
        // AbstractTunnelLayerExporter.addFeatures uses the same list
        // construction for floating floors and custom cave floors.
        1 + usize::from(self != Self::Main && minimum && d.has_layer(layer))
    }
}

pub struct ExportReport {
    /// From export validation to closing level.dat, excluding project loading.
    pub elapsed: Duration,
    pub dimensions: BTreeMap<i32, ExportStats>,
    pub pending: BTreeSet<String>,
}

impl World2 {
    pub(crate) fn export_version(&self) -> Result<i32> {
        let s = &self.stream;
        if s.legacy_world(self.source) {
            return Ok(0);
        }
        // A script can retarget a loaded project after migration.
        if s.int(self.source, "scriptPlatform", 0) != 0 {
            let id = s
                .string_field(s.reference(self.source, "platform"), "id")
                .ok_or("missing platform")?;
            return Ok(crate::world_io::platform::Platform::get(id)?.export_version());
        }
        // World2.readObject replaces the platform at version six, even
        // when a stream also carries a newer platform field.
        if s.int(self.source, "wpVersion", 0) < 6 {
            return Ok(match s.int(self.source, "version", 0) {
                0x4abc => 0,
                0x4abd => 1343,
                _ if s.int(self.source, "maxheight", 128) == 256 => 1343,
                _ => 0,
            });
        }
        let platform = s
            .string_field(s.reference(self.source, "platform"), "id")
            .unwrap_or("unknown");
        Ok(crate::world_io::platform::Platform::get(platform)?.export_version())
    }
    // WorldIO.migrate keeps the new World2 mapFeatures default. Saved
    // World2 instances without this flag deserialize it as false.
    pub(crate) fn map_features(&self) -> bool {
        self.stream.legacy_world(self.source) || self.stream.int(self.source, "mapFeatures", 0) != 0
    }
    fn detail(&self, dim: i32) -> Option<&ProjectDimension> {
        self.dimensions
            .iter()
            .find(|(a, _)| a.dim == dim && a.role == "DETAIL" && !a.invert && a.id == 0)
            .map(|(_, d)| d)
    }
    // World2.readObject moved the world-wide generator to each detail
    // dimension in version 9. The Nether and End used terrain seeds.
    pub(crate) fn generator_settings(
        &self,
        id: i32,
        project: &ProjectDimension,
    ) -> (&str, i64, Handle) {
        let s = &self.stream;
        let version = s.int(self.source, "wpVersion", 0);
        // World2.readObject replaces all dimension generators during the
        // migration. Never mix a replaced generator's settings with its successor.
        let generator = if version >= 9 || s.int(project.source, "scriptGenerator", 0) != 0 {
            s.reference(project.source, "generator")
        } else {
            Handle::default()
        };
        if let Some(kind) = s.string_field(generator, "type") {
            return (
                kind,
                s.number(generator, "seed")
                    .unwrap_or(project.minecraft_seed),
                generator,
            );
        }
        let seed = if version < 9 && id != 0 {
            project.dimension.seed()
        } else {
            project.minecraft_seed
        };
        let kind = match id {
            1 => "NETHER",
            2 => "END",
            _ if version >= 9 => "LARGE_BIOMES",
            _ => s.string_field(self.source, "generator").unwrap_or_else(|| {
                let factory = s.reference(project.source, "tileFactory");
                let theme = crate::master::factory_theme(s, factory);
                let low = version < 1
                    && s.instance_of(factory, crate::master::HEIGHT_MAP_FACTORY)
                    && s.int(theme, "waterHeight", 62) < 32
                    // WorldIO.migrate also checks base height. The later
                    // World2.readObject migration only checks water level.
                    && (!s.legacy_world(self.source)
                        || crate::master::base_height(s, factory).is_some_and(|z| z < 32.));
                if low
                    || (version < 1 && s.string_field(self.source, "generatorName") == Some("FLAT"))
                {
                    "FLAT"
                } else {
                    "DEFAULT"
                }
            }),
        };
        (kind, seed, generator)
    }
    // JavaWorldExporter.createWorld takes the World2 limits. A detail
    // dimension may occupy only part of that vertical range.
    fn level_limits(&self, version: i32) -> Result<(i32, i32)> {
        let s = &self.stream;
        let surface = self.detail(0).ok_or("missing overworld detail dimension")?;
        let limits = surface.dimension.build_limits();
        if s.legacy_world(self.source) {
            // WorldIO.migrate constructs World2 from the old tile factory.
            return Ok(limits);
        }
        let wp = s.int(self.source, "wpVersion", 0);
        let platform_min = if version >= 2860 { -64 } else { 0 };
        let min = if wp < 12 || version <= 2230 {
            platform_min
        } else {
            s.int(self.source, "minHeight", platform_min)
        };
        // World2's serialized maximum retains its original lowercase spelling.
        let max = match s.int(self.source, "maxheight", limits.1) {
            0 if wp < 1 => 128,
            n => n,
        };
        if max.checked_sub(min).is_none_or(|height| height <= 0) {
            return Err("invalid World2 build limits".into());
        }
        Ok((min, max))
    }

    fn level_tags(
        &self,
        name: &str,
        options: &WorldExportSettings,
        ms: i64,
        max_height: i32,
    ) -> Result<(TypedTag, Option<TypedTag>)> {
        let s = &self.stream;
        let w = self.source;
        let version = self.export_version()?;
        let surface = self.detail(0).ok_or("missing overworld detail dimension")?;
        let spawn = options.spawn(self);
        let mut root = anvil::level(name, spawn, ms);
        let mut empty_lists = Vec::new();
        let Value::Compound(tags) = &mut root else {
            unreachable!()
        };
        let Some(Value::Compound(data)) = tags.get_mut("Data") else {
            unreachable!()
        };
        if !options.includes(0) || version == MC_26_1 {
            for key in ["SpawnX", "SpawnY", "SpawnZ", "SpawnDimension", "Player"] {
                data.remove(key);
            }
        }
        if version == MC_26_1 && options.includes(0) {
            let pos = fastnbt::IntArray::new(spawn.to_vec());
            data.insert(
                "spawn".into(),
                nbt!({"dimension":"minecraft:overworld","pos":pos,"yaw":0i32,"pitch":0i32}),
            );
        }
        data.insert("DataVersion".into(), Value::Int(version));
        data.insert(
            "Version".into(),
            nbt!({"Id":version,"Name":"WorldPainter","Snapshot":(crate::is_snapshot() as i8)}),
        );
        data.insert("MapHeight".into(), Value::Int(max_height));
        let wp = s.int(w, "wpVersion", 0);
        let mode = if wp < 6 {
            match s.int(w, "gameType", 0) {
                1 => "CREATIVE",
                2 => "ADVENTURE",
                3 => "HARDCORE",
                // World2 resets the old -1 sentinel to survival.
                -1 | 0 => "SURVIVAL",
                other => return Err(format!("invalid legacy game type {other}").into()),
            }
        } else {
            s.string_field(w, "gameTypeObj").unwrap_or("SURVIVAL")
        };
        let hard = mode == "HARDCORE";
        let game = match mode {
            "CREATIVE" => 1,
            "ADVENTURE" => 2,
            _ => 0,
        };
        data.insert("GameType".into(), Value::Int(game));
        data.insert("hardcore".into(), Value::Byte(hard as i8));
        data.insert(
            "Difficulty".into(),
            Value::Byte(if hard {
                3
            } else if wp < 2 {
                2
            } else {
                s.int(w, "difficulty", 2) as i8
            }),
        );
        if hard {
            data.insert("DifficultyLocked".into(), Value::Byte(1));
        }
        data.insert(
            "allowCommands".into(),
            Value::Byte((!hard && s.int(w, "allowCheats", 0) != 0) as i8),
        );
        // Older streams get a fresh BorderSettings with the defaults
        // already supplied by anvil::level.
        let border = if wp < 4 {
            Handle::default()
        } else {
            s.reference(w, "borderSettings")
        };
        for (key, field) in [
            ("BorderCenterX", "centreX"),
            ("BorderCenterZ", "centreY"),
            ("BorderSize", "size"),
            ("BorderSafeZone", "safeZone"),
            ("BorderWarningBlocks", "warningBlocks"),
            ("BorderWarningTime", "warningTime"),
            ("BorderSizeLerpTarget", "sizeLerpTarget"),
        ] {
            if let Some(n) = s.number(border, field) {
                data.insert(key.into(), Value::Double(n as f64));
            }
        }
        if let Some(Field::Float(n)) = s.field(border, "damagePerBlock") {
            data.insert("BorderDamagePerBlock".into(), Value::Double(*n));
        }
        data.insert(
            "BorderSizeLerpTime".into(),
            Value::Long(s.number(border, "sizeLerpTime").unwrap_or(0)),
        );
        let seed = surface.minecraft_seed;
        if version == 0 {
            data.retain(|key, _| !key.starts_with("Border"));
            data.remove("Version");
            data.remove("DataVersion");
            data.insert("version".into(), Value::Int(0x4abc));
        }
        if max_height == if version == 0 { 128 } else { 256 } {
            data.remove("MapHeight");
        }
        if version <= 2230 {
            crate::mc115::level_settings(data, self, surface, version, &mut empty_lists)?;
            return Ok((
                TypedTag {
                    value: root,
                    empty_lists,
                },
                None,
            ));
        }
        let mut dims = std::collections::HashMap::new();
        for (id, key, default_generator) in [
            (0, "minecraft:overworld", "LARGE_BIOMES"),
            (1, "minecraft:the_nether", "NETHER"),
            (2, "minecraft:the_end", "END"),
        ] {
            if let Some(project) = self.detail(id) {
                if let Some(flat) = project
                    .dimension
                    .border
                    .endless_preset(&project.dimension, s.roof_type(project.source))
                {
                    dims.insert(key.to_owned(), flat.dimension(key));
                    continue;
                }
            }
            let (kind, generator_seed, generator) = self
                .detail(id)
                .map(|d| self.generator_settings(id, d))
                .unwrap_or((default_generator, seed, Handle::default()));
            // The dimension type identifies the destination. JavaLevel selects
            // both noise settings and biome source from the generator itself.
            let path: &[&str] = if version == MC_26_1 {
                &["data", "dimensions", key, "generator"]
            } else {
                &["Data", "WorldGenSettings", "dimensions", key, "generator"]
            };
            let (preset, settings) = match kind {
                "CUSTOM"
                    if s.class_name(s.reference(generator, "settings"))
                        == Some("org.jnbt.CompoundTag") =>
                {
                    let custom =
                        s.nbt_at(s.reference(generator, "settings"), path, &mut empty_lists)?;
                    dims.insert(key.to_owned(), nbt!({"type":key,"generator":custom}));
                    continue;
                }
                "FLAT" => {
                    let flat = crate::superflat::Preset::load(self, generator, version)?;
                    if flat.layers.is_empty() {
                        let mut layers = path.to_vec();
                        layers.extend(["settings", "layers"]);
                        crate::jnbt::EmptyList::compounds(&mut empty_lists, &layers);
                    }
                    dims.insert(key.to_owned(), flat.dimension(key));
                    continue;
                }
                "LARGE_BIOMES" => ("minecraft:overworld", "minecraft:large_biomes"),
                "AMPLIFIED" => ("minecraft:overworld", "minecraft:amplified"),
                "DEFAULT" => ("minecraft:overworld", "minecraft:overworld"),
                "NETHER" => ("minecraft:nether", "minecraft:nether"),
                "END" => ("minecraft:end", "minecraft:end"),
                "CUSTOM" => {
                    return Err(
                        format!("custom generator for {key} requires a compound tag").into(),
                    )
                }
                other => return Err(format!("unsupported generator {other} for {key}").into()),
            };
            dims.insert(key.to_owned(), {
                let seed = generator_seed;
                if version == 2724 {
                    crate::mc115::dimension(key, settings, seed)
                } else {
                    anvil::dimension(key, preset, settings, seed)
                }
            });
        }
        let features = self.map_features() as i8;
        if version == MC_26_1 {
            // Java261Level.save stores the generator in its own compressed NBT file.
            data.remove("WorldGenSettings");
            let generation = nbt!({"DataVersion":version,"data":{"seed":seed,"generate_structures":features,"dimensions":dims}});
            Ok((
                root.into(),
                Some(TypedTag {
                    value: generation,
                    empty_lists,
                }),
            ))
        } else {
            data.insert(
                "WorldGenSettings".into(),
                nbt!({"seed":seed,"generate_features":features,"dimensions":dims}),
            );
            Ok((
                TypedTag {
                    value: root,
                    empty_lists,
                },
                None,
            ))
        }
    }

    pub(crate) fn first_layers(
        &self,
        d: &crate::dimension::Dimension,
        h: crate::object_stream::Handle,
        palette: &mut NamedPalette,
        skip_resources: bool,
        pending: &mut BTreeSet<String>,
        scope: LayerScope,
    ) -> Result<Vec<Box<dyn crate::chunk_factory::FirstPassLayerExporter>>> {
        let s = &self.stream;
        let mut out: Vec<Box<dyn crate::chunk_factory::FirstPassLayerExporter>> = Vec::new();
        if !skip_resources {
            if let Some(resources) = crate::resources::ResourcesExporter::load_for_version(
                d,
                s,
                h,
                palette,
                self.export_version()?,
            )? {
                if scope == LayerScope::CaveFloor
                    && resources.apply_everywhere()
                    && d.has_layer(crate::tile::RESOURCES)
                {
                    out.push(Box::new(resources.clone()));
                }
                out.push(Box::new(resources));
            }
            for pockets in crate::pockets::Pockets::load(self, d, palette, scope, pending)? {
                out.push(Box::new(pockets));
            }
        }
        for cover in crate::ground_cover::GroundCover::load_in(self, d, palette, scope)? {
            out.push(Box::new(cover));
        }
        out.sort_by(|a, b| a.order().compare(b.order()));
        Ok(out)
    }
    pub(crate) fn feature_layers(
        &self,
        d: &crate::dimension::Dimension,
        h: crate::object_stream::Handle,
        palette: &mut NamedPalette,
        options: &WorldExportSettings,
        scope: LayerScope,
    ) -> Result<Vec<Box<dyn crate::export::SecondPassLayerExporter>>> {
        let s = &self.stream;
        let mut second_pass = crate::trees::TreesExporter::load_in(s, h, d, scope)?;
        if !options.skips(Step::Caves) {
            second_pass.extend(crate::caves::Carver::load_for_version(
                s,
                h,
                d,
                self.export_version()?,
                scope,
            )?);
        }
        second_pass.extend(crate::surface_layers::load(self, h, d, scope)?);
        second_pass.extend(crate::plants::PlantLayer::load(
            self,
            d,
            options.disable_block_rules,
            scope,
        )?);
        if let Some(river) = crate::river::River::load(d, palette)? {
            second_pass.push(Box::new(river));
        }
        second_pass.extend(crate::objects::layer::Bo2LayerExporter::load_in(
            self, d, palette, scope,
        )?);
        if let Some(frost) = crate::frost::FrostExporter::load(s, h, d)? {
            for _ in 0..scope.feature_count(d, crate::tile::FROST, frost.everywhere) {
                second_pass.push(Box::new(frost));
            }
        }
        second_pass.sort_by(|a, b| a.order().compare(b.order()));
        Ok(second_pass)
    }
    fn passes<'a>(
        &self,
        options: &WorldExportSettings,
        selection: Option<&crate::export::TileSelection>,
        terrain_state: &std::sync::Arc<TerrainState>,
        project: &'a ProjectDimension,
        anchor: &crate::world_io::Anchor,
        pending: &mut BTreeSet<String>,
        used: &mut BTreeSet<crate::world_io::Anchor>,
        d: &'a crate::dimension::Dimension,
    ) -> Result<(
        WorldPainterChunkFactory<'a>,
        NamedPalette,
        Vec<Box<dyn crate::export::SecondPassLayerExporter>>,
    )> {
        let s = &self.stream;
        let h = project.source;
        let mut factory = WorldPainterChunkFactory::new(d);
        let version = self.export_version()?;
        factory.mc_region = version == 0;
        factory.supports_population = version >= 2860 || version <= 1343;
        factory.numbered_biomes = version == 1343;
        factory.named_biomes = version >= 2860;
        factory.custom_biomes = Some(&project.custom_biomes);
        factory.column_biomes = version == 2230;
        let mut palette = NamedPalette::with_terrain(d.seed(), terrain_state.clone());
        palette.set_platform(version);
        palette.load_custom(self)?;
        for layer in self.first_layers(
            d,
            h,
            &mut palette,
            options.skips(Step::Resources),
            pending,
            LayerScope::Main,
        )? {
            factory.add_exporter(layer);
        }
        factory.roof = match s.roof_type(h) {
            Some("BEDROCK") => Some(palette.intern("bedrock")?),
            Some("BARIER") => Some(palette.intern("barrier")?),
            _ => None,
        };
        let mut second_pass = self.feature_layers(d, h, &mut palette, options, LayerScope::Main)?;
        if !options.skips(Step::Caves) {
            let (first, tunnels) = crate::tunnel::load(
                self,
                anchor,
                d,
                &mut palette,
                pending,
                used,
                options,
                selection,
            )?;
            for layer in first {
                factory.add_exporter(layer);
            }
            second_pass.extend(tunnels);
        }
        if anchor.dim == 0 && !anchor.invert {
            if let Some(chest) = crate::goodies::GoodiesChest::load(self, version) {
                second_pass.push(Box::new(chest));
            }
        }
        Ok((factory, palette, second_pass))
    }
    /// Export into a new directory so a failed export cannot overwrite an existing world.
    pub fn export(&self, path: &Path) -> Result<ExportReport> {
        self.export_with_settings(path, &WorldExportSettings::default())
    }
    pub fn export_with_settings(
        &self,
        path: &Path,
        options: &WorldExportSettings,
    ) -> Result<ExportReport> {
        self.export_named(path, &self.name, options)
    }

    /// JavaWorldExporter.createWorld uses the supplied name for LevelName.
    /// Keep the caller's destination path independent of this display string.
    pub fn export_named(
        &self,
        path: &Path,
        name: &str,
        options: &WorldExportSettings,
    ) -> Result<ExportReport> {
        self.export_named_progress(path, name, options, &mut |_, _| Ok(()))
    }

    pub fn export_named_progress(
        &self,
        path: &Path,
        name: &str,
        options: &WorldExportSettings,
        progress: &mut dyn FnMut(i32, f32) -> Result<()>,
    ) -> Result<ExportReport> {
        let started = Instant::now();
        options.validate(self)?;
        let version = self.export_version()?;
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let mut pending = BTreeSet::new();
        let terrain_state = std::sync::Arc::new(TerrainState::new(
            crate::block_properties::CustomMaterials::load(&options.materials, &mut pending)?,
        ));
        let mut dimensions = BTreeMap::new();
        let limits = self.level_limits(version)?;
        let (level, generation) =
            self.level_tags(name, options, time.as_millis().try_into()?, limits.1)?;
        let s = &self.stream;
        fs::create_dir(path)?;
        let lock = path.join("session.lock");
        fs::write(&lock, (time.as_millis() as i64).to_be_bytes())?;
        self.write_height_pack(path, limits)?;
        // Hold the same exclusive record lock as Java FileChannel.lock()
        // until the final session timestamp has been written. Unix flock
        // locks are independent of Java's fcntl locks.
        let level_file = File::create_new(path.join("level.dat"))?;
        #[cfg(unix)]
        rustix::fs::fcntl_lock(&level_file, rustix::fs::FlockOperation::LockExclusive)?;
        #[cfg(not(unix))]
        level_file.lock()?;
        write_nbt(&level_file, &level)?;
        if version == 0 {
            crate::numbered::height_files(path, limits.1)?;
        }
        if let Some(generation) = generation {
            let dir = path.join("data/minecraft");
            fs::create_dir_all(&dir)?;
            write_nbt(
                &File::create_new(dir.join("world_gen_settings.dat"))?,
                &generation,
            )?;
        }
        self.copy_data_packs(path, options, &mut pending)?;
        let mut used = BTreeSet::new();
        // Built-in layers are decoded by world_io::layer. Some (for
        // example GardenCategory) supply input to other exporters. Java's
        // Layer.getExporter also returns null for editor-only masks.
        for (id, (layer, key)) in &self.layers {
            if matches!(layer.id, crate::tile::LayerId::Builtin(_)) {
                continue;
            }
            let class = s
                .class_name(*key)
                .and_then(|name| name.strip_prefix("org.pepsoft.worldpainter.layers."));
            match class {
                Some("CustomAnnotationLayer" | "NotPresentBlock" | "Dirty" | "Delete") => (),
                Some(
                    "CliffCarver"
                    | "Bo2Layer"
                    | "CombinedLayer"
                    | "groundcover.GroundCoverLayer"
                    | "pockets.UndergroundPocketsLayer"
                    | "plants.PlantLayer"
                    | "tunnel.TunnelLayer",
                ) => (),
                _ => {
                    pending.insert(format!("layer {id} has no dedicated exporter"));
                }
            }
        }
        for (a, project) in &self.dimensions {
            if !options.includes(a.dim) {
                continue;
            }
            if matches!(a.role.as_str(), "CAVE_FLOOR" | "FLOATING_FLOOR") {
                continue;
            }
            if ((a.invert && a.role == "DETAIL") || (!a.invert && a.role == "MASTER"))
                && a.id == 0
                && self.detail(a.dim).is_some()
            {
                continue;
            }
            if a.role != "DETAIL" || a.invert || a.id != 0 {
                pending.insert(format!("unmerged dimension {a:?}"));
                continue;
            }
            let dir = match a.dim {
                0 if version == MC_26_1 => path.join("dimensions/minecraft/overworld"),
                1 if version == MC_26_1 => path.join("dimensions/minecraft/the_nether"),
                2 if version == MC_26_1 => path.join("dimensions/minecraft/the_end"),
                0 => path.to_owned(),
                1 => path.join("DIM-1"),
                2 => path.join("DIM1"),
                _ => return Err("unsupported realm".into()),
            };
            // JavaWorldExporter creates each provider directory even if no
            // chunk ultimately supplies data for that type.
            let mut folders = vec![dir.join("region")];
            if version >= 2860 {
                folders.push(dir.join("entities"));
            }
            for folder in &folders {
                fs::create_dir_all(folder)?;
            }
            progress(a.dim, 0.)?;
            let dimension_started = Instant::now();
            let h = project.source;
            let selected = options.selected_tiles();
            let selection = selected.as_ref();
            let mut surface = self.expand_selected(&project.dimension, selection)?;
            if let Some(master) = self.master(a.dim) {
                self.attach_master(surface.to_mut(), master, selection, &mut pending)?;
            }
            if let Some(tiles) = selection {
                self.prepare_region_layers(&mut surface, tiles.keys)?;
            }
            let (mut factory, mut palette, mut second_pass) = self.passes(
                options,
                selection,
                &terrain_state,
                project,
                a,
                &mut pending,
                &mut used,
                &surface,
            )?;
            let ceiling_project = self.dimensions.get(&crate::world_io::Anchor {
                invert: true,
                ..a.clone()
            });
            let mut upper_dimension = ceiling_project
                .map(|upper| self.expand_selected(&upper.dimension, selection))
                .transpose()?;
            if let (Some(tiles), Some(upper)) = (selection, upper_dimension.as_mut()) {
                self.prepare_region_layers(upper, tiles.keys)?;
            }
            let mut ceiling =
                if let (Some(upper), Some(dim)) = (ceiling_project, upper_dimension.as_deref()) {
                    let (factory, palette, layers) = self.passes(
                        options,
                        selection,
                        &terrain_state,
                        upper,
                        &crate::world_io::Anchor {
                            invert: true,
                            ..a.clone()
                        },
                        &mut pending,
                        &mut used,
                        dim,
                    )?;
                    Some(crate::ceiling::Ceiling {
                        factory,
                        palette,
                        layers,
                        height: upper.ceiling_height,
                        to_floor: Vec::new(),
                        to_ceiling: Vec::new(),
                    })
                } else {
                    None
                };
            let writer = AnvilWriter {
                custom_biomes: project.custom_biomes.clone(),
            };
            let post = crate::post_process::PostProcessor::load(s, h).with_settings(options);
            let properties = crate::lighting::BlockPropertiesCalculator::load(s, h)
                .for_version(version)
                .with_settings(options);
            let mut stats = export_pipeline(
                &mut factory,
                selection,
                &mut palette,
                &mut second_pass,
                ceiling.as_mut(),
                (!options.disable_block_rules).then_some(&post),
                Some(&properties),
                options.threads,
                options.global_fixups,
                options.observer.as_ref(),
                &mut |fraction| progress(a.dim, fraction),
                crate::export::Output::Files(&|region, p| {
                    for c in region.chunks.values_mut() {
                        crate::block_entities::normalise(c, p);
                    }
                    if version <= 1343 {
                        crate::numbered::write_region(
                            &dir,
                            region,
                            p,
                            time.as_secs() as u32,
                            version == 0,
                        )
                    } else if version <= 2724 {
                        crate::mc115::write_region(&dir, region, p, time.as_secs() as u32)
                    } else {
                        writer.write_region(&dir, region, p, time.as_secs() as u32)
                    }
                }),
            )?;
            stats.elapsed = dimension_started.elapsed();
            for folder in folders {
                for entry in fs::read_dir(folder)? {
                    let metadata = entry?.metadata()?;
                    if metadata.is_file() {
                        stats.region_bytes += metadata.len();
                    }
                }
            }
            dimensions.insert(a.dim, stats);
            progress(a.dim, 1.)?;
        }
        for a in self.dimensions.keys().filter(|a| {
            options.includes(a.dim)
                && !options.skips(Step::Caves)
                && matches!(a.role.as_str(), "CAVE_FLOOR" | "FLOATING_FLOOR")
                && !used.contains(a)
        }) {
            pending.insert(format!("unused floor dimension {a:?}"));
        }
        fs::write(
            lock,
            (SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64).to_be_bytes(),
        )?;
        drop(level_file);
        Ok(ExportReport {
            elapsed: started.elapsed(),
            dimensions,
            pending,
        })
    }
}
