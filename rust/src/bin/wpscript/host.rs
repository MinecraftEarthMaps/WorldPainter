// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    env,
    fs::{self, File},
    io::BufReader,
    path::Path,
};
use wp_slope::{
    anvil::Result,
    export_settings::WorldExportSettings,
    object_stream::{Handle, Stream},
    tile::{LayerId, POPULATE},
    world_export::backup::Backup,
    world_io::{platform::mcem as mcem_engine, script_custom::LayerEdit, Anchor, World2},
};

#[derive(Default)]
pub struct Host {
    worlds: Vec<World2>,
    terrain_biomes: wp_slope::dimension::TerrainBiomes,
    pub(super) inputs: super::inputs::Inputs,
    outputs: project_io::Outputs,
    tile_frames: Vec<Option<(usize, wp_slope::dimension::TileFrame)>>,
    undo_frames: Vec<Option<(usize, wp_slope::world_io::undo::UndoFrame)>>,
    finishes: Vec<Option<super::finish::Finish>>,
    forests: Vec<Option<super::forest::Forest>>,
    mappings: Vec<Option<super::mapping::Observed>>,
    loose: Vec<Option<dimensions::Loose>>,
    detached: tiles::Detached,
    compiled_themes: Vec<Option<(usize, wp_slope::world_io::import_theme::DimensionTheme)>>,
    themes: std::collections::BTreeMap<
        (usize, Anchor),
        wp_slope::world_io::import_theme::DimensionTheme,
    >,
    script_packs: std::collections::HashMap<usize, Vec<std::path::PathBuf>>,
    layers: Vec<super::assets::LayerAsset>,
    models: Vec<super::models::SharedModel>,
    wrapped_models: std::collections::HashMap<usize, usize>,
    combined_snapshots: std::collections::HashMap<(usize, usize), Value>,
    terrains: Vec<Vec<u8>>,
    material_refs: Vec<(usize, Handle)>,
    sample_palette: Option<wp_slope::materials::NamedPalette>,
    samplers:
        std::collections::HashMap<(bool, usize), (i64, wp_slope::mixed_material::MixedMaterial)>,
    bitmaps: Vec<Option<std::sync::Arc<super::bitmap::Bitmap>>>,
    pub(super) height_maps: super::heights::Maps,
    configs: Vec<Vec<u8>>,
    images: Vec<Option<super::canvas::Canvas>>,
    plant_providers: Vec<Option<(wp_slope::plants::PlantPool, wp_slope::random::Random)>>,
    renderers: Vec<Option<super::preview::Renderer>>,
}
fn noise_info(s: &Stream, h: Handle) -> Value {
    if h == Handle::default() {
        return Value::Null;
    }
    json!({"seed":s.number(h,"seed").unwrap_or(0).to_string(),"range":s.number(h,"range").unwrap_or(0),
        "roughness":s.number(h,"roughness").unwrap_or(0),"scale":s.real(h,"scale",1.)})
}
fn material_id(s: &Stream, h: Handle) -> Option<String> {
    let id = s.reference(h, "id");
    let hi = s.number(id, "mostSigBits")?;
    let lo = s.number(id, "leastSigBits")?;
    Some(uuid::Uuid::from_u64_pair(hi as u64, lo as u64).to_string())
}
pub(super) fn material_info(s: &Stream, h: Handle) -> Value {
    let mode = s.text(s.reference(h, "mode")).unwrap_or_else(|| {
        if s.elements(s.reference(h, "rows")).count() == 1 {
            "SIMPLE"
        } else if s.number(h, "noise").unwrap_or(0) != 0 {
            "NOISE"
        } else {
            "BLOBS"
        }
    });
    json!({"uuid":material_id(s,h),"name":s.text(s.reference(h,"name")).unwrap_or(""),
        "biome":s.number(h,"biome").unwrap_or(-1),"colour":s.number(s.reference(h,"colour"),"value"),
        "variation":noise_info(s,s.reference(h,"variation")),
        "mode":mode,"scale":s.real(h,"scale",1.),"repeat":s.number(h,"repeat").unwrap_or(0)!=0,
        "xSlope":s.real(h,"layerXSlope",0.),"ySlope":s.real(h,"layerYSlope",0.)})
}
pub(super) fn cover_info(s: &Stream, h: Handle, material: Value) -> Value {
    let text = |field| s.text(s.reference(h, field));
    let thickness = match s.number(h, "thickness") {
        Some(n) if n != 0 => n,
        _ => 1,
    };
    let shape = text("edgeShape");
    let version = s
        .number(h, "org.pepsoft.worldpainter.layers.CustomLayer#version")
        .unwrap_or(0);
    json!({
        "material":material,
        "colour":s.script_colour(h),
        "palette":if version<2{Some("Custom Layers")}else{text("palette")},
        "paletteIndex":s.number(s.reference(h,"paletteIndex"),"value"),
        "biome":if version<1{-1}else{s.number(h,"biome").unwrap_or(-1)},
        "hide":s.number(h,"hide").unwrap_or(0)!=0,
        "export":s.exports_custom_layer(h),
        "opacity":if version<4{1.}else{s.real(h,"opacity",1.)},
        "legacy":if material.is_null(){s.material_state(s.reference(h,"material")).ok()}else{None},
        "noise":noise_info(s,s.reference(h,"noiseSettings")),
        "exportIndex":s.number(s.reference(h,"index"),"value"),
        "anchor":text("layerAnchor").unwrap_or("BEDROCK"),
        "thickness":thickness,
        "width":shape.and_then(|_|s.number(h,"edgeWidth")).unwrap_or(1),
        "smooth":s.number(h,"smooth").unwrap_or(0)!=0,
        "shape":shape.unwrap_or(if thickness==1 {"SHEER"} else {"ROUNDED"})
    })
}
// Ground cover and underground pockets both store a MixedMaterial, but
// expose different Java methods. Dispatch on the class, including null material.
pub(super) fn custom_layer_info(info: &mut Value, s: &Stream, h: Handle, material: Value) {
    if s.reference(h, "storedIcon") != Handle::default() {
        info["hasIcon"] = json!(true);
    }
    if s.reference(h, "storedPattern") != Handle::default() {
        info["hasPattern"] = json!(true);
    }
    if let Some(settings) = s.scalar_layer_settings(h) {
        info["custom"] = json!(settings);
        if info["custom"]["pockets"].is_object() {
            info["legacy"] = json!(s.material_state(s.reference(h, "material")).ok());
            info["material"] = material;
        }
    } else if s.class_name(h)
        == Some("org.pepsoft.worldpainter.layers.groundcover.GroundCoverLayer")
    {
        info["cover"] = cover_info(s, h, material);
    }
}
fn theme_writes(
    writes: wp_slope::world_io::import_theme::ThemeWrites,
    world: &World2,
    wi: usize,
    assets: &mut Vec<super::assets::LayerAsset>,
    refs: &mut Vec<(usize, Handle)>,
) -> Value {
    use wp_slope::world_io::import_theme::ThemeWrites;
    match writes {
        ThemeWrites::Count(n) => json!(n),
        ThemeWrites::Live {
            terrain,
            simple,
            layers,
        } => {
            let layers: Vec<_> = layers
                .into_iter()
                .map(|(l, n)| (layer_info(world, wi, l, assets, refs), n))
                .collect();
            json!({"terrain":terrain,"simple":simple,"layers":layers})
        }
    }
}
fn layer_info(
    world: &World2,
    wi: usize,
    key: wp_slope::tile::Layer,
    assets: &mut Vec<super::assets::LayerAsset>,
    refs: &mut Vec<(usize, Handle)>,
) -> Value {
    let i = super::assets::LayerAsset::reference(assets, wi, key);
    let h = world.script_layer_handle(key);
    let s = &world.stream;
    let text = |field| s.text(s.reference(h, field));
    let name = match key.id {
        LayerId::Builtin("FloodWithLava") => "Lava",
        LayerId::Builtin("ReadOnly") => "Read Only",
        LayerId::Builtin("NotPresent" | "NotPresentBlock") => "Not Present",
        LayerId::Builtin(id) => id,
        _ => text("name").unwrap_or(""),
    };
    let mut info = json!({
        "name":name, "index":i, "size":super::mapping::size(key),
        "default":key.default, "priority":s.number(h,"priority").unwrap_or(key.script_priority().into()),
        "id":text("id").unwrap_or(name), "description":text("description")
    });
    if s.class_name(h) == Some(wp_slope::world_io::script_objects::CLASS) {
        info["objectLayer"] = json!(s.object_settings(h));
    }
    if s.class_name(h) == Some(wp_slope::plants::CLASS) {
        info["plants"] = json!(s.plant_settings(h));
    }
    if s.class_name(h) == Some(wp_slope::world_io::script_combined::CLASS) {
        info["combined"] = json!(s.combined_settings(h));
    }
    let mixed = s.reference(h, "mixedMaterial");
    let material = if mixed != Handle::default() {
        let mut material = material_info(s, mixed);
        let reference = refs
            .iter()
            .position(|&v| v == (wi, mixed))
            .unwrap_or_else(|| {
                refs.push((wi, mixed));
                refs.len() - 1
            });
        material["reference"] = json!(reference);
        material
    } else {
        Value::Null
    };
    custom_layer_info(&mut info, s, h, material);

    info
}
fn index(v: &Value) -> Result<usize> {
    Ok(v.as_u64().ok_or("invalid scripting handle")?.try_into()?)
}
fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| "string argument required".into())
}
pub(super) fn reader(file: &str) -> Result<BufReader<File>> {
    Ok(BufReader::new(
        File::open(file).map_err(|e| format!("{file}: {e}"))?,
    ))
}
impl Host {
    fn bind_layer(&mut self, wi: usize, layer: usize) -> Result<wp_slope::tile::Layer> {
        super::assets::LayerAsset::bind(&mut self.layers, layer, wi, &mut self.worlds)
    }
    fn material_bytes(&self, value: &Value) -> Result<Vec<u8>> {
        if let Some(reference) = value.get("reference").filter(|v| !v.is_null()) {
            let &(wi, h) = self
                .material_refs
                .get(index(reference)?)
                .ok_or("unknown material reference")?;
            return self.worlds[wi].stream.encode_mixed(h);
        }
        self.terrains
            .get(index(&value["index"])?)
            .cloned()
            .ok_or_else(|| "unknown terrain".into())
    }
    /// Take the cursor out of the arena before invoking JavaScript. Nested
    /// mappings may reuse its slot. Neither the filter nor listeners may run
    /// with a live RefCell borrow, including on the exception path.
    pub(super) fn run_filter_mapping(
        host: &RefCell<Self>,
        slot: usize,
        filter: rquickjs::Function<'_>,
        notify: rquickjs::Function<'_>,
        sampler: Option<rquickjs::Function<'_>>,
    ) -> rquickjs::Result<()> {
        let fail = |msg: &str| rquickjs::Exception::throw_message(filter.ctx(), msg);
        let cursor = host
            .borrow_mut()
            .mappings
            .get_mut(slot)
            .and_then(Option::take);
        let mut cursor = cursor.ok_or_else(|| fail("closed mapping"))?;
        let world = cursor.plan.request.world;
        let anchor = super::mapping::anchor(cursor.plan.request.dimension)
            .map_err(|e| fail(&e.to_string()))?;
        while let Some((x, y, value)) = if let Some(reader) = &sampler {
            cursor.next_scripted(reader)?
        } else {
            cursor.next_callback().map_err(|e| fail(&e.to_string()))?
        } {
            let strength: f32 = filter.call((x, y))?;
            if strength == 0. {
                continue;
            }
            let result = {
                let mut state = host.borrow_mut();
                let d = state
                    .worlds
                    .get_mut(world)
                    .and_then(|w| w.dimensions.get_mut(&anchor));
                d.map(|d| {
                    cursor
                        .plan
                        .filtered_write(&mut d.dimension, x, y, value, strength)
                })
            };
            let changed = result
                .ok_or_else(|| fail("missing dimension"))?
                .map_err(|e| fail(&e.to_string()))?;
            if let Some(changed) = changed {
                notify.call::<_, ()>((x >> 7, y >> 7, changed))?;
            }
        }
        Ok(())
    }

