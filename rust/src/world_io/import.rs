// SPDX-License-Identifier: GPL-3.0-or-later
//! ImportHeightMapOp and HeightMapImporter.importToNewWorld.
use super::*;
use crate::{
    master::{
        heights::{bicubic, Heights},
        theme::Theme,
    },
    object_stream::Field::{Float, Number, Ref},
    perlin::PerlinNoise,
};
use rayon::prelude::*;
use std::collections::BTreeSet;

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportOptions {
    pub defaults: Option<configuration::ImportDefaults>,
    pub image_file: Option<String>,
    pub platform: Option<String>,
    pub from_levels: Option<[i32; 2]>,
    pub to_levels: Option<[i32; 2]>,
    pub shift: [i32; 2],
    pub scale: Option<i32>,
    pub with_water_level: Option<i32>,
    pub with_lower_build_limit: Option<i32>,
    pub with_upper_build_limit: Option<i32>,
}
impl ImportOptions {
    fn limits(&self, platform: &str, water: i32, [low, high]: [i32; 2]) -> Result<(i32, i32)> {
        let p = platform::Platform::get(platform)?;
        let check_limit = |value: i32, label: &str, lower: i32, upper: i32| -> Result<i32> {
            let (direction, boundary, bound) = if value < lower {
                ("lower", "minimum", lower)
            } else if value > upper {
                ("higher", "maximum", upper)
            } else {
                return Ok(value);
            };
            Err(format!("{label} build limit {value} {direction} than map format {boundary} {} build limit of {bound}",label.to_lowercase()).into())
        };
        let min = match self.with_lower_build_limit {
            Some(n) if n!=i32::MIN=>check_limit(n,"Lower",p.min_min_height,p.max_min_height)?,
            _=>p.min_heights.iter().copied().find(|&n|n<=p.min_z && n<=low.min(water))
                .ok_or_else(||format!(
                    "Map format {} not deep enough to accommodate minimum terrain height of {low} or water level of {water}",
                    p.display_name
                ))?,
        };
        let max = match self.with_upper_build_limit {
            Some(n) if n!=i32::MAX=>check_limit(n,"Upper",p.min_max_height,p.max_max_height)?,
            _=>p.max_heights.iter().copied().find(|&n|n>=p.standard_max_height && n>high.max(water))
                .ok_or_else(||format!(
                    "Map format {} not high enough to accommodate maximum terrain height of {high} or water level of {water}",
                    p.display_name
                ))?,
        };
        Ok((min, max))
    }
}

/// HeightMapImporter.calculateFlags and calculateHeight. Direct callers
/// can supply fractional image levels even though ImportHeightMapOp takes ints.
pub struct HeightMapping {
    min: i32,
    max: i32,
    image_low: f64,
    world_low: i32,
    ratio: f64,
    offset: Option<f64>,
    floor: i32,
    variation: i32,
    noise: PerlinNoise,
}

impl HeightMapping {
    pub fn new(
        [min, max]: [i32; 2],
        [low, high]: [f64; 2],
        [bottom, top]: [i32; 2],
        water: i32,
        scaled: bool,
        seed: i64,
    ) -> Self {
        let floor = water.wrapping_sub(20).max(min);
        let one_to_one = low == f64::from(bottom) && high == f64::from(top);
        Self {
            min,
            max,
            image_low: low,
            world_low: bottom,
            ratio: f64::from(top.wrapping_sub(bottom)) / (high - low),
            offset: one_to_one.then_some(if scaled { 0. } else { 0.4375 }),
            floor,
            variation: (water.wrapping_sub(floor) / 2).min(15),
            noise: PerlinNoise::new(seed),
        }
    }

    pub fn height(&self, image: f64) -> f32 {
        let z = match self.offset {
            Some(offset) => image - offset,
            None => (image - self.image_low) * self.ratio + f64::from(self.world_low),
        };
        (z as f32).clamp(self.min as f32, (self.max - 1) as f32)
    }

    pub fn edge(&self, x: i32, y: i32) -> f32 {
        self.floor as f32
            + (self.noise.at_2d(x as f32 / 32.771, y as f32 / 32.771) + 0.5) * self.variation as f32
    }
}

