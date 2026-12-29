// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldIO.save: a single gzip ObjectOutputStream with metadata and World2.
use super::*;
use crate::{
    object_stream::{
        schema::Graph,
        ArrayView,
        Field::{Float, Number, Ref},
    },
    perlin::PerlinNoise,
};
use flate2::{write::GzEncoder, Compression};
use std::{collections::HashSet, io::Write};

const MATERIALS: &str = "[Lorg.pepsoft.worldpainter.MixedMaterial;";
/// A successful script save also discards empty buffers on the live tiles.
/// No events or undo entries are generated for this housekeeping operation.
#[derive(Default)]
pub struct SaveCleanup(HashMap<Handle, Vec<(i32, i32, Layer)>>);
impl SaveCleanup {
    pub fn apply(self, world: &mut World2) {
        for project in world.dimensions.values_mut() {
            if let Some(empty) = self.0.get(&project.source) {
                for &(x, y, layer) in empty {
                    project.dimension.ensure_tile(x, y).clear_layer(layer);
                }
            }
        }
    }
}
#[derive(Default)]
struct TilePayloads<'a> {
    arrays: HashMap<Handle, ArrayView<'a>>,
    cleanup: SaveCleanup,
}
impl<'a> TilePayloads<'a> {
    fn array(&mut self, graph: &mut Graph, view: ArrayView<'a>) -> Result<Handle> {
        let h = graph.array(view.kind(), Vec::new())?;
        self.arrays.insert(h, view);
        Ok(h)
    }
}
impl Graph {
    /// WorldIO.saveCompartmentalised, World2.save and Dimension.save.
    /// Each entry has an independent ObjectOutputStream handle table.
    fn write_archive(
        &mut self,
        world: &World2,
        payloads: &TilePayloads,
        out: impl Write,
    ) -> Result<()> {
        use zip::{write::SimpleFileOptions, ZipWriter};
        let mut zip = ZipWriter::new_stream(out);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("metadata.json", options)?;
        let metadata = serde_json::json!({
            "name":world.name,
            "org.pepsoft.worldpainter.wp.version": self.s.text(self.get("version")?),
            "org.pepsoft.worldpainter.wp.build": self.s.text(self.get("build")?),
            "org.pepsoft.worldpainter.timestamp":chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string()
        });
        serde_json::to_writer(&mut zip, &metadata)?;
        zip.start_file("world-data.bin", options)?;
        let null = Ref(Handle::default());
        self.s
            .set_field(world.source, "dimensionsByAnchor", null.clone())?;
        self.s.set_field(world.source, "dimensions", null.clone())?;
        self.s.write_part(&mut zip, &[world.source])?;
        for (anchor, project) in &world.dimensions {
            let mut path = format!("{} {}", anchor.dim, anchor.role);
            if anchor.invert {
                path.push_str(" CEILING");
            }
            if anchor.id != 0 {
                path.push_str(&format!(" {}", anchor.id));
            }
            let h = project.source;
            let mut tiles = BTreeMap::new();
            for (_, tile) in self.s.entries(self.s.reference(h, "tiles"))? {
                let xy = (self.s.int(tile, "x", 0), self.s.int(tile, "y", 0));
                tiles.insert(xy, tile);
            }
            self.s.set_field(h, "world", null.clone())?;
            self.s.set_field(h, "tiles", null.clone())?;
            zip.start_file(format!("{path}/dim-data.bin"), options)?;
            self.s.write_part(&mut zip, &[h])?;
            // Java writes empty lists for gaps inside the dimension bounds.
            let x1 = self.s.int(h, "lowestX", i32::MAX) >> 2;
            let x2 = self.s.int(h, "highestX", i32::MIN) >> 2;
            let y1 = self.s.int(h, "lowestY", i32::MAX) >> 2;
            let y2 = self.s.int(h, "highestY", i32::MIN) >> 2;
            for rx in x1..=x2 {
                for ry in y1..=y2 {
                    let mut entries = Vec::with_capacity(16);
                    for x in 0..4 {
                        for y in 0..4 {
                            if let Some(&tile) = tiles.get(&((rx << 2) | x, (ry << 2) | y)) {
                                entries.push(tile);
                            }
                        }
                    }
                    zip.start_file(format!("{path}/region-data-{rx},{ry}.bin"), options)?;
                    self.write_list(&mut zip, entries, &payloads.arrays)?;
                }
            }
        }
        zip.finish()?;
        Ok(())
    }
    fn point(&mut self, [x, y]: [i32; 2]) -> Result<Handle> {
        self.object(
            "java.awt.Point",
            &[("x", Number(x.into())), ("y", Number(y.into()))],
        )
    }
    fn metadata(&mut self, name: Handle) -> Result<Handle> {
        let date = self.date()?;
        let mut fields = vec![];
        for (key, value) in [
            ("name", name),
            ("org.pepsoft.worldpainter.wp.version", self.get("version")?),
            ("org.pepsoft.worldpainter.wp.build", self.get("build")?),
            ("org.pepsoft.worldpainter.timestamp", date),
        ] {
            fields.push((self.text(key), value));
        }
        self.map(fields)
    }
    fn tile<'a>(
        &mut self,
        t: &'a Tile,
        layers: &BTreeMap<Layer, Handle>,
        dimension: Handle,
        payloads: &mut TilePayloads<'a>,
        used: &mut std::collections::BTreeSet<Layer>,
    ) -> Result<Handle> {
        let (min, max) = t.build_limits();
        let tall = max - min > 256;
        let [height, water] = t.elevation_arrays();
        let terrain = payloads.array(self, ArrayView::Bytes(t.terrain_ordinals()))?;
        let height = payloads.array(self, height)?;
        let water = payloads.array(self, water)?;
        let mut bits = vec![];
        let mut data = vec![];
        for (layer, bytes) in t.packed_layers() {
            if layer.empty_buffer(bytes) {
                payloads
                    .cleanup
                    .0
                    .entry(dimension)
                    .or_default()
                    .push((t.x, t.y, layer));
                continue;
            }
            used.insert(layer);
            let key = match layer.id {
                LayerId::Project(_) => *layers.get(&layer).ok_or("missing custom layer")?,
                LayerId::Builtin(name) => {
                    let class = match name {
                        "Category" => "GardenCategory",
                        "Pine" => "PineForest",
                        "Deciduous" => "DeciduousForest",
                        "Swamp" => "SwampLand",
                        _ => name,
                    };
                    self.get(&format!("layer.{class}"))?
                }
            };
            match layer.size {
                DataSize::Bit | DataSize::BitPerChunk => {
                    let array = payloads.array(self, ArrayView::BitSet(bytes))?;
                    bits.push((
                        key,
                        self.object("java.util.BitSet", &[("bits", Ref(array))])?,
                    ));
                }
                _ => data.push((key, payloads.array(self, ArrayView::Bytes(bytes))?)),
            }
        }
        let data = self.map(data)?;
        let bits = self.map(bits)?;
        self.object(
            "org.pepsoft.worldpainter.Tile",
            &[
                ("x", Number(t.x.into())),
                ("y", Number(t.y.into())),
                ("minHeight", Number(min.into())),
                ("maxHeight", Number(max.into())),
                ("tall", Number(tall.into())),
                ("terrain", Ref(terrain)),
                ("seeds", Ref(t.seeds)),
                (
                    if tall { "tallHeightMap" } else { "heightMap" },
                    Ref(height),
                ),
                (
                    if tall { "tallWaterLevel" } else { "waterLevel" },
                    Ref(water),
                ),
                ("layerData", Ref(data)),
                ("bitLayerData", Ref(bits)),
            ],
        )
    }
    fn import_factory(
        &mut self,
        project: &ProjectDimension,
        water: i32,
        configured: Handle,
    ) -> Result<Handle> {
        let d = &project.dimension;
        let (min, max) = d.build_limits();
        let seed = d.seed();
        let factory = self.get("factory")?;

        for (k, v) in [
            ("seed", seed),
            ("minHeight", min.into()),
            ("maxHeight", max.into()),
        ] {
            self.s.set_field(factory, k, Number(v))?;
        }
        let sum = self.s.reference(factory, "heightMap");
        let children = self
            .s
            .elements(self.s.reference(sum, "children"))
            .collect::<Vec<_>>();
        for child in children {
            self.s.set_field(child, "seed", Number(seed))?;
            let noise = self.s.reference(child, "perlinNoise");
            if noise != Handle::default() {
                let fast = self.s.reference(noise, "fastPerlin");
                let pairs = self.array(b'S', PerlinNoise::new(seed).permutation_pairs())?;
                self.s.set_field(fast, "permPair", Ref(pairs))?;
                self.s.set_field(noise, "seed", Number(seed))?;
            }
        }
        if configured != Handle::default() {
            self.s.set_field(factory, "theme", Ref(configured))?;
            return Ok(factory);
        }
        let theme = self.s.reference(factory, "theme");
        for (k, v) in [
            ("seed", seed),
            ("minHeight", min.into()),
            ("maxHeight", max.into()),
            ("waterHeight", water.into()),
        ] {
            self.s.set_field(theme, k, Number(v))?;
        }
        let factor = max.min(320) as f32 / 128.;
        let line = |n: f32| water.saturating_add((n * factor) as i32);
        let ranges = BTreeMap::from([
            (min - 1, self.get("GRASS")?),
            (line(32.), self.get("PERMADIRT")?),
            (line(48.), self.get("STONE_MIX")?),
            (line(80.), self.get("DEEP_SNOW")?),
        ]);
        let table = (min..max)
            .map(|z| *ranges.range(..z).next_back().unwrap().1)
            .collect();
        let table = self.objects("[Lorg.pepsoft.worldpainter.Terrain;", table)?;
        let mut entries = vec![];
        for (z, t) in ranges {
            entries.push((
                self.object("java.lang.Integer", &[("value", Number(z.into()))])?,
                t,
            ));
        }
        let map = self.tree_map(entries)?;
        self.s.set_field(theme, "terrainRanges", Ref(map))?;
        self.s.set_field(theme, "terrainRangesTable", Ref(table))?;
        let frost = line(64.);
        for (filter, _) in self.s.entries(self.s.reference(theme, "layerMap"))? {
            super::import_theme::set_height_filter(
                &mut self.s,
                filter,
                min,
                max,
                frost,
                max,
                true,
            )?;
        }
        Ok(factory)
    }
}