    pub fn set_water(
        &mut self,
        world: usize,
        anchor: &Anchor,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<bool> {
        let project = self
            .worlds
            .get_mut(world)
            .and_then(|w| w.dimensions.get_mut(anchor))
            .ok_or("missing dimension")?;
        if let Some((tile, u, v)) = project.dimension.at_mut(x, y) {
            tile.set_water_level(u, v, z);
            return Ok(true);
        }
        Ok(false)
    }
    pub fn rgb_target(
        &mut self,
        canvas: bool,
        index: usize,
    ) -> Result<super::bitmap::rgb::Target<'_>> {
        use super::bitmap::rgb::Target;
        if canvas {
            Ok(Target::Canvas(
                self.images
                    .get_mut(index)
                    .and_then(Option::as_mut)
                    .ok_or("missing image")?,
            ))
        } else {
            Ok(Target::Bitmap(
                self.bitmaps
                    .get_mut(index)
                    .and_then(Option::as_mut)
                    .ok_or("missing bitmap")?,
            ))
        }
    }
    pub fn transfer_samples(
        &mut self,
        index: usize,
        rect: [usize; 4],
        band: Option<usize>,
        values: rquickjs::Value<'_>,
        write: bool,
    ) -> Result<()> {
        let image = self
            .bitmaps
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or("missing bitmap")?;
        super::bitmap::transfer(image, rect, band, values, write)
    }
    pub fn release(&mut self, id: usize, kind: u8) {
        if kind == 11 {
            self.outputs.close(id);
            return;
        }
        if kind == 10 {
            self.inputs.close(id);
            return;
        }
        if kind == 9 {
            if let Some(frame) = self.tile_frames.get_mut(id) {
                *frame = None;
            }
            return;
        }
        if kind == 8 {
            if let Some(snapshot) = self.loose.get_mut(id) {
                *snapshot = None;
            }
            return;
        }
        if kind == 7 {
            if let Some(frame) = self.undo_frames.get_mut(id) {
                *frame = None;
            }
            return;
        }
        if kind == 6 {
            self.detached.release(id);
            return;
        }
        if kind == 5 {
            if let Some(slot) = self.compiled_themes.get_mut(id) {
                *slot = None;
            }
            return;
        }
        if kind == 4 {
            self.height_maps.release(id);
            return;
        }
        if kind == 3 {
            if let Some(slot) = self.plant_providers.get_mut(id) {
                *slot = None;
            }
            return;
        }
        if kind == 1 {
            if let Some(image) = self.images.get_mut(id) {
                *image = None;
            }
            return;
        }
        if kind == 2 {
            if let Some(renderer) = self.renderers.get_mut(id) {
                *renderer = None;
            }
            return;
        }
        if let Some(slot) = self.bitmaps.get_mut(id) {
            *slot = None;
        }
    }
    pub fn invoke(&mut self, request: &str) -> Result<Value> {
        let a: Value = serde_json::from_str(request)?;
        let (owner, route) = match a[0].as_str() {
            Some("dimension" | "applyCombined" | "applyCompiledTheme") => (&a[1], &a[2]),
            Some("newRenderer") => (&a[1][0], &a[1][1]),
            Some("renderTile") => (&a[7][0], &a[7][1]),
            _ => return self.dispatch(a),
        };
        if route.get("loose").is_some() {
            let slot = self.loose_slot(owner, route)?;
            return self.invoke_loose(a, slot);
        }
        self.dispatch(a)
    }