impl World2 {
    pub fn import_height_map(
        name: String,
        size: [i32; 2],
        seed: i64,
        options: ImportOptions,
        config: Option<&[u8]>,
        sample: impl Fn(i32, i32) -> f64 + Sync,
    ) -> Result<Self> {
        let mut world = Self::prepare_height_import(name, config)?;
        world.populate_height_import(size, seed, options, None, sample)?;
        Ok(world)
    }

    // Script-created theme layers must be registered in the destination
    // arena before tile creation, with the same handles used by later edits.
    pub fn prepare_height_import(name: String, config: Option<&[u8]>) -> Result<Self> {
        let stream = match config {
            Some(bytes) => Stream::read(bytes)?,
            None => Stream::empty(),
        };
        Ok(Self {
            name,
            stream,
            spawn: [0, 0],
            dimensions: BTreeMap::new(),
            layers: Layers::new(),
            source: Handle::default(),
            repaired_terrains: vec![],
        })
    }

    pub fn populate_height_import(
        &mut self,
        size: [i32; 2],
        seed: i64,
        options: ImportOptions,
        theme_override: Option<Handle>,
        sample: impl Fn(i32, i32) -> f64 + Sync,
    ) -> Result<()> {
        let s = &mut self.stream;
        let cfg = s.roots.first().copied().unwrap_or_default();
        let defaults = s.reference(cfg, "defaultTerrainAndLayerSettings");
        let theme = theme_override.unwrap_or_else(|| s.reference(cfg, "heightMapDefaultTheme"));
        let mut options = options;
        let config = options
            .defaults
            .take()
            .unwrap_or_else(|| configuration::ImportDefaults::read(s));
        let platform = options.platform.as_deref().unwrap_or(&config.platform);
        let water = options.with_water_level.unwrap_or(62);
        let levels = options.to_levels.unwrap_or([0, 255]);
        let (min, max) = options.limits(platform, water, levels)?;
        if min >= max {
            return Err("lower build limit must be below upper build limit".into());
        }
        s.resize_import_theme(theme, min, max)?;
        let id = s.append_node(Node::Text(platform.to_owned()));
        let platform = s.object("org.pepsoft.worldpainter.Platform", &[("id", Ref(id))]);
        let file = options
            .image_file
            .map(|v| s.append_node(Node::Text(v)))
            .unwrap_or_default();
        let game = s.text_node(&config.game_type);
        let subsurface = s.text_node(&config.subsurface_material);
        let source = s.object(
            "org.pepsoft.worldpainter.World2",
            &[
                ("importFile", Ref(file)),
                (
                    "importTimestamp",
                    Number(chrono::Utc::now().timestamp_millis()),
                ),
                ("wpVersion", Number(13)),
                ("minHeight", Number(min.into())),
                ("maxheight", Number(max.into())),
                ("platform", Ref(platform)),
                ("gameTypeObj", Ref(game)),
                ("allowCheats", Number(config.allow_cheats.into())),
                ("mapFeatures", Number(config.map_features.into())),
                (
                    "createGoodiesChest",
                    Number(config.create_goodies_chest.into()),
                ),
            ],
        );
        let resources = config.resources_minimum_level;
        let high_res = options.from_levels.unwrap_or([0, 255])[1] >= max && levels[1] < max;
        let mut fields = vec![
            ("id", Ref(s.new_id())),
            ("importTheme", Ref(theme)),
            ("importWaterHeight", Number(water.into())),
            ("importFlatSnow", Number((!high_res).into())),
            ("gridSize", Number(config.grid_size.into())),
            ("gridEnabled", Number(config.grid_enabled.into())),
            ("contoursEnabled", Number(config.contours_enabled.into())),
            (
                "contourSeparation",
                Number(config.contour_separation.into()),
            ),
            ("wpVersion", Number(10)),
            ("seed", Number(seed)),
            ("minecraftSeed", Number(27594263)),
            ("minHeight", Number(min.into())),
            ("maxHeight", Number(max.into())),
            ("ceilingHeight", Number(max.into())),
            ("borderLevel", Number(water.into())),
            ("coverSteepTerrain", Number(1)),
            ("generator", Ref(s.reference(cfg, "defaultGeneratorObj"))),
            ("importResourcesMinimumLevel", Number(resources.into())),
            (
                "topLayerMinDepth",
                Number(config.top_layer_min_depth.into()),
            ),
            (
                "topLayerVariation",
                Number(config.top_layer_variation.into()),
            ),
            ("bottomless", Number(config.bottomless.into())),
            ("populate", Number(config.populate.into())),
            ("borderSize", Number(config.border_size.into())),
            ("subsurfaceMaterial", Ref(subsurface)),
        ];
        fields.push(("layerSettings", Ref(s.reference(defaults, "layerSettings"))));
        for (key, value) in [
            ("border", config.border),
            ("wallType", config.wall_type),
            ("roofType", config.roof_type),
        ] {
            if let Some(name) = value {
                fields.push((key, Ref(s.text_node(&name))));
            }
        }
        let dim = s.object("org.pepsoft.worldpainter.Dimension", &fields);
        let layers = &mut self.layers;
        let (anchor, mut project) = read_dimension(s, dim, layers)?;
        for (_, key) in s.entries(s.reference(theme, "layerMap"))? {
            layer(s, key, layers)?;
        }
        let snow = s.reference(theme, "snowLayer");
        if snow != Handle::default() {
            layer(s, snow, layers)?;
        }
        self.source = source;
        let world = self;
        let d = &mut project.dimension;
        let theme = if theme == Handle::default() {
            Theme::imported(seed, min, max, water)
        } else {
            let mut pending = BTreeSet::new();
            let value = Theme::load(world, theme, Handle::default(), None, d, &mut pending)?;
            if let Some(error) = pending.into_iter().next() {
                return Err(error.into());
            }
            value
        };
        let scale = options.scale.unwrap_or(100);
        if scale <= 0 || size.iter().any(|&n| n <= 0) {
            return Err("invalid image size or scale".into());
        }
        let [dx, dy] = options.shift;
        let [w, h] = size;
        let matrix = Heights::transform_matrix([scale as f32 / 100.; 2], options.shift, 0.);
        let [x0, y0, width, height] = if scale == 100 {
            [dx, dy, w, h]
        } else {
            Heights::transform_extent(&matrix, [0, 0, w, h])
        };
        let x1 = x0
            .checked_add(width - 1)
            .ok_or("image exceeds coordinate range")?;
        let y1 = y0
            .checked_add(height - 1)
            .ok_or("image exceeds coordinate range")?;
        world.spawn = [x0 + width / 2, y0 + height / 2];
        let view = world.stream.object(
            "java.awt.Point",
            &[
                ("x", Number(world.spawn[0].into())),
                ("y", Number(world.spawn[1].into())),
            ],
        );
        world.stream.set_field(dim, "lastViewPosition", Ref(view))?;
        let from = options.from_levels.unwrap_or([0, 255]);
        let mapping = HeightMapping::new(
            [min, max],
            from.map(f64::from),
            levels,
            water,
            scale != 100,
            seed,
        );
        let initialise_layers = theme.needs_import_pass();
        let parallel = match &theme {
            Theme::Simple(simple) if !initialise_layers && rayon::current_num_threads() > 1 => {
                simple.deferred_heights().map(|heights| (simple, heights))
            }
            _ => None,
        };
        let generate = |(tx, ty)| {
            let mut result = Tile::new(tx, ty, min, max);
            let tile = &mut result;
            let mut pending = Vec::new();
            if initialise_layers {
                theme.initialise_import_tile(tile, &mapping.noise, min, max);
            }
            for u in 0..128 {
                for v in 0..128 {
                    let x = tx * 128 + u as i32;
                    let y = ty * 128 + v as i32;
                    tile.set_water_level(u, v, water);
                    if x < x0 || x > x1 || y < y0 || y > y1 {
                        tile.set_height(u, v, mapping.edge(x, y));
                        tile.set_terrain(u, v, Terrain::BEACHES.0);
                    } else {
                        let image = if scale == 100 {
                            sample(x - dx, y - dy)
                        } else {
                            let [[sx, _, ox], [_, sy, oy]] = matrix;
                            let a = (f64::from(x as f32) * sx + ox) as f32;
                            let b = (f64::from(y as f32) * sy + oy) as f32;
                            bicubic(a, b, size, false, |a, b| sample(a as i32, b as i32))
                        };
                        tile.set_height(u, v, mapping.height(image));
                        if let Some((simple, deferred)) = &parallel {
                            simple.apply_import_column(tile, u, v, deferred, &mut pending);
                        } else {
                            theme.apply(tile, u, v);
                        }
                    }
                }
            }
            (result, pending)
        };
        let mut positions =
            (x0 >> 7..=x1 >> 7).flat_map(|tx| (y0 >> 7..=y1 >> 7).map(move |ty| (tx, ty)));
        if let Some((simple, _)) = &parallel {
            // Bound temporary storage even for continent-sized imports.
            // Indexed parallel collection retains Java's X-major tile order.
            let batch_size = rayon::current_num_threads() * 4;
            loop {
                let batch: Vec<_> = positions.by_ref().take(batch_size).collect();
                if batch.is_empty() {
                    break;
                }
                let tiles: Vec<_> = batch.into_par_iter().map(&generate).collect();
                for (mut tile, pending) in tiles {
                    simple.finish_import(&mut tile, pending);
                    d.insert_tile(tile);
                }
            }
        } else {
            for position in positions {
                d.insert_tile(generate(position).0);
            }
        }
        world.dimensions.insert(anchor.clone(), project);
        // Resolve default noise offsets once, like Dimension's constructor.
        // Subsequent saves and exports of this world must use the same seeds.
        let settings = world
            .stream
            .entries(world.stream.reference(dim, "layerSettings"))?;
        if !settings.iter().any(|&(key, _)| {
            world.stream.class_name(key) == Some("org.pepsoft.worldpainter.layers.Resources")
        }) {
            let values = world.script_settings(&anchor, "Resources")?;
            world.set_script_settings(&anchor, "Resources", &values, None)?;
        }
        world.init_history(false)
    }
}