impl Graph {
    fn dimension<'a>(
        &mut self,
        world: Handle,
        p: &'a ProjectDimension,
        payloads: &mut TilePayloads<'a>,
        spawn: Handle,
        layers: &BTreeMap<Layer, Handle>,
    ) -> Result<Handle> {
        let h = p.source;
        let d = &p.dimension;
        let imported = self.synthetic(h);
        let mut tiles = Vec::new();
        let mut used = std::collections::BTreeSet::new();
        let (mut lx, mut hx, mut ly, mut hy) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        for (x, y) in d.ordered_tiles() {
            let t = d.tile(x, y).ok_or("missing tile in dimension order")?;
            lx = lx.min(t.x);
            hx = hx.max(t.x);
            ly = ly.min(t.y);
            hy = hy.max(t.y);
            let position = self.point([t.x, t.y])?;
            tiles.push((position, self.tile(t, layers, h, payloads, &mut used)?));
        }
        let tiles = self.map(tiles)?;
        for (k, v) in [
            ("lowestX", lx),
            ("highestX", hx),
            ("lowestY", ly),
            ("highestY", hy),
            ("ceilingHeight", p.ceiling_height),
        ] {
            self.s.set_field(h, k, Number(v.into()))?;
        }
        self.s.set_field(h, "tiles", Ref(tiles))?;
        self.s.set_field(h, "world", Ref(world))?;
        self.s
            .set_field(h, "minecraftSeed", Number(p.minecraft_seed))?;
        self.s
            .set_field(h, "bottomless", Number(d.bottomless.into()))?;
        self.s.set_field(h, "populate", Number(d.populate.into()))?;
        let mut custom = self.s.list(self.s.reference(h, "customLayers"))?;
        if self.s.int(h, "scriptPalette", 0) == 0 {
            for key in used {
                if let LayerId::Project(_) = key.id {
                    let layer = layers[&key];
                    if !custom.contains(&layer) {
                        custom.push(layer);
                    }
                }
            }
        }
        let custom = self.list(custom)?;
        self.s.set_field(h, "customLayers", Ref(custom))?;
        let mut factory = self.s.reference(h, "tileFactory");
        if imported && factory == Handle::default() {
            factory = self.import_factory(
                p,
                self.s.int(h, "importWaterHeight", 62),
                self.s.reference(h, "importTheme"),
            )?;
        }
        let theme = self.s.reference(factory, "theme");
        if self.s.int(theme, "resizedRanges", 0) != 0 {
            let entries = self.s.entries(self.s.reference(theme, "terrainRanges"))?;
            let ranges = self.tree_map(entries)?;
            self.s.set_field(theme, "terrainRanges", Ref(ranges))?;
        }
        if imported {
            let mut name = self.s.reference(h, "name");
            if name == Handle::default() {
                name = self.text("Surface");
            }
            let attributes = match self.s.reference(h, "managedAttributes") {
                a if a == Handle::default() => self.map(vec![])?,
                a => a,
            };
            let overlays = match self.s.reference(h, "overlays") {
                a if a == Handle::default() => self.list(vec![])?,
                a => a,
            };
            if self.s.reference(h, "lastViewPosition") == Handle::default() {
                self.s.set_field(h, "lastViewPosition", Ref(spawn))?;
            }
            let anchor = match self.s.reference(h, "anchor") {
                a if a == Handle::default() => self.get("surface")?,
                a => a,
            };
            for (key, relative) in [
                ("topLayerAnchor", d.top_relative),
                ("subsurfaceLayerAnchor", d.subsurface_relative),
            ] {
                let anchor = self.get(if relative { "terrainAnchor" } else { "bedrock" })?;
                self.s.set_field(h, key, Ref(anchor))?;
            }
            for (k, v) in [
                ("tileFactory", factory),
                ("name", name),
                ("managedAttributes", attributes),
                ("overlays", overlays),
                ("anchor", anchor),
            ] {
                self.s.set_field(h, k, Ref(v))?;
            }
            for (k, default) in [
                ("generator", "generator"),
                ("subsurfaceMaterial", "subsurface"),
            ] {
                if k == "generator"
                    && (self.s.int(h, "scriptDimension", 0) != 0
                        || self.s.int(h, "scriptGenerator", 0) != 0)
                {
                    continue;
                }
                if self.s.reference(h, k) == Handle::default() {
                    self.s.set_field(h, k, Ref(self.get(default)?))?;
                }
            }
            self.s.set_field(h, "biomesConverted", Number(1))?;
            if self.s.field(h, "scale").is_none() {
                self.s.set_field(h, "scale", Float(1.))?;
            }
            self.s.set_field(h, "overlayScale", Float(1.))?;
            self.s.set_field(h, "overlayTransparency", Float(0.5))?;
            let mut settings = self.s.entries(self.s.reference(h, "layerSettings"))?;
            let mut frost = false;
            for (key, v) in &mut settings {
                match self.s.class_name(*key) {
                    Some("org.pepsoft.worldpainter.layers.Frost") => frost = true,
                    Some("org.pepsoft.worldpainter.layers.Resources") => {
                        if let Some(level) = self.s.number(h, "importResourcesMinimumLevel") {
                            *v = self.s.copy_object(*v)?;
                            self.s.set_field(*v, "minimumLevel", Number(level))?;
                        }
                    }
                    _ => {}
                }
            }
            if !frost && self.s.int(h, "importFlatSnow", 0) != 0 {
                settings.push((self.get("layer.Frost")?, self.get("flatSnow")?));
            }
            let settings = self.map(settings)?;
            self.s.set_field(h, "layerSettings", Ref(settings))?;
        }
        Ok(self.s.reference(h, "anchor"))
    }
}

