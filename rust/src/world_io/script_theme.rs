// SPDX-License-Identifier: GPL-3.0-or-later
//! SimpleTheme settings exchanged with scripts. Layer IDs are resolved in
//! the destination world before building the serialized theme graph.
use super::*;
use crate::object_stream::{
    schema::Graph,
    Field::{Number, Ref},
};
use serde::Deserialize;
use serde_json::{json, Value};
const SIMPLE: &str = "org.pepsoft.worldpainter.themes.SimpleTheme";
const FILTER: &str = "org.pepsoft.worldpainter.themes.HeightFilter";

#[derive(Deserialize)]
pub struct SimpleTheme {
    seed: String,
    water: i32,
    min: i32,
    max: i32,
    randomise: bool,
    beaches: bool,
    ranges: Option<Vec<(i32, String)>>,
    table: Option<Vec<String>>,
    layers: Option<Vec<(Option<(i32, i32, bool)>, usize)>>,
    discrete: Option<Vec<(usize, i32)>>,
}
impl SimpleTheme {
    pub fn layer_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.layers
            .iter()
            .flatten()
            .map(|p| p.1)
            .chain(self.discrete.iter().flatten().map(|p| p.0))
    }
}

impl Stream {
    pub fn read_simple_theme(
        &self,
        h: Handle,
        mut layer: impl FnMut(Handle) -> Result<Value>,
    ) -> Result<Value> {
        if h == Handle::default() {
            return Ok(Value::Null);
        }
        if self.class_name(h) != Some(SIMPLE) {
            return Err("expected SimpleTheme".into());
        }
        let terrain = |t| self.text(t).unwrap_or("BARE_GRASS");
        let mut result = json!({"seed":self.number(h,"seed").unwrap_or(0).to_string(),
            "water":self.int(h,"waterHeight",62),"min":self.int(h,"minHeight",0),"max":self.int(h,"maxHeight",256),
            "randomise":self.int(h,"randomise",0)!=0,"beaches":self.int(h,"beaches",0)!=0});
        let ranges = self.reference(h, "terrainRanges");
        if ranges != Handle::default() {
            result["ranges"] = json!(self
                .entries(ranges)?
                .into_iter()
                .map(|(z, t)| (self.int(z, "value", 0), terrain(t)))
                .collect::<Vec<_>>());
        } else {
            result["table"] = json!(self
                .elements(self.reference(h, "terrainRangesTable"))
                .map(terrain)
                .collect::<Vec<_>>());
        }
        let layers = self.reference(h, "layerMap");
        if layers != Handle::default() {
            let mut rows = vec![];
            for (f, l) in self.entries(layers)? {
                let filter = if self.class_name(f) == Some(FILTER) {
                    json!([
                        self.int(f, "startHeight", 0),
                        self.int(f, "stopHeight", 0),
                        self.int(f, "feather", 0) != 0
                    ])
                } else if self.is_everywhere_filter(f) {
                    Value::Null
                } else {
                    return Err(format!("unsupported theme filter {:?}", self.class_name(f)).into());
                };
                rows.push(json!([filter, layer(l)?]));
            }
            result["layers"] = Value::Array(rows);
        }
        let discrete = self.reference(h, "discreteValues");
        if discrete != Handle::default() {
            let mut rows = vec![];
            for (l, v) in self.entries(discrete)? {
                rows.push(json!([layer(l)?, self.int(v, "value", 0)]));
            }
            result["discrete"] = Value::Array(rows);
        }
        Ok(result)
    }
    pub(crate) fn is_everywhere_filter(&self, h: Handle) -> bool {
        self.class_name(h) == Some("java.lang.invoke.SerializedLambda")
            && self.string_field(h, "implClass") == Some("org/pepsoft/worldpainter/themes/Filter")
            && self.string_field(h, "functionalInterfaceMethodName") == Some("getLevel")
            && self.string_field(h, "implMethodSignature") == Some("(IIII)I")
    }
}