impl World2 {
    /// InstallCustomTerrainOp accepts one-based slots, or the first unused slot.
    pub fn install_terrain(&mut self, data: &[u8], slot: i32) -> Result<i32> {
        let s = &mut self.stream;
        let h = *s
            .read_part(GzDecoder::new(data))?
            .first()
            .ok_or("empty terrain file")?;
        if s.class_name(h) != Some("org.pepsoft.worldpainter.MixedMaterial") {
            return Err("invalid custom terrain".into());
        }
        self.install_material(h, slot)
    }
    /// A material reference remains valid after its slot is reassigned.
    /// Cross-world installs copy only the referenced material graph.
    pub fn install_project_material(
        &mut self,
        source: Option<&World2>,
        h: Handle,
        slot: i32,
    ) -> Result<i32> {
        let stream = source.map_or(&self.stream, |w| &w.stream);
        if h == Handle::default() {
            if !(1..=96).contains(&slot) {
                return Err("invalid custom terrain slot".into());
            }
        } else if stream.class_name(h) != Some("org.pepsoft.worldpainter.MixedMaterial") {
            return Err("expected MixedMaterial".into());
        }
        let local = if let Some(w) = source {
            self.stream.import_graph(&w.stream, h)?
        } else {
            h
        };
        self.install_material(local, slot)
    }
    pub(super) fn install_material(&mut self, h: Handle, slot: i32) -> Result<i32> {
        let s = &mut self.stream;
        let array = s.reference(self.source, "mixedMaterials");
        let mut slots = s.elements(array).collect::<Vec<_>>();
        if array == Handle::default() && s.int(self.source, "wpVersion", 0) < 1 {
            slots = s
                .elements(s.reference(self.source, "customMaterials"))
                .collect();
        }
        slots.resize(96, Handle::default());
        let idx = if slot > 0 {
            usize::try_from(slot - 1)?
        } else {
            slots
                .iter()
                .position(|&h| h == Handle::default())
                .ok_or("No free custom terrain slots")?
        };
        let terrain = Terrain::from_enum_name(&format!("CUSTOM_{}", idx + 1))
            .ok_or("Invalid terrain slot")?;
        slots[idx] = h;
        let array = s.append_node(Node::Objects(slots, Handle::default()));
        s.set_field(self.source, "mixedMaterials", Ref(array))?;
        self.repaired_terrains.retain(|&(_, t)| t != terrain);
        for project in self.dimensions.values_mut() {
            project
                .dimension
                .set_terrain_biome(terrain, u8::try_from(s.int(h, "biome", -1)).ok());
        }
        Ok(terrain.script_index())
    }
    /// Layer.equals compares the persistent ID. Walking only the asset's
    /// reachable graph keeps unrelated dimensions and tile buffers out of
    /// the destination. Report transferred children for live script edits.
    pub fn import_project_layer(
        &mut self,
        source: &World2,
        key: Layer,
    ) -> Result<(Layer, Vec<(Layer, Layer)>)> {
        let root = source.script_layer_handle(key);
        if root == Handle::default() {
            return Err("missing source layer".into());
        }
        let id = source.stream.layer_id(root)?;
        if let Some(&(local, _)) = self.layers.get(id) {
            if local.size != key.size {
                return Err(format!("incompatible data size for layer {id}").into());
            }
            return Ok((local, vec![]));
        }
        let mut copied = HashMap::new();
        for (name, &(_, old)) in &source.layers {
            if let Some(&(_, local)) = self.layers.get(name) {
                copied.insert(old, local);
            }
        }
        let start = self.stream.checkpoint();
        let h = self
            .stream
            .import_graph_with(&source.stream, root, &mut copied)?;
        let local = layer(&self.stream, h, &mut self.layers)?;
        crate::combined::register_from(&self.stream, &mut self.layers, vec![h])?;
        let mut children = Vec::new();
        for (name, &(child, old)) in &source.layers {
            if child == key || matches!(child.id, LayerId::Builtin(_)) {
                continue;
            }
            if let Some(&new) = copied.get(&old) {
                if self.stream.added_since(new, start) {
                    if let Some(&(bound, _)) = self.layers.get(name) {
                        children.push((child, bound));
                    }
                }
            }
        }
        Ok((local, children))
    }
    pub fn import_layer(&mut self, data: &[u8]) -> Result<Layer> {
        let s = &mut self.stream;
        let root = *s
            .read_part(GzDecoder::new(data))?
            .first()
            .ok_or("empty layer file")?;
        if !s.instance_of(root, "org.pepsoft.worldpainter.layers.Layer") {
            return Err("invalid layer file".into());
        }
        let key = layer(s, root, &mut self.layers)?;
        crate::combined::register_children(s, &mut self.layers)?;
        Ok(key)
    }
    pub fn set_cover_parameters(
        &mut self,
        key: Layer,
        thickness: Option<i32>,
        width: Option<i32>,
    ) -> Result<()> {
        self.update_cover(
            key,
            &super::script_material::CoverChanges {
                thickness,
                width,
                ..Default::default()
            },
        )
    }
    pub fn layer_by_name(&self, name: &str) -> Option<Layer> {
        self.layers
            .values()
            .find(|(key, h)| {
                self.stream.string_field(*h, "name") == Some(name)
                    && self
                        .dimensions
                        .values()
                        .any(|p| p.dimension.has_layer(*key))
            })
            .map(|(l, _)| *l)
    }
}