impl World2 {
    pub fn save(&self, out: impl Write) -> Result<()> {
        self.save_with_history(out, None)
    }
    pub fn save_with_history(
        &self,
        out: impl Write,
        history: Option<&[serde_json::Value]>,
    ) -> Result<()> {
        self.save_with_script_state(out, history, None)
    }
    pub fn save_with_script_state(
        &self,
        out: impl Write,
        history: Option<&[serde_json::Value]>,
        material: Option<&mut dyn FnMut(usize) -> Result<Option<Vec<u8>>>>,
    ) -> Result<()> {
        self.save_with_cleanup(out, history, material).map(drop)
    }
    /// Apply the returned cleanup to this world immediately after publication,
    /// before handing control back to the script.
    pub fn save_with_cleanup(
        &self,
        out: impl Write,
        history: Option<&[serde_json::Value]>,
        material: Option<&mut dyn FnMut(usize) -> Result<Option<Vec<u8>>>>,
    ) -> Result<SaveCleanup> {
        self.write_project(out, history, material, false)
    }
    pub fn write_project(
        &self,
        out: impl Write,
        history: Option<&[serde_json::Value]>,
        mut material: Option<&mut dyn FnMut(usize) -> Result<Option<Vec<u8>>>>,
        compartmentalised: bool,
    ) -> Result<SaveCleanup> {
        self.check_factory_save()?;
        let source = self.source;
        if self.stream.legacy_world(source) {
            return Err("pre-World2 projects require migration before saving".into());
        }
        let dims: HashSet<_> = self.dimensions.values().map(|d| d.source).collect();
        let layers = self.layers.values().copied().collect::<BTreeMap<_, _>>();
        let mut roots = vec![source];
        roots.extend(&dims);
        roots.extend(layers.values());
        roots.extend(
            self.dimensions
                .values()
                .flat_map(|p| p.dimension.tiles())
                .map(|t| t.seeds)
                .filter(|h| *h != Handle::default()),
        );
        let mut graph = Graph::new(&self.stream, roots, &dims)?;
        if let Some(items) = history {
            graph.apply_history(source, items)?;
        }
        let name = graph.text(&self.name);
        let spawn = graph.point(self.spawn)?;
        let metadata = graph.metadata(name)?;
        graph.s.set_field(source, "name", Ref(name))?;
        graph.s.set_field(source, "spawnPoint", Ref(spawn))?;
        if graph.synthetic(source) {
            let platform = graph.s.reference(source, "platform");
            let id = graph
                .s
                .string_field(platform, "id")
                .ok_or("missing platform id")?;
            let platform = graph.get(id)?;
            graph.s.set_field(source, "platform", Ref(platform))?;
            if graph.s.reference(source, "upIs") == Handle::default() {
                graph
                    .s
                    .set_field(source, "upIs", Ref(graph.get("north")?))?;
            }
            if graph.s.reference(source, "borderSettings") == Handle::default() {
                graph
                    .s
                    .set_field(source, "borderSettings", Ref(graph.get("border")?))?;
            }
            if graph.s.reference(source, "gameTypeObj") == Handle::default() {
                graph
                    .s
                    .set_field(source, "gameTypeObj", Ref(graph.get("survival")?))?;
            }
            for (k, v) in [
                ("difficulty", 2),
                ("allowMerging", 1),
                ("dontAskToConvertToAnvil", 1),
                ("biomeAlgorithm", -1),
            ] {
                if graph.s.field(source, k).is_none() {
                    graph.s.set_field(source, k, Number(v))?;
                }
            }
        }
        if graph.s.reference(source, "mixedMaterials") == Handle::default()
            && graph.s.int(source, "wpVersion", 0) >= 1
        {
            let materials = graph.objects(MATERIALS, vec![Handle::default(); 96])?;
            graph
                .s
                .set_field(source, "mixedMaterials", Ref(materials))?;
        }
        let mut payloads = TilePayloads::default();
        let mut anchors = vec![];
        for p in self.dimensions.values() {
            let anchor = graph.dimension(source, p, &mut payloads, spawn, &layers)?;
            anchors.push((anchor, p.source));
        }
        if graph.s.int(source, "wpVersion", 0) >= 10 {
            let map = graph.map(anchors)?;
            graph.s.set_field(source, "dimensionsByAnchor", Ref(map))?;
        }
        let roots = [metadata, source];
        graph.complete(&roots)?;
        let mut slots = HashMap::new();
        for &h in layers.values() {
            if graph.s.class_name(h) == Some("org.pepsoft.worldpainter.layers.CombinedLayer")
                && !graph.synthetic(h)
            {
                let slot = graph
                    .s
                    .string_field(h, "terrain")
                    .and_then(|name| name.strip_prefix("CUSTOM_"))
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1));
                // CombinedLayer.writeObject uses Terrain's static registry,
                // which can differ from World2's installed custom slots.
                let payload = if let Some(i) = slot {
                    if let Some(ref mut get) = material {
                        let value = match slots.entry(i) {
                            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                let v = match get(i)? {
                                    Some(bytes) => *graph
                                        .s
                                        .read_part(GzDecoder::new(bytes.as_slice()))?
                                        .first()
                                        .ok_or("empty material")?,
                                    None => Handle::default(),
                                };
                                *e.insert(v)
                            }
                        };
                        Some(value)
                    } else {
                        Some(
                            graph
                                .s
                                .elements(graph.s.reference(source, "mixedMaterials"))
                                .nth(i)
                                .unwrap_or_default(),
                        )
                    }
                } else {
                    None
                };
                graph.combined_terrain(h, payload)?;
            }
        }
        if compartmentalised {
            graph.write_archive(self, &payloads, out)?;
            return Ok(payloads.cleanup);
        }
        let mut gzip = GzEncoder::new(out, Compression::default());
        graph
            .s
            .write_with_arrays(&mut gzip, &roots, &payloads.arrays)?;
        gzip.finish()?;
        Ok(payloads.cleanup)
    }
}

// Height imports normally defer creating the SDK factory graph until save.
// Make it live on first script access, keeping existing theme layer handles.
impl World2 {
    pub fn script_factory(&mut self, anchor: &Anchor) -> Result<Handle> {
        let p = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        let s = &mut self.stream;
        let existing = s.reference(p.source, "tileFactory");
        if existing != Handle::default() {
            return Ok(existing);
        }
        let Some(water) = s.number(p.source, "importWaterHeight") else {
            return Ok(existing);
        };
        let mut graph = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let root = graph.import_factory(p, water as i32, Handle::default())?;
        let factory = s.import_graph(&graph.s, root)?;
        if let Some(lava) = s.number(p.source, "scriptLava") {
            s.set_field(factory, "floodWithLava", Number(lava))?;
        }
        let configured = s.reference(p.source, "importTheme");
        if configured != Handle::default() {
            s.set_field(factory, "theme", Ref(configured))?;
        }
        s.set_field(p.source, "tileFactory", Ref(factory))?;
        Ok(factory)
    }
}