impl World2 {
    pub fn build_simple_theme(
        &mut self,
        settings: SimpleTheme,
        keys: &HashMap<usize, Layer>,
    ) -> Result<Handle> {
        let mut members = HashMap::new();
        for (&id, &key) in keys {
            members.insert(id, self.member_handle(key)?);
        }
        let s = &mut self.stream;
        let SimpleTheme {
            min,
            max,
            water,
            seed,
            randomise,
            beaches,
            ranges,
            table,
            layers,
            discrete,
        } = settings;
        if min >= max || max as i64 - min as i64 > 65536 {
            return Err("invalid theme height range".into());
        }
        let sdk = Graph::new(&Stream::empty(), vec![], &Default::default())?;
        let class = s.import_graph(&sdk.s, sdk.get("org.pepsoft.worldpainter.Terrain")?)?;
        let Node::Class(descriptor) = *s.node(class) else {
            return Err("missing Terrain enum".into());
        };
        let mut terrains = HashMap::new();
        let mut resolve = |s: &mut Stream, name: String| -> Result<Handle> {
            if Terrain::from_enum_name(&name).is_none() {
                return Err(format!("unknown terrain {name}").into());
            }
            Ok(*terrains.entry(name).or_insert_with_key(|key| {
                let name = s.text_node(key);
                s.append_node(Node::Enum(descriptor, name))
            }))
        };
        let mut ranges_node = Handle::default();
        let values: Vec<_> = if let Some(entries) = ranges {
            let mut bands = BTreeMap::new();
            for (z, name) in entries {
                bands.insert(z, resolve(s, name)?);
            }
            if bands.first_key_value().is_none_or(|(k, _)| *k >= min) {
                return Err("missing first terrain band".into());
            }
            let values = (min..max)
                .map(|z| *bands.range(..z).next_back().unwrap().1)
                .collect();
            let entries = bands
                .into_iter()
                .map(|(z, t)| (s.boxed_int(z), t))
                .collect();
            ranges_node = s.map_node(entries);
            values
        } else {
            let table = table.ok_or("missing terrain table")?;
            if table.len() != (max - min) as usize {
                return Err("invalid terrain table length".into());
            }
            table
                .into_iter()
                .map(|name| resolve(s, name))
                .collect::<Result<_>>()?
        };
        let table = s.append_node(Node::Objects(values, Handle::default()));
        let mut layer_map = Handle::default();
        if let Some(rows) = layers {
            let mut entries = vec![];
            for (filter, id) in rows {
                let f = if let Some((start, stop, feather)) = filter {
                    let f = s.object(FILTER, &[]);
                    super::import_theme::set_height_filter(s, f, min, max, start, stop, feather)?;
                    f
                } else {
                    s.import_graph(&sdk.s, sdk.get("everywhere")?)?
                };
                entries.push((f, *members.get(&id).ok_or("unknown layer")?));
            }
            layer_map = s.map_node(entries);
        }
        let mut discrete_values = Handle::default();
        if let Some(rows) = discrete {
            let mut entries = vec![];
            for (id, v) in rows {
                entries.push((
                    *members.get(&id).ok_or("unknown discrete layer")?,
                    s.boxed_int(v),
                ));
            }
            discrete_values = s.map_node(entries);
        }
        Ok(s.object(
            SIMPLE,
            &[
                ("seed", Number(seed.parse()?)),
                ("minHeight", Number(min.into())),
                ("maxHeight", Number(max.into())),
                ("waterHeight", Number(water.into())),
                ("randomise", Number(randomise.into())),
                ("beaches", Number(beaches.into())),
                ("terrainRanges", Ref(ranges_node)),
                (
                    "resizedRanges",
                    Number((ranges_node != Handle::default()).into()),
                ),
                ("terrainRangesTable", Ref(table)),
                ("layerMap", Ref(layer_map)),
                ("discreteValues", Ref(discrete_values)),
            ],
        ))
    }
}

impl World2 {
    pub fn factory_theme_data(&mut self, factory: Handle) -> Result<(Value, Vec<Layer>)> {
        let s = &self.stream;
        let h = crate::master::factory_theme(s, factory);
        let mut keys = vec![];
        let data = s.read_simple_theme(h, |node| {
            let key = layer(s, node, &mut self.layers)?;
            keys.push(key);
            Ok(json!(keys.len() - 1))
        })?;
        Ok((data, keys))
    }

    pub fn set_factory_theme(&mut self, factory: Handle, theme: Handle) -> Result<()> {
        self.stream.set_field(factory, "theme", Ref(theme))
    }

    pub fn factory_heights(&self, factory: Handle) -> Result<crate::Heights> {
        crate::master::heights::Heights::from_factory(&self.stream, factory, None)
            .ok_or_else(|| "unsupported tile factory height map".into())
    }

    pub fn seed_factory(&mut self, factory: Handle, seed: i64) -> Result<()> {
        let s = &mut self.stream;
        let mut todo = vec![s.reference(factory, "heightMap")];
        let mut seen = std::collections::HashSet::new();
        while let Some(map) = todo.pop() {
            if map == Handle::default() || !seen.insert(map) {
                continue;
            }
            todo.extend(s.elements(s.reference(map, "children")));
            for name in ["heightMap1", "heightMap2", "heightMap3", "baseHeightMap"] {
                todo.push(s.reference(map, name));
            }
            // Delegating maps propagate to their children. NoiseHeightMap only
            // reseeds its generator if the AbstractHeightMap seed changed.
            if s.number(map, "seed") == Some(seed) {
                continue;
            }
            s.set_field(map, "seed", Number(seed))?;
            let noise = s.reference(map, "perlinNoise");
            if noise != Handle::default() {
                let actual = seed.wrapping_add(s.number(map, "seedOffset").unwrap_or(0));
                s.set_field(noise, "seed", Number(actual))?;
                let fast = s.reference(noise, "fastPerlin");
                let pairs = s.reference(fast, "permPair");
                if let Node::PrimitiveArray(b'S', _, desc) = *s.node(pairs) {
                    let bytes = crate::perlin::PerlinNoise::new(actual).permutation_pairs();
                    let array = s.append_node(Node::PrimitiveArray(b'S', bytes, desc));
                    s.set_field(fast, "permPair", Ref(array))?;
                }
            }
        }
        s.set_field(factory, "seed", Number(seed))
    }
}