impl World2 {
    /// Build a sheer cover from top-to-bottom (legacy block ID, depth) rows.
    /// The normal first pass exporter handles clipping and material placement.
    pub fn terrain_cover(&mut self, name: &str, rows: &[(u8, i32)], colour: i32) -> Result<Layer> {
        if rows.is_empty() {
            return Err("empty cover".into());
        }
        let s = &mut self.stream;
        let mut depth = 0i32;
        let mut entries = Vec::new();
        for &(block, n) in rows {
            if n <= 0 {
                return Err("invalid cover depth".into());
            }
            depth = depth.checked_add(n).ok_or("cover thickness overflow")?;
            let material = s.object(
                "org.pepsoft.minecraft.Material",
                &[("blockType", Number(block.into()))],
            );
            entries.push(s.object(
                "org.pepsoft.worldpainter.MixedMaterial$Row",
                &[
                    ("material", Ref(material)),
                    ("occurrence", Number(n.into())),
                    ("scale", Float(1.)),
                ],
            ));
        }
        let mode = s.text_node(if entries.len() == 1 {
            "SIMPLE"
        } else {
            "LAYERED"
        });
        let rows = s.append_node(Node::Objects(entries, Handle::default()));
        let label = s.text_node(name);
        let id = s.new_id();
        let mixed = s.object(
            "org.pepsoft.worldpainter.MixedMaterial",
            &[
                ("mode", Ref(mode)),
                ("rows", Ref(rows)),
                ("scale", Float(1.)),
                ("biome", Number(-1)),
                ("name", Ref(label)),
                ("id", Ref(id)),
            ],
        );
        let key = self.new_cover(&super::scripted::custom_layer_id(name), name, name, colour)?;
        let h = self.script_layer_handle(key);
        self.stream.set_field(h, "mixedMaterial", Ref(mixed))?;
        self.set_cover_parameters(key, Some(-depth), None)?;
        Ok(key)
    }
}