    pub(super) fn edit_model(
        &mut self,
        id: usize,
        edit: wp_slope::world_io::script_objects::Edit,
    ) -> Result<()> {
        self.models
            .get(id)
            .ok_or("unknown model")?
            .borrow_mut()
            .edit_child(&mut self.worlds, 0, &edit)?;
        for &parent in self.wrapped_models.keys() {
            let mut child = parent;
            let mut depth = 0;
            while let Some(next) = self.wrapped_models.get(&child) {
                child = *next;
                depth += 1;
                if child == id {
                    self.models[parent]
                        .borrow_mut()
                        .edit_child(&mut self.worlds, depth, &edit)?;
                    break;
                }
            }
        }
        Ok(())
    }
    pub(super) fn add_model(&mut self, (m, info): super::models::Loaded) -> Value {
        self.models.push(std::rc::Rc::new(RefCell::new(m)));
        json!([self.models.len() - 1, info])
    }
    fn dispatch(&mut self, a: Value) -> Result<Value> {
        let op = string(&a[0])?;
        match op {
            "finishClose" => {
                self.finishes
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown finish")?
                    .take();
                Ok(Value::Null)
            }
            "finishNext" => {
                let finish = self
                    .finishes
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("unknown finish")?;
                Ok(json!(finish.next()?))
            }
            "forestClose" => {
                self.forests
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown forest")?
                    .take();
                Ok(Value::Null)
            }
            "forestObjects" => {
                let mut objects = Vec::new();
                for obj in super::forest::objects() {
                    objects.push(self.add_model(
                        wp_slope::world_io::script_objects::ScriptModel::generic(obj, None, false)?,
                    ));
                }
                Ok(Value::Array(objects))
            }
            "newWorld" | "newDimension" | "attachDimension" | "removeDimension" => {
                self.dimension_registry(&a)
            }
            "materialColour" => {
                let name = string(&a[1])?;
                let colour = include_str!("preview.tsv")
                    .lines()
                    .filter_map(|l| l.split_once('\t'))
                    .find(|(k, _)| *k == name)
                    .and_then(|(_, c)| u32::from_str_radix(c, 16).ok())
                    .unwrap_or(0xff00ff);
                Ok(json!(colour))
            }
            "worldDataPacks" => Ok(json!(self
                .worlds
                .get(index(&a[1])?)
                .ok_or("missing world")?
                .script_data_packs()?)),
            "setWorldDataPacks" => {
                let id = index(&a[1])?;
                let files: Option<Vec<(String, bool)>> = serde_json::from_value(a[2].clone())?;
                let allowed = files
                    .iter()
                    .flatten()
                    .filter(|(_, explicit)| *explicit)
                    .map(|(path, _)| path.into())
                    .collect();
                self.worlds
                    .get_mut(id)
                    .ok_or("missing world")?
                    .set_script_data_packs(
                        files.map(|items| items.into_iter().map(|(path, _)| path).collect()),
                    )?;
                self.script_packs.insert(id, allowed);
                Ok(Value::Null)
            }
            "worldExportSettings" => self
                .worlds
                .get(index(&a[1])?)
                .ok_or("missing world")?
                .script_export_settings(),
            "setWorldExportSettings" => {
                self.worlds
                    .get_mut(index(&a[1])?)
                    .ok_or("missing world")?
                    .set_script_export_settings(&a[2])?;
                Ok(Value::Null)
            }
            "worldAttribute" => self
                .worlds
                .get_mut(index(&a[1])?)
                .ok_or("missing world")?
                .script_attribute(None, string(&a[2])?, &a[3]),
            "worldProperties" => Ok(self
                .worlds
                .get(index(&a[1])?)
                .ok_or("missing world")?
                .script_properties()),
            "worldSet" => {
                self.worlds
                    .get_mut(index(&a[1])?)
                    .ok_or("missing world")?
                    .set_script_property(string(&a[2])?, &a[3])?;
                Ok(Value::Null)
            }
            "surfaceObject" => {
                use wp_slope::materials::{NamedPalette, SurfaceObject};
                let seed: i64 = string(&a[1])?.parse()?;
                let (ordinal, x, y, depth, named): (u8, i32, i32, i32, bool) =
                    serde_json::from_value(a[2].clone())?;
                let palette = self
                    .sample_palette
                    .get_or_insert_with(|| NamedPalette::new(seed));
                Ok(
                    match palette.select_surface(
                        wp_slope::terrain::Terrain(ordinal),
                        seed,
                        x,
                        y,
                        depth,
                        named,
                    ) {
                        Some(SurfaceObject::Plant(name, growth)) => {
                            let i = wp_slope::plants::RealisedPlant::catalog_index(name)
                                .ok_or("unknown surface plant")?;
                            json!([i, growth])
                        }
                        Some(SurfaceObject::Snow) => json!("Snow"),
                        Some(SurfaceObject::Fire) => json!("Fire"),
                        None => Value::Null,
                    },
                )
            }
            "sampleTerrain" => {
                use wp_slope::chunk_factory::{Sample, TerrainPalette};
                let seed: i64 = string(&a[1])?.parse()?;
                let (ordinal, x, y, z, surface): (u8, i32, i32, f64, i32) =
                    serde_json::from_value(a[2].clone())?;
                let palette = self
                    .sample_palette
                    .get_or_insert_with(|| wp_slope::materials::NamedPalette::new(seed));
                let terrain = wp_slope::terrain::Terrain(ordinal);
                // The binding dispatches custom terrain separately and rounds
                // the float overload to int for every built-in except MESA.
                let material = if terrain == wp_slope::terrain::Terrain::MESA {
                    palette.material_at_seed(seed, Sample { terrain, x, y, z: z as f32, surface })?
                } else {
                    palette.material_at_integer(seed, terrain, x, y, z as i32, surface)?
                };
                Ok(json!(palette.state(material)))
            }
            "setCustomBiome" => {
                self.terrain_biomes
                    .set_custom(index(&a[1])?, serde_json::from_value(a[2].clone())?)?;
                Ok(Value::Null)
            }
            "mixedMaterials" => {
                let wi = index(&a[1])?;
                let world = self.worlds.get(wi).ok_or("missing world")?;
                let s = &world.stream;
                let mut slots = vec![Value::Null; 96];
                for (i, h) in s
                    .elements(s.reference(world.source, "mixedMaterials"))
                    .take(96)
                    .enumerate()
                {
                    if h == Handle::default() {
                        continue;
                    }
                    slots[i] = material_info(s, h);
                    slots[i]["reference"] = json!(self.material_refs.len());
                    self.material_refs.push((wi, h));
                }
                Ok(Value::Array(slots))
            }
            "materialRows" | "sampleMaterial" | "materialId" => {
                let id = if a[1].is_null() {
                    (false, index(&a[2])?)
                } else {
                    (true, index(&a[1])?)
                };
                let sample = if op == "sampleMaterial" {
                    let seed: i64 = string(&a[3])?.parse()?;
                    let (x, y, z): (i32, i32, f32) = serde_json::from_value(a[4].clone())?;
                    if let Some((previous, mix)) = self.samplers.get_mut(&id) {
                        if *previous == seed {
                            let material = mix.sample(x, y, z);
                            return Ok(json!(self
                                .sample_palette
                                .as_ref()
                                .ok_or("missing material palette")?
                                .state(material)));
                        }
                    }
                    Some((seed, x, y, z))
                } else {
                    None
                };
                let file;
                let (s, h) = if a[1].is_null() {
                    let data = self.terrains.get(index(&a[2])?).ok_or("unknown terrain")?;
                    file = Stream::read_one(flate2::read::GzDecoder::new(data.as_slice()))?;
                    (&file, *file.roots.first().ok_or("empty terrain")?)
                } else {
                    let &(wi, h) = self
                        .material_refs
                        .get(index(&a[1])?)
                        .ok_or("unknown material")?;
                    (&self.worlds[wi].stream, h)
                };
                if op == "materialId" {
                    return Ok(json!(material_id(s, h)));
                }
                if let Some((seed, x, y, z)) = sample {
                    let palette = self
                        .sample_palette
                        .get_or_insert_with(|| wp_slope::materials::NamedPalette::new(seed));
                    let mut mix =
                        wp_slope::mixed_material::MixedMaterial::load(s, h, seed, palette)?;
                    let material = mix.sample(x, y, z);
                    self.samplers.insert(id, (seed, mix));
                    return Ok(json!(palette.state(material)));
                }
                let mut rows = Vec::new();
                for row in s.elements(s.reference(h, "rows")) {
                    let state = s.material_state(s.reference(row, "material"))?;
                    rows.push(json!({"state":state,"occurrence":s.number(row,"occurrence").unwrap_or(0),"scale":s.real(row,"scale",1.)}));
                }
                Ok(Value::Array(rows))
            }
            "installReference" => {
                let target = index(&a[1])?;
                let (source, h) = if a[2].is_null() {
                    (target, Handle::default())
                } else {
                    *self
                        .material_refs
                        .get(index(&a[2])?)
                        .ok_or("unknown material reference")?
                };
                let slot = serde_json::from_value(a[3].clone())?;
                let terrain = if source == target {
                    self.worlds
                        .get_mut(target)
                        .ok_or("missing world")?
                        .install_project_material(None, h, slot)?
                } else {
                    let [origin, dest] = self
                        .worlds
                        .get_disjoint_mut([source, target])
                        .map_err(|_| "missing material world")?;
                    dest.install_project_material(Some(origin), h, slot)?
                };
                Ok(json!(terrain))
            }
            "newImage" => {
                let image = super::canvas::Canvas::new(index(&a[1])?, index(&a[2])?)?;
                self.images.push(Some(image));
                Ok(json!(self.images.len() - 1))
            }
            "imagePixel" | "writePng" => {
                let image = self
                    .images
                    .get(index(&a[1])?)
                    .and_then(Option::as_ref)
                    .ok_or("missing image")?;
                if op == "imagePixel" {
                    return Ok(json!(image.pixel(index(&a[2])?, index(&a[3])?)?));
                }
                image.write(string(&a[2])?)?;
                Ok(json!(true))
            }
            "syncDraw" => {
                let image = self
                    .bitmaps
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing bitmap")?;
                let canvas = self
                    .images
                    .get_mut(index(&a[2])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing image")?;
                std::sync::Arc::make_mut(image)
                    .sync_draw(canvas, serde::Deserialize::deserialize(&a[3])?)?;
                Ok(Value::Null)
            }
            "imageDraw" => {
                let id = index(&a[1])?;
                let original;
                let (image, source) = if a[2].is_null() {
                    (
                        self.images
                            .get_mut(id)
                            .and_then(Option::as_mut)
                            .ok_or("missing image")?,
                        None,
                    )
                } else if id == index(&a[2])? {
                    let image = self
                        .images
                        .get_mut(id)
                        .and_then(Option::as_mut)
                        .ok_or("missing image")?;
                    original = image.clone();
                    (image, Some(&original))
                } else {
                    let [image, source] = self
                        .images
                        .get_disjoint_mut([id, index(&a[2])?])
                        .map_err(|_| "invalid or overlapping image handles")?;
                    (
                        image.as_mut().ok_or("missing image")?,
                        Some(source.as_ref().ok_or("missing source image")?),
                    )
                };
                image.draw(
                    source,
                    serde_json::from_value(a[3].clone())?,
                    serde_json::from_value(a[4].clone())?,
                    a[5].as_str().unwrap_or("nearest"),
                );
                Ok(Value::Null)
            }
            "cloneImage" => {
                let image = self
                    .images
                    .get(index(&a[1])?)
                    .and_then(Option::as_ref)
                    .ok_or("missing image")?
                    .clone();
                self.images.push(Some(image));
                Ok(json!(self.images.len() - 1))
            }
            "layerPattern" | "layerIcon" => {
                let asset = self.layers.get(index(&a[1])?).ok_or("unknown layer")?;
                let Some(image) = asset.stored_image(
                    &self.worlds,
                    if op == "layerIcon" {
                        "storedIcon"
                    } else {
                        "storedPattern"
                    },
                )?
                else {
                    return Ok(Value::Null);
                };
                self.images
                    .push(Some(super::canvas::Canvas::from_rgba(&image)?));
                Ok(json!([
                    image.width(),
                    image.height(),
                    self.images.len() - 1
                ]))
            }
            "setLayerPattern" | "storedIcon" => {
                let bytes = if a[2].is_null() {
                    None
                } else {
                    let mut bytes = Vec::new();
                    self.images
                        .get(index(&a[2])?)
                        .and_then(Option::as_ref)
                        .ok_or("missing layer pattern")?
                        .encode_png(&mut bytes)?;
                    Some(bytes)
                };
                self.layers
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown layer")?
                    .set(
                        &mut self.worlds,
                        op,
                        if op == "storedIcon" {
                            LayerEdit::Icon(bytes)
                        } else {
                            LayerEdit::Pattern(bytes)
                        },
                    )?;
                Ok(Value::Null)
            }
            "bitmapSetPixel" => {
                let image = self
                    .bitmaps
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing bitmap")?;
                let (x, y, c): (usize, usize, i32) = serde_json::from_value(a[2].clone())?;
                std::sync::Arc::make_mut(image).set_colour(x, y, c)?;
                Ok(Value::Null)
            }
            "imageSetPixel" => {
                let image = self
                    .images
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing image")?;
                let (x, y, c): (i32, i32, i32) = serde_json::from_value(a[2].clone())?;
                let [alpha, r, g, b] = c.to_be_bytes();
                image.put(x, y, [r, g, b, alpha]);
                Ok(Value::Null)
            }
            "newRenderer" => {
                let (id, dim) = serde_json::from_value(a[1].clone())?;
                let world = self.worlds.get(id).ok_or("missing world")?;
                let mut renderer = super::preview::Renderer::new(id, dim, world)?;
                renderer.update_biomes(serde_json::from_value(a[2].clone())?, &self.images)?;
                for (i, m) in a[3]
                    .as_array()
                    .ok_or("missing terrain registry")?
                    .iter()
                    .enumerate()
                {
                    renderer.register(i, m, &self.worlds, &self.terrains, &self.material_refs)?;
                }
                self.renderers.push(Some(renderer));
                Ok(json!(self.renderers.len() - 1))
            }
            "renderTile" => {
                let renderer = self
                    .renderers
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing renderer")?;
                let world = &self.worlds[renderer.world];
                if a[6].as_bool() == Some(true) || renderer.layer_count != world.layers.len() {
                    renderer.refresh_layers(world)?;
                }
                if !a[5].is_null() {
                    renderer.update_biomes(serde_json::from_value(a[5].clone())?, &self.images)?;
                }
                let image = self
                    .images
                    .get_mut(index(&a[2])?)
                    .and_then(Option::as_mut)
                    .ok_or("missing image")?;
                renderer.render(
                    &self.worlds[renderer.world],
                    image,
                    serde_json::from_value(a[3].clone())?,
                    serde_json::from_value(a[4].clone())?,
                )?;
                Ok(Value::Null)
            }
            "biomeId" => {
                let world = if a[1].is_null() {
                    None
                } else {
                    Some(self.worlds.get(index(&a[1])?).ok_or("unknown world")?)
                };
                Ok(json!(super::dimension::biome(
                    a[2].as_str().ok_or("name not set")?,
                    world
                )?))
            }
            "terrainPalette" => Ok(json!(wp_slope::terrain::Terrain::SCRIPT_VALUES
                .iter()
                .map(|t| t.0)
                .collect::<Vec<_>>())),
            "materialCatalog" => Ok(json!(include_str!("materials.tsv"))),
            "terrainCatalog" => {
                let catalog = include_str!("terrain.tsv");
                let layers: Vec<_> = catalog.lines().enumerate()
                    .map(|(i, _)| wp_slope::terrain::Terrain(i as u8).fixed_layers())
                    .collect();
                Ok(json!([catalog, layers]))
            }
            "listFiles" => {
                let Ok(files) = fs::read_dir(string(&a[1])?) else {
                    return Ok(Value::Null);
                };
                let names = files
                    .map(|entry| entry.map(|e| e.path().to_string_lossy().into_owned()))
                    .collect::<std::io::Result<Vec<_>>>()?;
                Ok(json!(names))
            }
            "openOutput" => Ok(json!(self.outputs.open(
                string(&a[1])?,
                a[2].as_array().ok_or("missing output options")?
            )?)),
            "closeOutput" => {
                self.outputs.close(index(&a[1])?);
                Ok(Value::Null)
            }
            "loadProjectInput" => {
                let world = project_io::Project::read(self.inputs.reader(index(&a[1])?)?);
                Ok(self.add_project(world))
            }
            "openInput" => Ok(json!(self.inputs.open(string(&a[1])?)?)),
            "input" => self.inputs.command(index(&a[1])?, string(&a[2])?, &a[3]),
            "modelCompound" => {
                let model = wp_slope::world_io::script_objects::ScriptModel::from_compound(
                    string(&a[1])?,
                    string(&a[2])?,
                    a[3].clone(),
                )?;
                Ok(self.add_model(model))
            }
            "loadInput" => {
                let loaded = super::models::decode(
                    self.inputs.reader(index(&a[1])?)?,
                    None,
                    string(&a[2])?,
                    string(&a[3])?,
                )?;
                Ok(self.add_model(loaded))
            }
            "loadModel" | "genericModel" => {
                let (m, info) = if op == "loadModel" {
                    super::models::load(string(&a[1])?, a[2].as_str(), a[3].as_str())?
                } else {
                    super::models::generic(
                        string(&a[1])?,
                        serde_json::from_value(a[2].clone())?,
                        serde_json::from_value(a[3].clone())?,
                        a[4].as_array().ok_or("missing material data")?,
                        a[5] == true,
                    )?
                };
                Ok(self.add_model((m, info)))
            }
            "materialDetails" | "horizontalScheme" | "invertMaterial" => {
                let material: wp_slope::world_io::scripted::Material =
                    serde_json::from_value(a[1].clone())?;
                let palette = self
                    .sample_palette
                    .get_or_insert_with(|| wp_slope::materials::NamedPalette::new(0));
                if op == "materialDetails" {
                    material.details(palette)
                } else if op == "horizontalScheme" {
                    Ok(json!(material.horizontal_scheme(palette)?))
                } else {
                    Ok(json!(material.inversion_target(
                        palette,
                        a[2].as_str().ok_or("missing platform")?
                    )?))
                }
            }
            "orientMaterial" => {
                let spec: wp_slope::world_io::script_objects::Wrapper =
                    serde_json::from_value(a[1].clone())?;
                let palette = self
                    .sample_palette
                    .get_or_insert_with(|| wp_slope::materials::NamedPalette::new(0));
                Ok(json!(
                    spec.orient(palette, serde_json::from_value(a[2].clone())?)?
                ))
            }
            "wrapModel" | "childModel" => {
                let id = index(&a[1])?;
                let wrapping = op == "wrapModel";
                let mut model =
                    if let Some(&child) = self.wrapped_models.get(&id).filter(|_| !wrapping) {
                        return Ok(json!([child, self.models[child].borrow_mut().info()?]));
                    } else {
                        let mut source = self.models.get(id).ok_or("unknown model")?.borrow_mut();
                        if wrapping {
                            source.wrap(serde_json::from_value(a[2].clone())?)?
                        } else {
                            source.child()?
                        }
                    };
                let info = model.info()?;
                let next = self.models.len();
                self.models.push(std::rc::Rc::new(RefCell::new(model)));
                if wrapping {
                    self.wrapped_models.insert(next, id);
                } else {
                    self.wrapped_models.insert(id, next);
                }
                Ok(json!([next, info]))
            }
            "editModel" => {
                self.edit_model(index(&a[1])?, serde_json::from_value(a[2].clone())?)?;
                Ok(Value::Null)
            }
            "modelEntities"
            | "schemPalette"
            | "sparseModelPositions"
            | "cloneModel"
            | "modelMaterial"
            | "guessModelOffset"
            | "guessModelConnections" => {
                let mut m = self
                    .models
                    .get(index(&a[1])?)
                    .ok_or("unknown model")?
                    .borrow_mut();
                match op {
                    "modelEntities" => Ok(json!(m.entities(a[2] == true)?)),
                    "schemPalette" => Ok(json!(m.schem_palette()?)),
                    "sparseModelPositions" => Ok(json!(m.sparse_positions()?)),
                    "guessModelConnections" => Ok(json!(m.guess_connections()?)),
                    "guessModelOffset" => Ok(json!(m.guestimate_offset()?)),
                    "cloneModel" => {
                        let duplicate = m.duplicate()?;
                        drop(m);
                        if let Some(child) = self.wrapped_models.get(&index(&a[1])?).copied() {
                            self.wrapped_models.insert(self.models.len(), child);
                        }
                        self.models.push(std::rc::Rc::new(RefCell::new(duplicate)));
                        Ok(json!(self.models.len() - 1))
                    }
                    _ => Ok(json!(m.material(
                        serde_json::from_value(a[2].clone())?,
                        a[3].as_bool() == Some(true)
                    )?)),
                }
            }
            "objectMembers" => {
                let wi = index(&a[1])?;
                let layer = self.layers.get(index(&a[2])?).ok_or("unknown layer")?;
                // A provider can be shared by several worlds. Saving one
                // must not install an unrelated object layer in it.
                if let Some(key) = layer.bound_layer(wi) {
                    let world = self.worlds.get_mut(wi).ok_or("unknown world")?;
                    let indices: Vec<Option<usize>> = serde_json::from_value(a[3].clone())?;
                    let mut members = Vec::with_capacity(indices.len());
                    for i in indices {
                        members.push(match i {
                            Some(i) => self.models.get(i).ok_or("unknown tube member")?
                                .borrow_mut().bind(wi, world)?,
                            None => Handle::default(),
                        });
                    }
                    world.update_object_members(key, members)?;
                }
                Ok(Value::Null)
            }
            "objectProvider" => self
                .layers
                .get_mut(index(&a[1])?)
                .ok_or("unknown layer")?
                .provider(&mut self.worlds)?
                .describe(&mut self.models),
            "objectLayer" => {
                let config = serde_json::from_value(a[2].clone())?;
                let tube = if a[3].is_null() {
                    None
                } else {
                    let indices: Vec<usize> = serde_json::from_value(a[4].clone())?;
                    let models = indices
                        .into_iter()
                        .map(|i| {
                            self.models
                                .get(i)
                                .cloned()
                                .ok_or_else(|| "unknown tube member".into())
                        })
                        .collect::<Result<Vec<_>>>()?;
                    Some(super::models::Tube {
                        frequencies: serde_json::from_value(a[5].clone())?,
                        name: string(&a[3])?.to_owned(),
                        models,
                    })
                };
                if a[1].is_null() {
                    self.layers.push(super::assets::LayerAsset::objects(
                        config,
                        tube.ok_or("missing object provider")?,
                    ));
                    Ok(json!(self.layers.len() - 1))
                } else {
                    let i = index(&a[1])?;
                    self.layers
                        .get_mut(i)
                        .ok_or("unknown object layer")?
                        .update_objects(&mut self.worlds, config, tube)?;
                    Ok(json!(i))
                }
            }
            "plantCatalog" => Ok(json!(include_str!("plants.tsv"))),
            "randomUUID" => Ok(json!(uuid::Uuid::new_v4().to_string())),
            "newLayerId" => Ok(json!(wp_slope::world_io::scripted::custom_layer_id(string(&a[1])?))),
            "plantProvider" => {
                let settings: Vec<Option<wp_slope::world_io::scripted::PlantSettings>> =
                    serde_json::from_value(a[1].clone())?;
                let provider = (
                    wp_slope::plants::PlantPool::new(&settings)?,
                    wp_slope::random::Random::unseeded(),
                );
                self.plant_providers.push(Some(provider));
                Ok(json!(self.plant_providers.len() - 1))
            }
            "pickPlant" | "seedPlant" => {
                let (pool, rng) = self
                    .plant_providers
                    .get_mut(index(&a[1])?)
                    .and_then(Option::as_mut)
                    .ok_or("unknown plant provider")?;
                if op == "seedPlant" {
                    *rng = wp_slope::random::Random::new(string(&a[2])?.parse()?);
                    Ok(Value::Null)
                } else {
                    Ok(json!(pool.pick(rng)?))
                }
            }
            "plantLayer" => {
                let config = serde_json::from_value(a[2].clone())?;
                let i = if a[1].is_null() {
                    self.layers.push(super::assets::LayerAsset::plants(config));
                    self.layers.len() - 1
                } else {
                    let i = index(&a[1])?;
                    self.layers
                        .get_mut(i)
                        .ok_or("unknown plant layer")?
                        .update_plants(&mut self.worlds, config)?;
                    i
                };
                Ok(json!(i))
            }
            "platformCatalog" => Ok(json!(wp_slope::world_io::platform::CATALOG)),
            "resourceDefaults" => World2::resource_defaults(
                &serde_json::from_value(a[1].clone())?,
                serde_json::from_value(a[2].clone())?,
                serde_json::from_value(a[3].clone())?,
                string(&a[4])?,
            ),
            "treeDefaults" => World2::tree_defaults(string(&a[1])?),
            "getLayer" => {
                let (layer, mut result) = super::assets::LayerAsset::load(
                    &mut self.terrains,
                    a[1].as_str(),
                    a[2].as_str(),
                )?;
                if let Some(key) = layer.builtin_key() {
                    result["default"] = json!(key.default);
                    result["priority"] = json!(key.script_priority());
                    if key == wp_slope::tile::BIOME {
                        result["name"] = json!("Biome");
                    }
                    if let Some(i) = self
                        .layers
                        .iter()
                        .position(|v| v.builtin_key() == Some(key))
                    {
                        result["index"] = json!(i);
                        return Ok(result);
                    }
                }
                result["index"] = json!(self.layers.len());
                self.layers.push(layer);
                Ok(result)
            }
            "legacyMaterial" => Ok(json!(wp_slope::materials::legacy_state(
                serde_json::from_value(a[1].clone())?,
                serde_json::from_value(a[2].clone())?
            ))),
            "mixedMaterial" => {
                let mix: wp_slope::world_io::script_material::Mix =
                    serde_json::from_value(a[1].clone())?;
                self.terrains.push(mix.encode()?);
                Ok(json!(self.terrains.len() - 1))
            }
            "newCustom" | "newCombined" => {
                let name = string(&a[1])?;
                let id = format!(
                    "{name}.{:x}",
                    wp_slope::random::Random::unseeded().next_long()
                );
                self.layers.push(if op == "newCustom" {
                    super::assets::LayerAsset::new_custom(
                        serde_json::from_value(a[2].clone())?,
                        id.clone(),
                        name.into(),
                    )
                } else {
                    super::assets::LayerAsset::new_combined(id.clone(), name.into())
                });
                Ok(json!({"index":self.layers.len()-1,"id":id}))
            }
            "tunnelFloorMask" => {
                let wi = index(&a[1])?;
                let layer = self.bind_layer(wi, index(&a[4])?)?;
                let world = self.worlds.get_mut(wi).ok_or("unknown world")?;
                let source: Anchor = serde_json::from_value(a[2].clone())?;
                let floor: Anchor = serde_json::from_value(a[3].clone())?;
                let (x, y) = serde_json::from_value(a[5].clone())?;
                let mask = world
                    .dimensions
                    .get(&source)
                    .and_then(|p| p.dimension.tile(x, y))
                    .ok_or("missing source tile")?
                    .floor_mask(layer);
                let tile = world
                    .dimensions
                    .get_mut(&floor)
                    .ok_or("missing floor dimension")?
                    .dimension
                    .ensure_tile(x, y);
                Ok(json!(tile.update_floor_mask(mask)))
            }
            "combinedMembers" => self.combined_members(index(&a[1])?),
            "syncCombined" => self.sync_combined(index(&a[1])?, &a[2], &a[3]),
            "applyCombined" => {
                let wi = index(&a[1])?;
                let key = self.bind_layer(wi, index(&a[3])?)?;
                let w = self.worlds.get_mut(wi).ok_or("unknown world")?;
                let detached = a[2]
                    .get("detached")
                    .map(|id| self.detached.get(index(id)?, wi))
                    .transpose()?;
                let changes = w.script_apply_combined(
                    &serde_json::from_value(a[2].clone())?,
                    key,
                    serde_json::from_value(a[4].clone())?,
                    detached,
                )?;
                let added: Vec<_> = changes
                    .added
                    .into_iter()
                    .map(|l| layer_info(w, wi, l, &mut self.layers, &mut self.material_refs))
                    .collect();
                Ok(
                    json!({"added":added,"terrain":changes.terrain_tiles,"biome":changes.biome_tiles,
                    "layers":changes.layer_tiles,"failure":changes.failure}),
                )
            }
            "newCover" => {
                let data = self.material_bytes(&a[2])?;
                let name = string(&a[1])?;
                let id = format!(
                    "{name}.{:x}",
                    wp_slope::random::Random::unseeded().next_long()
                );
                let layer = super::assets::LayerAsset::cover(
                    id.clone(),
                    name.into(),
                    string(&a[2]["name"])?.into(),
                    serde_json::from_value(a[3].clone())?,
                    data,
                );
                self.layers.push(layer);
                Ok(json!({"index":self.layers.len()-1,"id":id}))
            }
            "customSettings" | "pocketMaterial" => {
                let edit = if op == "customSettings" {
                    LayerEdit::Settings(serde_json::from_value(a[2].clone())?)
                } else {
                    LayerEdit::PocketMaterial(if a[2].is_null() {
                        None
                    } else {
                        Some(self.material_bytes(&a[2])?)
                    })
                };
                self.layers
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown layer")?
                    .set(&mut self.worlds, op, edit)?;
                Ok(Value::Null)
            }
            "layerProperty" => {
                let key = string(&a[2])?;
                let value = &a[3];
                let mut edit = wp_slope::world_io::script_material::CoverChanges::default();
                match key {
                    "colour" => edit.colour = Some(serde_json::from_value(value.clone())?),
                    "opacity" => edit.opacity = Some(serde_json::from_value(value.clone())?),
                    "biome" => edit.biome = Some(serde_json::from_value(value.clone())?),
                    "palette" => edit.palette = Some(serde_json::from_value(value.clone())?),
                    "paletteIndex" => {
                        edit.palette_index = Some(serde_json::from_value(value.clone())?)
                    }
                    "hide" => edit.hide = Some(serde_json::from_value(value.clone())?),
                    "export" => edit.export = Some(serde_json::from_value(value.clone())?),
                    "material" => edit.material = Some(self.material_bytes(value)?),
                    "noise" => edit.noise = Some(serde_json::from_value(value.clone())?),
                    "smooth" => edit.smooth = Some(serde_json::from_value(value.clone())?),
                    "anchor" => edit.anchor = Some(string(value)?.into()),
                    "shape" => edit.shape = Some(string(value)?.into()),
                    "name" => edit.name = Some(string(value)?.into()),
                    "thickness" => edit.thickness = Some(serde_json::from_value(value.clone())?),
                    "edgeWidth" => edit.width = Some(serde_json::from_value(value.clone())?),
                    "exportIndex" => edit.index = Some(serde_json::from_value(value.clone())?),
                    _ => return Err("invalid layer property".into()),
                }
                self.layers
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown layer")?
                    .set(&mut self.worlds, key, LayerEdit::Cover(edit))?;
                Ok(Value::Null)
            }
            "getTerrain" => {
                let file = string(&a[1])?;
                let bytes = fs::read(file).map_err(|e| format!("{file}: {e}"))?;
                let s = Stream::read_one(flate2::read::GzDecoder::new(bytes.as_slice()))?;
                let &h = s.roots.first().ok_or("empty terrain file")?;
                if s.class_name(h) != Some("org.pepsoft.worldpainter.MixedMaterial") {
                    return Err("invalid terrain file".into());
                }
                let mut result = material_info(&s, h);
                result["index"] = json!(self.terrains.len());
                self.terrains.push(bytes);
                Ok(result)
            }
            "installSimple" => {
                let w = self.worlds.get_mut(index(&a[1])?).ok_or("unknown world")?;
                Ok(json!(w.install_simple_terrain(
                    string(&a[2])?,
                    &serde_json::from_value(a[3].clone())?,
                    serde_json::from_value(a[4].clone())?
                )?))
            }
            "installTerrain" => {
                let w = self.worlds.get_mut(index(&a[1])?).ok_or("unknown world")?;
                let data = self
                    .terrains
                    .get(index(&a[2])?)
                    .ok_or("unknown custom terrain")?;
                Ok(json!(w.install_terrain(
                    data,
                    serde_json::from_value(a[3].clone())?
                )?))
            }
            "modifyStrength" => {
                let specs: Vec<super::filters::Spec> = serde_json::from_value(a[1].clone())?;
                let (x, y, strength) = serde_json::from_value(a[2].clone())?;
                let (filters, _) = super::filters::Chain::prepare(
                    &specs,
                    None,
                    &self.terrain_biomes,
                    &mut self.worlds,
                    |slot, owner, anchor| dimensions::lookup(&self.loose, slot, owner, anchor),
                    &mut self.layers,
                    &self.bitmaps,
                )?;
                Ok(json!(filters.strength(None, x, y, strength)))
            }
            "validateMapping" => {
                let request: super::mapping::Mapping = serde_json::from_value(a[1].clone())?;
                request.validate(a[2] == true, a[3].as_str())?;
                Ok(Value::Null)
            }
            "mapping" => {
                let request: super::mapping::Mapping = serde_json::from_value(a[1].clone())?;
                let layer = request
                    .layer
                    .map(|i| self.bind_layer(request.world, i))
                    .transpose()?;
                let image = request
                    .image
                    .map(|i| self.height_maps.get(i).cloned())
                    .transpose()?;
                let plan = request.prepare(image, layer)?;
                let request = &plan.request;
                let (filters, d) = super::filters::Chain::prepare(
                    &request.filters,
                    Some((request.world, request.dimension)),
                    &self.terrain_biomes,
                    &mut self.worlds,
                    |slot, owner, anchor| dimensions::lookup(&self.loose, slot, owner, anchor),
                    &mut self.layers,
                    &self.bitmaps,
                )?;
                let d = d.ok_or("Non existent dimension specified")?;
                if a[2] == "live" {
                    let slot = self
                        .mappings
                        .iter()
                        .position(Option::is_none)
                        .unwrap_or(self.mappings.len());
                    if slot == self.mappings.len() {
                        self.mappings.push(None);
                    }
                    self.mappings[slot] = Some(plan.observe(d));
                    Ok(json!(slot))
                } else {
                    let changes = super::mapping::Changes::new(a[2] == "deferred");
                    let failure = plan
                        .apply(d, &filters, &changes)
                        .err()
                        .map(|e| e.to_string());
                    Ok(json!({"changes":changes.result(),"failure":failure}))
                }
            }
            "mappingNext" | "mappingClose" => {
                let slot = self
                    .mappings
                    .get_mut(index(&a[1])?)
                    .ok_or("unknown mapping")?;
                if op == "mappingClose" {
                    *slot = None;
                    return Ok(Value::Null);
                }
                let cursor = slot.as_mut().ok_or("closed mapping")?;
                let request = &cursor.plan.request;
                let (filters, d) = super::filters::Chain::prepare(
                    &request.filters,
                    Some((request.world, request.dimension)),
                    &self.terrain_biomes,
                    &mut self.worlds,
                    |slot, owner, anchor| dimensions::lookup(&self.loose, slot, owner, anchor),
                    &mut self.layers,
                    &self.bitmaps,
                )?;
                Ok(json!(
                    cursor.resume(d.ok_or("missing dimension")?, &filters)?
                ))
            }
            "fancyOffsets" => {
                let mut random = wp_slope::random::Random::new(string(&a[1])?.parse()?);
                Ok(json!(std::array::from_fn::<_, 6, _>(|_| random
                    .next_long()
                    .to_string())))
            }
            "randomSeed" => Ok(json!(wp_slope::random::Random::unseeded()
                .next_long()
                .to_string())),
            "heightTransform" => {
                use wp_slope::{Heights, world_io::script_heights::HeightNode};
                let HeightNode::Transforming { scale, offset, rotation } =
                    serde_json::from_value(a[1].clone())? else {
                        return Err("expected transforming height map".into());
                    };
                let matrix = Heights::transform_matrix(scale, offset, rotation);
                if a[2].is_null() {
                    Ok(json!(matrix))
                } else {
                    let extent = serde_json::from_value(a[2].clone())?;
                    Ok(json!(Heights::transform_extent(&matrix, extent)))
                }
            }
            "heightNode" => {
                let node = serde_json::from_value(a[1].clone())?;
                let children: Vec<usize> = serde_json::from_value(a[2].clone())?;
                Ok(json!(self.height_maps.insert(
                    node,
                    &children,
                    &self.bitmaps
                )?))
            }
            "heightExtent" | "heightRange" | "heightColour" => {
                let map = self.height_maps.get(index(&a[1])?)?;
                match op {
                    "heightExtent" => Ok(json!(map.extent())),
                    "heightRange" => Ok(json!(map.range())),
                    _ => {
                        let x = a[2].as_f64().ok_or("invalid x")?;
                        let y = a[3].as_f64().ok_or("invalid y")?;
                        Ok(json!(map.colour(x as i32, y as i32)? as i32))
                    }
                }
            }
            "bitmapCanvas" | "bitmapRGB" | "writeBitmap" => {
                let image = self
                    .bitmaps
                    .get(index(&a[1])?)
                    .and_then(Option::as_ref)
                    .ok_or("missing bitmap")?;
                if op == "writeBitmap" {
                    image.write_png(string(&a[2])?)?;
                    return Ok(json!(true));
                }
                if op == "bitmapRGB" {
                    return Ok(json!(
                        image.colour(index(&a[2])? as i32, index(&a[3])? as i32)? as i32
                    ));
                }
                let canvas = super::canvas::Canvas::from_bitmap(image)?;
                self.images.push(Some(canvas));
                Ok(json!(self.images.len() - 1))
            }
            "heightMap" | "imageSnapshot" | "newBitmap" | "terrainIcon" => {
                let (image, name) = if op == "terrainIcon" {
                    let Some(icon) = super::bitmap::Bitmap::terrain_icon(string(&a[1])?)? else {
                        return Ok(Value::Null);
                    };
                    (icon, None)
                } else if op == "newBitmap" {
                    let kind = serde_json::from_value(a[3].clone())?;
                    let mut image = super::bitmap::Bitmap::new(index(&a[1])?, index(&a[2])?, kind)?;
                    if !a[4].is_null() {
                        image.set_palette(kind, serde::Deserialize::deserialize(&a[4])?)?;
                    }
                    (image, None)
                } else if op == "imageSnapshot" {
                    let canvas = self
                        .images
                        .get(index(&a[1])?)
                        .and_then(Option::as_ref)
                        .ok_or("missing image")?;
                    (canvas.snapshot(), None)
                } else {
                    let file = string(&a[1])?;
                    let Some(image) = super::bitmap::Bitmap::read_image(file)? else {
                        return Ok(Value::Null);
                    };
                    (image, Path::new(file).file_name().and_then(|s| s.to_str()))
                };
                let result = json!({"index":self.bitmaps.len(),"width":image.width,"height":image.height,"bitDepth":image.bits,
                    "bands":image.stride,"indexed":image.indexed(),"palette":image.palette(),"limits":image.limits(),"alpha":image.alpha,"floating":image.floating(),"name":name});
                self.bitmaps.push(Some(std::sync::Arc::new(image)));
                Ok(result)
            }
            "systemProperties" => Ok(super::configuration::properties()),
            "getenv" => Ok(json!(env::var(string(&a[1])?).ok())),
            "sourceFileProblem" => {
                // AbstractOperation.sanityCheckFileName precedes decoding.
                let Some(file) = a[1].as_str().filter(|s| !s.is_empty()) else {
                    return Ok(json!("Source file not specified"));
                };
                if super::raster::get(file).is_some() {
                    return Ok(Value::Null);
                }
                Ok(match fs::metadata(file) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        json!(format!("File {file} not found"))
                    }
                    Ok(meta) if !meta.is_file() => json!(format!("File {file} is not a file")),
                    Ok(_) if File::open(file).is_ok() => Value::Null,
                    _ => json!(format!("Access denied to file {file}")),
                })
            }
            "exists" => {
                let file = string(&a[1])?;
                Ok(json!(super::raster::get(file).is_some() || Path::new(file).exists()))
            }
            "canRead" => {
                let file = string(&a[1])?;
                if super::raster::get(file).is_some() {
                    return Ok(json!(true));
                }
                let path = Path::new(file);
                #[cfg(unix)]
                let readable = rustix::fs::access(path, rustix::fs::Access::READ_OK).is_ok();
                #[cfg(not(unix))]
                let readable = path.is_dir() || File::open(path).is_ok();
                Ok(json!(readable))
            }
            "canWrite" => Ok(json!(super::export::writable(Path::new(string(&a[1])?)))),
            "isDirectory" => Ok(json!(Path::new(string(&a[1])?).is_dir())),
            "mkdirs" => {
                let path = Path::new(string(&a[1])?);
                Ok(json!(!path.exists() && fs::create_dir_all(path).is_ok()))
            }
            "absolute" => {
                let name = string(&a[1])?;
                let path = std::path::absolute(if name.is_empty() { "." } else { name })?;
                Ok(json!(super::script_paths::display(&path)))
            }
            "isFile" => {
                let file = string(&a[1])?;
                Ok(json!(super::raster::get(file).is_some() || Path::new(file).is_file()))
            }
            "canonical" | "realPath" => Ok(json!(super::script_paths::canonical(
                string(&a[1])?,
                op == "realPath"
            )?)),
            "createFile" => {
                // Files.createFile must fail atomically if the path already exists.
                File::create_new(string(&a[1])?)?;
                Ok(Value::Null)
            }
            "readString" => Ok(json!(fs::read_to_string(string(&a[1])?)?)),
            "flatConversion" => {
                wp_slope::world_io::generator::flat_conversion(string(&a[1])?, &a[2])
            }
            "flatBiome" => Ok(json!(wp_slope::world_io::generator::biome_id(
                string(&a[1])?,
                a[2] == true
            ))),
            "configPaths" => Ok(json!(super::configuration::paths(
                a[1].as_bool().unwrap_or(false),
                a[2].as_str(),
                a[3].as_str()
            ))),
            "config" => {
                use wp_slope::world_io::configuration::ImportDefaults;
                if a[1].is_null() {
                    return Ok(
                        json!({"index":null,"defaults":ImportDefaults::default(),"generator":{"kind":"LARGE_BIOMES","seed":"27594263"}}),
                    );
                }
                let bytes = fs::read(string(&a[1])?)?;
                let s = Stream::read(bytes.as_slice())?;
                let &root = s.roots.first().ok_or("empty configuration")?;
                if s.class_name(root) != Some("org.pepsoft.worldpainter.Configuration") {
                    return Err("not a WorldPainter configuration".into());
                }
                let defaults = ImportDefaults::read(&s);
                let generator =
                    wp_slope::world_io::generator::config_generator(&s, root, &defaults.platform)?;
                let result = json!({"index":self.configs.len(),"defaults":defaults,"generator":generator,"maxThreadCount":s.number(s.reference(root,"maxThreadCount"),"value")});
                self.configs.push(bytes);
                Ok(result)
            }
            "tileRegistry" => self.tile_registry(),
            "importHeightTile" => self.import_tile(a[1].clone()),
            "flatteningTile" => self.flattening_tile(&a),
            "gardenSeed" => self
                .worlds
                .get_mut(index(&a[1])?)
                .ok_or("unknown world")?
                .stream
                .script_seed(serde::Deserialize::deserialize(&a[2])?, &a[3]),
            "riverSources" => Ok(json!(wp_slope::river_nodes::sources(
                string(&a[1])?.parse()?,
                serde::Deserialize::deserialize(&a[2])?
            ))),
            "riverRings" => Ok(json!(wp_slope::river_nodes::rings())),
            "riverSegment" => Ok(json!(wp_slope::river_nodes::segment(
                serde::Deserialize::deserialize(&a[1])?,
                serde::Deserialize::deserialize(&a[2])?,
                serde::Deserialize::deserialize(&a[3])?,
                a[4] == true
            )?)),
            "scaleOrder" => {
                let mut points: Vec<(i32, i32)> = serde::Deserialize::deserialize(&a[1])?;
                if a[2] == true {
                    wp_slope::dimension::Dimension::snapshot_copy_order(&mut points);
                } else {
                    wp_slope::dimension::Dimension::snapshot_order(&mut points);
                }
                Ok(json!(points))
            }
            "scaleTile" => self.scale_tile(&a[1]),
            "newTile" => self.new_tile(&a),
            "compileFancy" => {
                let wi = index(&a[1])?;
                let settings: wp_slope::world_io::script_theme::FancySettings =
                    serde_json::from_value(a[2].clone())?;
                let snow = self.bind_layer(wi, settings.snow)?;
                let mut maps = std::array::from_fn(|_| None);
                for (out, id) in maps.iter_mut().zip(settings.maps) {
                    if let Some(id) = id {
                        *out = Some((**self.height_maps.get(id)?).clone());
                    }
                }
                let theme = self
                    .worlds
                    .get(wi)
                    .ok_or("unknown world")?
                    .compile_fancy_theme(&settings, snow, maps)?;
                self.compiled_themes.push(Some((wi, theme)));
                Ok(json!(self.compiled_themes.len() - 1))
            }
            "compileTheme" => {
                let wi = index(&a[1])?;
                let (settings, keys) = self.theme_members(wi, &a[2])?;
                let theme = self.worlds[wi].compile_simple_theme(settings, &keys)?;
                self.compiled_themes.push(Some((wi, theme)));
                Ok(json!(self.compiled_themes.len() - 1))
            }
            "themeBit" => Ok(json!(
                wp_slope::world_io::import_theme::DimensionTheme::sample_bit(
                    serde_json::from_value(a[1].clone())?
                )
            )),
            "applyCompiledTheme" => {
                let wi = index(&a[1])?;
                let anchor: Anchor = serde_json::from_value(a[2].clone())?;
                let (_, theme) = self
                    .compiled_themes
                    .get(index(&a[3])?)
                    .and_then(Option::as_ref)
                    .filter(|(owner, _)| *owner == wi)
                    .ok_or("unknown compiled theme")?;
                let x: i32 = serde_json::from_value(a[4].clone())?;
                let y: i32 = serde_json::from_value(a[5].clone())?;
                let detached = a[2]
                    .get("detached")
                    .map(|id| self.detached.get(index(id)?, wi))
                    .transpose()?;
                let writes = theme.script_apply_at(
                    &mut self.worlds[wi],
                    &anchor,
                    detached,
                    x,
                    y,
                    a[6] == true,
                )?;
                Ok(theme_writes(
                    writes,
                    &self.worlds[wi],
                    wi,
                    &mut self.layers,
                    &mut self.material_refs,
                ))
            }
            "configLayerSettings" => {
                let bytes = self
                    .configs
                    .get(index(&a[1])?)
                    .ok_or("unknown configuration")?;
                let s = Stream::read(bytes.as_slice())?;
                let root = *s.roots.first().ok_or("empty configuration")?;
                let source = s.reference(root, "defaultTerrainAndLayerSettings");
                let mut out = json!({});
                for name in a[2].as_array().ok_or("expected layer names")? {
                    let name = string(name)?;
                    let mut data = World2::config_settings(&s, name)?;
                    if data.is_null() {
                        continue;
                    }
                    if name == "River" {
                        let bed = World2::river_bed_at(&s, source)?;
                        if bed != Handle::default() {
                            let mut material = material_info(&s, bed);
                            material["index"] = json!(self.terrains.len());
                            self.terrains.push(s.encode_mixed(bed)?);
                            data["riverBedMaterial"] = material;
                        }
                    }
                    out[name] = data;
                }
                Ok(out)
            }
            "configTheme" => self.config_theme(index(&a[1])?),
            "createWorld" => {
                let image = self.height_maps.get(index(&a[1])?)?.clone();
                let [_, _, w, h] = image
                    .extent()
                    .ok_or("world import requires a finite height map")?;
                let options = serde_json::from_value(a[3].clone())?;
                // MC Earth Maps ships a patched ImportHeightMapOp which
                // replaces Random.nextLong with 326 before factory creation.
                let seed = if mcem_engine() {
                    326
                } else {
                    wp_slope::random::Random::unseeded().next_long()
                };
                let config = if a[4].is_null() {
                    None
                } else {
                    Some(
                        self.configs
                            .get(index(&a[4])?)
                            .ok_or("unknown configuration")?
                            .as_slice(),
                    )
                };
                let wi = self.worlds.len();
                self.worlds.push(World2::prepare_height_import(
                    string(&a[2])?.to_owned(),
                    config,
                )?);
                let theme = if a[5].is_null() {
                    None
                } else if a[5] == false {
                    Some(Handle::default())
                } else {
                    Some(self.bind_theme(wi, &a[5])?)
                };
                let world = &mut self.worlds[wi];
                world.populate_height_import([w, h], seed, options, theme, |x, y| {
                    image.sample(x, y)
                })?;
                Ok(json!({"index":wi,"name":world.name}))
            }
            "getWorld" => {
                let world = project_io::Project::file(reader(string(&a[1])?)?)?;
                Ok(self.add_project(world))
            }
            "historyDefaults" => World2::history_defaults(),
            "worldHistory" => Ok(json!(self
                .worlds
                .get(index(&a[1])?)
                .ok_or("unknown world")?
                .script_history()?)),
            "saveWorld" => {
                let wi = index(&a[1])?;
                let w = self.worlds.get(wi).ok_or("unknown world")?;
                let cleanup = super::save::save(
                    w,
                    string(&a[2])?,
                    index(&a[5])?,
                    a.get(3).and_then(Value::as_array).map(Vec::as_slice),
                    |slot| {
                        a[4].get(slot)
                            .filter(|m| !m.is_null())
                            .map(|m| self.material_bytes(m))
                            .transpose()
                    },
                )?;
                cleanup.apply(&mut self.worlds[wi]);
                Ok(Value::Null)
            }
            "platformExportDirectory" => {
                Ok(json!(super::export::installation().map(|p| p.join("saves"))))
            }
            "defaultExportDirectory" => Ok(json!(super::export::default_directory())),
            "selectBackupDir" => {
                let base = Path::new(string(&a[1])?);
                let path = if let Some(name) = a[2].as_str() {
                    base.join(super::export::directory_name(name))
                } else {
                    base.to_owned()
                };
                Ok(json!(wp_slope::world_export::backup::select_backup_dir(
                    &path
                )?))
            }
            "exportWorld" => self.export_world(&a),
            "dimension" => {
                let wi = index(&a[1])?;
                let method = string(&a[3])?;
                if matches!(method, "addTile" | "removeTile") {
                    return self.move_tile(wi, serde_json::from_value(a[2].clone())?, method, &a);
                }
                if method.starts_with("factory") {
                    return self.factory_method(
                        wi,
                        serde_json::from_value(a[2].clone())?,
                        method,
                        &a[4],
                    );
                }
                let layer = if matches!(
                    method,
                    "clearLayer"
                        | "tileHasLayer"
                        | "tileClearLayer"
                        | "tileFillBits"
                        | "getBitLayerValueAt"
                        | "setBitLayerValueAt"
                        | "getLayerValueAt"
                        | "setLayerValueAt"
                        | "getBitLayerCount"
                        | "getDistanceToEdge"
                        | "getDistancesToEdge"
                        | "getEdgeHeights"
                ) {
                    Some(self.bind_layer(wi, index(&a[4])?)?)
                } else {
                    None
                };
                let river_bed = if method == "setLayerSettings"
                    && a[4] == "River"
                    && !a[5]["riverBedMaterial"].is_null()
                {
                    Some(self.material_bytes(&a[5]["riverBedMaterial"])?)
                } else {
                    None
                };
                let mut additional = vec![];
                if matches!(
                    method,
                    "tileLayers" | "tileClearCell" | "setCustomLayers" | "containsOneOf"
                ) {
                    let slot = if matches!(method, "setCustomLayers" | "containsOneOf") {
                        4
                    } else {
                        6
                    };
                    for item in a[slot].as_array().into_iter().flatten() {
                        additional.push(self.bind_layer(wi, index(item)?)?);
                    }
                }
                let world = self.worlds.get_mut(wi).ok_or("unknown world")?;
                let anchor: Anchor = serde_json::from_value(a[2].clone())?;
                let detached = a[2].get("detached").map(index).transpose()?;
                if method == "captureSnapshotTiles" {
                    return self.capture_snapshot_tiles(wi, &anchor, index(&a[4])?);
                }
                if method == "dimensionSnapshot" {
                    return self.snapshot_slot(wi, anchor);
                }
                if matches!(method, "undoTileFrame" | "undoTileSwap") {
                    let grid = if let Some(id) = detached {
                        self.detached.get(id, wi)?
                    } else {
                        &mut world
                            .dimensions
                            .get_mut(&anchor)
                            .ok_or("unknown dimension")?
                            .dimension
                    };
                    if method == "undoTileFrame" {
                        let frame = grid
                            .tile_frame(
                                serde_json::from_value(a[4].clone())?,
                                serde_json::from_value(a[5].clone())?,
                            )
                            .ok_or("missing undo tile")?;
                        self.tile_frames.push(Some((wi, frame)));
                        return Ok(json!(self.tile_frames.len() - 1));
                    }
                    let (_, frame) = self
                        .tile_frames
                        .get_mut(index(&a[4])?)
                        .and_then(Option::as_mut)
                        .filter(|(owner, _)| *owner == wi)
                        .ok_or("invalid tile frame")?;
                    return Ok(json!(grid
                        .exchange_tile(frame)
                        .ok_or("missing undo tile")?));
                }
                if method == "undoFrame" {
                    let frame = world.undo_frame(&anchor)?;
                    self.undo_frames.push(Some((wi, frame)));
                    return Ok(json!(self.undo_frames.len() - 1));
                }
                if matches!(method, "undoSwap" | "undoForgetTile") {
                    let (_, frame) = self
                        .undo_frames
                        .get_mut(index(&a[4])?)
                        .and_then(Option::as_mut)
                        .filter(|(owner, _)| *owner == wi)
                        .ok_or("invalid undo frame")?;
                    if method == "undoForgetTile" {
                        frame.unregister_tile(
                            serde_json::from_value(a[5].clone())?,
                            serde_json::from_value(a[6].clone())?,
                        );
                        return Ok(Value::Null);
                    }
                    return Ok(json!(frame.exchange(world, &anchor)?));
                }
                if method == "transformTiles" {
                    let (turns, dx, dy): (u8, i32, i32) = serde_json::from_value(a[4].clone())?;
                    let retained: std::collections::HashSet<(i32, i32)> =
                        serde_json::from_value(a[5].clone())?;
                    let scaled = if !a[6].is_null() {
                        let (scale, min, max, water, lava, original, map, theme): (
                            f32,
                            i32,
                            i32,
                            i32,
                            bool,
                            usize,
                            usize,
                            usize,
                        ) = serde_json::from_value(a[6].clone())?;
                        let (_, theme) = self
                            .compiled_themes
                            .get(theme)
                            .and_then(Option::as_ref)
                            .filter(|(owner, _)| *owner == wi)
                            .ok_or("unknown compiled theme")?;
                        let factory = wp_slope::world_io::scaling::Factory {
                            min,
                            max,
                            water,
                            lava,
                            map: self.height_maps.get(map)?,
                            theme,
                        };
                        Some(world.scaled_tiles(
                            &anchor,
                            scale,
                            self.height_maps.get(original)?,
                            factory,
                        )?)
                    } else {
                        None
                    };
                    let d = &mut world
                        .dimensions
                        .get_mut(&anchor)
                        .ok_or("unknown dimension")?
                        .dimension;
                    let mut originals = Vec::new();
                    let coords = d.ordered_tiles();
                    let replacement = if let Some(scaled) = scaled {
                        scaled
                    } else {
                        let mut replacement = Vec::with_capacity(coords.len());
                        let mut seen = std::collections::HashSet::new();
                        for &(x, y) in &coords {
                            let t = d.tile(x, y).ok_or("missing tile")?.transformed(
                                &mut world.stream,
                                turns,
                                dx,
                                dy,
                            )?;
                            if !seen.insert((t.x, t.y)) {
                                return Err("Tile already set".into());
                            }
                            replacement.push(t);
                        }
                        replacement
                    };
                    // A script can retain old Tile objects after Dimension
                    // replaces its entire grid, even at unchanged coordinates.
                    for pos in coords {
                        let old = d.remove_tile(pos.0, pos.1).ok_or("missing original tile")?;
                        if retained.contains(&pos) {
                            originals.push(self.detached.store_tile(wi, old));
                        }
                    }
                    // A Dimension.Listener must see an empty grid during
                    // tilesRemoved. Only stage replacement tiles when observed.
                    let count = replacement.len();
                    let mut staged = Vec::new();
                    for tile in replacement {
                        if a[7] == true {
                            staged.push(self.detached.store_tile(wi, tile));
                        } else {
                            d.insert_tile(tile);
                        }
                    }
                    return Ok(json!([originals, staged, count]));
                }
                if method == "transformOverlays" {
                    let (turns, dx, dy, scale): (u8, i32, i32, f32) =
                        serde_json::from_value(a[4].clone())?;
                    return world
                        .transform_overlays(&anchor, turns, dx, dy, scale)
                        .map(|_| Value::Null);
                }
                if method == "tileSeeds" {
                    let d = if let Some(id) = detached {
                        self.detached.get(id, wi)?
                    } else {
                        &mut world
                            .dimensions
                            .get_mut(&anchor)
                            .ok_or("unknown dimension")?
                            .dimension
                    };
                    return world.stream.script_tile_seeds(
                        d,
                        serde::Deserialize::deserialize(&a[4])?,
                        serde::Deserialize::deserialize(&a[5])?,
                        &a[6],
                    );
                }
                if method == "tileTransform" {
                    let d = if let Some(id) = detached {
                        &*self.detached.get(id, wi)?
                    } else {
                        &world
                            .dimensions
                            .get(&anchor)
                            .ok_or("unknown dimension")?
                            .dimension
                    };
                    let (x, y, turns, dx, dy): (i32, i32, u8, i32, i32) =
                        serde_json::from_value(a[4].clone())?;
                    let tile = d.tile(x, y).ok_or("missing tile")?.transformed(
                        &mut world.stream,
                        turns,
                        dx,
                        dy,
                    )?;
                    return Ok(self.detached.store_tile(wi, tile));
                }
                if method == "tileClearCell" {
                    let d = if let Some(id) = detached {
                        self.detached.get(id, wi)?
                    } else {
                        &mut world
                            .dimensions
                            .get_mut(&anchor)
                            .ok_or("unknown dimension")?
                            .dimension
                    };
                    let x = serde_json::from_value(a[4].clone())?;
                    let y = serde_json::from_value(a[5].clone())?;
                    let (tile, u, v) = d.at_mut(x, y).ok_or("missing tile")?;
                    let keys: Vec<_> = tile.layers().filter(|l| !additional.contains(l)).collect();
                    for &l in &keys {
                        tile.clear_layer_at(l, u, v);
                    }
                    return Ok(Value::Array(
                        keys.into_iter()
                            .map(|l| {
                                layer_info(world, wi, l, &mut self.layers, &mut self.material_refs)
                            })
                            .collect(),
                    ));
                }
                if let Some(id) = detached {
                    let d = self.detached.get(id, wi)?;
                    match method {
                        "exists" => return Ok(json!(true)),
                        "getMinHeight" => return Ok(json!(d.build_limits().0)),
                        "getMaxHeight" => return Ok(json!(d.build_limits().1)),
                        "getLayersAt" | "tileLayers" => {}
                        _ => {
                            return if let Some(layer) = layer {
                                super::dimension::layer(d, layer, method, &a)
                            } else {
                                super::dimension::cell(d, method, &a, &self.terrain_biomes)
                            }
                        }
                    }
                }
                match method {
                    "applyTheme" => {
                        let x: i32 = serde_json::from_value(a[4].clone())?;
                        let y: i32 = serde_json::from_value(a[5].clone())?;
                        if world
                            .dimensions
                            .get(&anchor)
                            .ok_or("unknown dimension")?
                            .dimension
                            .tile(x >> 7, y >> 7)
                            .is_none()
                        {
                            return Ok(Value::Null);
                        }
                        let theme = match self.themes.entry((wi, anchor.clone())) {
                            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::btree_map::Entry::Vacant(e) => {
                                e.insert(world.dimension_theme(&anchor)?)
                            }
                        };
                        let writes =
                            theme.script_apply_at(world, &anchor, None, x, y, a[6] == true)?;
                        return Ok(theme_writes(
                            writes,
                            world,
                            wi,
                            &mut self.layers,
                            &mut self.material_refs,
                        ));
                    }
                    "getDistancesToEdge" | "getEdgeHeights" => {
                        let map = world.script_edge_map(
                            &anchor,
                            layer.ok_or("missing layer")?,
                            serde_json::from_value(a[5].clone())?,
                            method == "getEdgeHeights",
                        )?;
                        return Ok(match map {
                            wp_slope::Heights::Constant(height) => json!({"constant":height}),
                            map => json!({"index":self.height_maps.store(map)}),
                        });
                    }
                    "setCustomLayers" => {
                        let source = world
                            .dimensions
                            .get(&anchor)
                            .ok_or("unknown dimension")?
                            .source;
                        world.set_script_palette(source, &additional)?;
                        return Ok(Value::Null);
                    }
                    "getLayersAt" | "tileLayers" | "getAllLayers" | "getCustomLayers" => {
                        let d = if let Some(id) = detached {
                            &*self.detached.get(id, wi)?
                        } else {
                            &world
                                .dimensions
                                .get(&anchor)
                                .ok_or("unknown dimension")?
                                .dimension
                        };
                        let mut point = None;
                        let keys = if method == "getCustomLayers" {
                            world.script_palette(
                                world.dimensions[&anchor].source,
                                a[4].as_bool().unwrap_or(false),
                            )?
                        } else if method == "getAllLayers" {
                            world.script_layers(
                                d.tiles().flat_map(|t| t.layers()),
                                a[4].as_bool().unwrap_or(false),
                            )?
                        } else {
                            let x: i32 = serde_json::from_value(a[4].clone())?;
                            let y: i32 = serde_json::from_value(a[5].clone())?;
                            let (tx, ty) = if method == "getLayersAt" {
                                point = Some((x, y));
                                (x >> 7, y >> 7)
                            } else {
                                (x, y)
                            };
                            let Some(tile) = d.tile(tx, ty) else {
                                return Ok(Value::Null);
                            };
                            world.script_layers(tile.layers().chain(additional), false)?
                        };
                        let mut entries = Vec::new();
                        for key in keys {
                            let value = point.map(|(x, y)| d.value(key, x, y));
                            if value == Some(key.default) {
                                continue;
                            }
                            let mut info = layer_info(
                                world,
                                wi,
                                key,
                                &mut self.layers,
                                &mut self.material_refs,
                            );
                            info["value"] = json!(value);
                            entries.push(info);
                        }
                        return if point.is_some() && entries.is_empty() {
                            Ok(Value::Null)
                        } else {
                            Ok(Value::Array(entries))
                        };
                    }
                    "setCustomBiomes" => {
                        let values: Option<Vec<(i32, String, i32, Option<usize>)>> =
                            serde_json::from_value(a[4].clone())?;
                        let biomes = values
                            .map(|entries| {
                                entries
                                    .into_iter()
                                    .map(|(id, name, colour, image)| {
                                        let pattern = image
                                            .map(|i| -> Result<_> {
                                                let mut bytes = Vec::new();
                                                self.images
                                                    .get(i)
                                                    .and_then(Option::as_ref)
                                                    .ok_or("missing biome pattern")?
                                                    .encode_png(&mut bytes)?;
                                                Ok(bytes)
                                            })
                                            .transpose()?;
                                        Ok(wp_slope::world_io::custom_biomes::CustomBiome {
                                            id,
                                            name,
                                            colour,
                                            pattern,
                                        })
                                    })
                                    .collect::<Result<Vec<_>>>()
                            })
                            .transpose()?;
                        world.set_custom_biomes(&anchor, biomes)?;
                        return Ok(Value::Null);
                    }
                    "getId" => return Ok(json!(world.dimension_uuid(&anchor)?.to_string())),
                    "getGenerator" => return world.script_generator(&anchor),
                    "setGenerator" => {
                        world.set_script_generator(&anchor, &a[4])?;
                        return Ok(Value::Null);
                    }
                    "attribute" => {
                        return world.script_attribute(Some(&anchor), string(&a[4])?, &a[5])
                    }
                    "getProperty" => return world.dimension_property(&anchor, string(&a[4])?),
                    "setProperty" => {
                        world.set_dimension_property(&anchor, string(&a[4])?, &a[5])?;
                        return Ok(Value::Null);
                    }
                    "getLayerSettings" => {
                        let mut settings = world.script_settings(&anchor, string(&a[4])?)?;
                        if a[4] == "River" && !settings.is_null() {
                            let m = world.river_bed(&anchor)?;
                            if m != Handle::default() {
                                let mut info = material_info(&world.stream, m);
                                info["reference"] = json!(self.material_refs.len());
                                self.material_refs.push((wi, m));
                                settings["riverBedMaterial"] = info;
                            }
                        }
                        return Ok(settings);
                    }
                    "setLayerSettings" => {
                        world.set_script_settings(
                            &anchor,
                            string(&a[4])?,
                            &a[5],
                            river_bed.as_deref(),
                        )?;
                        return Ok(Value::Null);
                    }
                    _ => {}
                }
                if a[3] == "forestFloor" {
                    let mut forest = super::forest::prepare(
                        world,
                        string(&a[4])?,
                        serde_json::from_value(a[5].clone())?,
                    )?;
                    if a[6] != true {
                        let d = &mut world
                            .dimensions
                            .get_mut(&anchor)
                            .ok_or("missing dimension")?
                            .dimension;
                        let mut changes = 0;
                        let failure = forest.apply(d, &mut changes).err().map(|e| e.to_string());
                        return Ok(json!({"changes":changes,"failure":failure}));
                    }
                    let mut info =
                        |&l| layer_info(world, wi, l, &mut self.layers, &mut self.material_refs);
                    let result = json!({"index":self.forests.len(),
                        "soils":forest.soils.iter().map(&mut info).collect::<Vec<_>>(),
                        "details":info(&forest.details),
                        "flora":forest.flora.iter().map(&mut info).collect::<Vec<_>>()});
                    self.forests.push(Some(forest));
                    return Ok(result);
                }
                if a[3] == "forestNext" {
                    let forest = self
                        .forests
                        .get_mut(index(&a[4])?)
                        .and_then(Option::as_mut)
                        .ok_or("unknown forest")?;
                    let d = &world
                        .dimensions
                        .get(&anchor)
                        .ok_or("missing dimension")?
                        .dimension;
                    return Ok(json!(forest.next(d)?));
                }
                if method == "applyOceanMask" {
                    let image = self
                        .bitmaps
                        .get(index(&a[4])?)
                        .and_then(Option::as_deref)
                        .ok_or("unknown ocean mask")?;
                    let Some(rows) =
                        super::bitmap::mask_runs([image], serde_json::from_value(a[5].clone())?)
                    else {
                        return Ok(Value::Null);
                    };
                    let level: i32 = serde_json::from_value(a[6].clone())?;
                    let dimension = &mut world
                        .dimensions
                        .get_mut(&anchor)
                        .ok_or("missing dimension")?
                        .dimension;
                    let mut count = 0u64;
                    // Runs stop at 128-column tile boundaries, including negative origins.
                    for (x, y, [mask]) in rows {
                        if let Some((tile, u, v)) = dimension.at_mut(x, y) {
                            for (dx, &present) in mask.iter().enumerate() {
                                if present != 0 {
                                    tile.set_water_level(u + dx, v, level);
                                    count += 1;
                                }
                            }
                        }
                    }
                    return Ok(json!(count));
                }
                if a[3] == "finish" {
                    let mut finish = super::finish::prepare(
                        string(&a[4])?,
                        serde_json::from_value(a[5].clone())?,
                    )?;
                    if a[6] == true {
                        self.finishes.push(Some(finish));
                        return Ok(json!(self.finishes.len() - 1));
                    }
                    let mut changes = 0;
                    let failure = finish
                        .apply(
                            world,
                            &anchor,
                            serde_json::from_value(a[7].clone())?,
                            &mut changes,
                        )
                        .err()
                        .map(|e| e.to_string());
                    return Ok(json!({"changes":changes,"failure":failure}));
                }
                if a[3] == "finishProfile" {
                    let layer = super::finish::profile(
                        world,
                        index(&a[4])?,
                        serde_json::from_value(a[5].clone())?,
                    )?;
                    return Ok(layer_info(
                        world,
                        wi,
                        layer,
                        &mut self.layers,
                        &mut self.material_refs,
                    ));
                }
                let Some(project) = world.dimensions.get_mut(&anchor) else {
                    return Ok(Value::Null);
                };
                let d = &mut project.dimension;
                match string(&a[3])? {
                    "getExportSettings" => {
                        let source = project.source;
                        return Ok(json!(world.java_settings(source)));
                    }
                    "setExportSettings" => {
                        let source = project.source;
                        world.set_java_settings(source, serde_json::from_value(a[4].clone())?)?;
                    }
                    "getName" => {
                        return Ok(json!(world
                            .stream
                            .text(world.stream.reference(project.source, "name"))))
                    }
                    "getScale" => return Ok(json!(world.stream.real(project.source, "scale", 1.))),
                    "isBottomless" => return Ok(json!(d.bottomless)),
                    "getMinHeight" => return Ok(json!(d.build_limits().0)),
                    "getMaxHeight" => return Ok(json!(d.build_limits().1)),
                    "exists" => return Ok(json!(true)),
                    "getSeed" => return Ok(json!(d.seed().to_string())),
                    "getMinecraftSeed" => return Ok(json!(project.minecraft_seed.to_string())),
                    "setMinecraftSeed" => project.minecraft_seed = string(&a[4])?.parse()?,
                    "customBiomes" => {
                        let s = &world.stream;
                        let list = s.reference(project.source, "customBiomes");
                        if list == Handle::default() {
                            return Ok(Value::Null);
                        }
                        let mut values = Vec::new();
                        for h in s.list(list)? {
                            let pattern = if let Some(image) = super::preview::pattern(s, h)? {
                                self.images
                                    .push(Some(super::canvas::Canvas::from_rgba(&image)?));
                                Some((image.width(), image.height(), self.images.len() - 1))
                            } else {
                                None
                            };
                            values.push(json!([
                                s.text(s.reference(h, "name")),
                                s.number(h, "id"),
                                s.number(h, "colour"),
                                pattern
                            ]));
                        }
                        return Ok(Value::Array(values));
                    }
                    "getAllTerrains" => return Ok(super::dimension::terrain_set(d.tiles())),
                    "visitOrder" => return Ok(json!(d.visit_order())),
                    "snapshotTiles" => {
                        // Supply the constructor limits with the live tile list so
                        // getTiles() need not cross the JS bridge for every tile.
                        let entries = d
                            .ordered_tiles()
                            .into_iter()
                            .filter_map(|(x, y)| {
                                let limits = d.tile(x, y)?.build_limits();
                                Some((x, y, limits))
                            })
                            .collect::<Vec<_>>();
                        return Ok(json!(entries));
                    }
                    "snapshotOrder" => {
                        let mut points: Vec<(i32, i32)> = serde_json::from_value(a[4].clone())?;
                        wp_slope::dimension::Dimension::snapshot_order(&mut points);
                        return Ok(json!(points));
                    }
                    "containsOneOf" => {
                        return Ok(json!(d
                            .tiles()
                            .any(|t| t.layers().any(|l| additional.contains(&l)))))
                    }
                    "tileCoords" => return Ok(json!(d.ordered_tiles())),
                    "tileCount" => return Ok(json!(d.tile_count())),
                    "extent" => return Ok(super::dimension::extent(d)),
                    "ranges" => return Ok(super::dimension::ranges(d)),
                    "getCeilingHeight" => return Ok(json!(project.ceiling_height)),
                    "isPopulate" => return Ok(json!(d.populate)),
                    "setPopulate" => d.populate = a[4].as_bool().ok_or("boolean required")?,
                    "clearPopulate" | "clearLayer" => {
                        let key = layer.unwrap_or(POPULATE);
                        let coords: Vec<_> = d
                            .tiles()
                            .filter(|t| t.layers().any(|l| l == key))
                            .map(|t| (t.x, t.y))
                            .collect();
                        for &(x, y) in &coords {
                            d.ensure_tile(x, y).clear_layer(key);
                        }
                        return Ok(json!(coords.len()));
                    }
                    _ => {
                        return if let Some(layer) = layer {
                            super::dimension::layer(d, layer, method, &a)
                        } else {
                            super::dimension::cell(d, method, &a, &self.terrain_biomes)
                        }
                    }
                }
                Ok(Value::Null)
            }
            _ => Err(format!("unsupported scripting operation {op}").into()),
        }
    }
}

#[path = "combined.rs"]
mod combined;

#[path = "dimensions.rs"]
mod dimensions;

#[path = "themes.rs"]
mod themes;

#[path = "tiles.rs"]
mod tiles;

#[path = "world_export.rs"]
mod world_export;

#[path = "project_io.rs"]
pub(super) mod project_io;
