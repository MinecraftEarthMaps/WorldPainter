// SPDX-License-Identifier: GPL-3.0-or-later
//! Bo2Object.load and Bo3Object.load. Keep blocks sparse, with their
//! original coordinates, so origin and script placement offset can differ.
use super::*;
use crate::objects::Point;
use fastnbt::Value;
use std::{
    io::{BufReader, Read},
    path::Path,
    sync::LazyLock,
};

const BO2: &str = "org.pepsoft.worldpainter.layers.bo2.Bo2Object";
const BO3: &str = "org.pepsoft.worldpainter.layers.bo2.Bo3Object";
const SPEC2: &str = "org.pepsoft.worldpainter.layers.bo2.Bo2BlockSpec";
const SPEC3: &str = "org.pepsoft.worldpainter.layers.bo2.Bo3BlockSpec";

#[derive(Default)]
struct Model {
    properties: BTreeMap<String, String>,
    blocks: HashMap<Point, Spec>,
    order: Vec<Point>,
}
impl Model {
    fn put(&mut self, p: Point, spec: Spec) {
        if self.blocks.insert(p, spec).is_none() {
            self.order.push(p);
        }
    }
    // javax.vecmath.Tuple3i.hashCode followed by HashMap.spread.
    // Stable sorting retains insertion order within ordinary bucket chains.
    fn order_blocks(&mut self) {
        let capacity = (self.blocks.len() * 4)
            .div_ceil(3)
            .max(16)
            .next_power_of_two();
        self.order.sort_by_key(|p| {
            let bits = p.iter().fold(1i64, |a, &b| 31 * a + i64::from(b));
            let hash = (bits ^ (bits >> 32)) as u32;
            ((hash ^ (hash >> 16)) as usize) & (capacity - 1)
        });
    }
}
struct Spec {
    id: i32,
    data: i32,
    branch: Option<[i32; 2]>,
    tile: Option<Value>,
}
fn bo2(text: &str) -> Result<Model> {
    let mut model = Model::default();
    let mut metadata = false;
    let mut data = false;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if metadata {
            if line == "[DATA]" {
                data = true;
                metadata = false;
                continue;
            }
            let (k, v) = line.split_once('=').ok_or("invalid BO2 metadata")?;
            model.properties.insert(k.trim().into(), v.trim().into());
        } else if data {
            let (coords, spec) = line.split_once(':').ok_or("missing BO2 block")?;
            let (x, yz) = coords.split_once(',').ok_or("missing BO2 y")?;
            let (y, z) = yz.split_once(',').ok_or("missing BO2 z")?;
            let (id, rest) = spec.split_once('.').unwrap_or((spec, "0"));
            let (d, branch) = if let Some((d, b)) = rest.split_once('#') {
                let (a, b) = b.split_once('@').ok_or("invalid BO2 branch")?;
                (d, Some([a.parse()?, b.parse()?]))
            } else {
                (rest, None)
            };
            model.put(
                [x.parse()?, y.parse()?, z.parse()?],
                Spec {
                    id: id.parse()?,
                    data: d.parse()?,
                    branch,
                    tile: None,
                },
            );
        } else if line == "[META]" {
            metadata = true;
        }
    }
    Ok(model)
}
fn bo3_material(spec: &str) -> Result<(i32, i32)> {
    static IDS: LazyLock<HashMap<&str, i32>> = LazyLock::new(|| {
        include_str!("../../bin/wpscript/bo3.tsv")
            .lines()
            .map(|row| {
                let (key, id) = row.split_once('\t').unwrap();
                (key, id.parse().unwrap())
            })
            .collect()
    });
    let (id, data) = match spec.split_once(':') {
        Some((i, d)) => (i.trim(), d.trim().parse()?),
        None => (spec, 0),
    };
    let id = if id.starts_with(|c: char| c.is_ascii_digit()) {
        id.parse()?
    } else {
        *IDS.get(id)
            .ok_or_else(|| format!("unknown BO3 material {id}"))?
    };
    Ok((id, data))
}
fn bo3_tile(file: &Path, name: &str, [x, y, z]: Point) -> Result<Value> {
    let path = file.with_file_name(name.trim_start_matches('/'));
    let input = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut fields: HashMap<String, Value> =
        fastnbt::from_reader(GzDecoder::new(BufReader::new(input)))?;
    if fields.len() == 1 && matches!(fields.values().next(), Some(Value::Compound(_))) {
        let Value::Compound(inner) = fields.into_values().next().unwrap() else {
            unreachable!()
        };
        fields = inner;
    }
    for (key, n) in [("x", x), ("y", z), ("z", y)] {
        fields.insert(key.into(), Value::Int(n));
    }
    Ok(Value::Compound(fields))
}
fn bo3(text: &str, path: &Path) -> Result<Model> {
    let mut model = Model::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("Block") || line.starts_with("RandomBlock") {
            let (_, tail) = line.split_once('(').ok_or("missing BO3 arguments")?;
            let (args, _) = tail.rsplit_once(')').ok_or("unterminated BO3 arguments")?;
            let mut args = args.trim_end_matches(',').split(',');
            let x = args.next().ok_or("missing BO3 x")?.parse()?;
            let z = args.next().ok_or("missing BO3 z")?.parse()?;
            let y = args.next().ok_or("missing BO3 y")?.parse()?;
            let pos = [x, y, z];
            if line.starts_with("RandomBlock") {
                // WPCore's RandomBlock constructor invokes Bo2BlockSpec with
                // null material. The superclass rejects that argument.
                return Err("Bo3BlockSpec.RandomBlock: null material in Bo2BlockSpec".into());
            }
            let (id, data) = bo3_material(args.next().ok_or("missing BO3 material")?)?;
            let tile = args
                .next()
                .map(|file| bo3_tile(path, file, pos))
                .transpose()?;
            model.put(
                pos,
                Spec {
                    id,
                    data,
                    branch: None,
                    tile,
                },
            );
        } else if !["LightCheck", "Branch", "WeightedBranch"]
            .iter()
            .any(|p| line.starts_with(p))
        {
            if let Some((k, v)) = line.split_once(':') {
                model.properties.insert(k.trim().into(), v.trim().into());
            }
        }
    }
    Ok(model)
}
pub(super) fn point(s: &mut Stream, [x, y, z]: Point) -> Handle {
    s.object(
        "javax.vecmath.Point3i",
        &[
            ("x", Number(x.into())),
            ("y", Number(y.into())),
            ("z", Number(z.into())),
        ],
    )
}
impl ScriptModel {
    pub fn sparse_positions(&self) -> Result<Option<Vec<Point>>> {
        let s = &self.source;
        let h = self.root;
        if !matches!(s.class_name(h), Some(BO2 | BO3)) {
            return Ok(None);
        }
        let origin = s.reference(h, "origin");
        let positions = s
            .entries(s.reference(h, "blocks"))?
            .into_iter()
            .map(|(pos, _)| {
                ["x", "y", "z"].map(|k| s.int(pos, k, 0).wrapping_add(s.int(origin, k, 0)))
            })
            .collect();
        Ok(Some(positions))
    }
    pub fn load_bo(path: &str, reader: impl Read, third: bool) -> Result<(Self, Info)> {
        let name = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        Self::load_bo_named(Some(path), &name, reader, third)
    }
    pub fn load_bo_named(
        path: Option<&str>,
        name: &str,
        mut reader: impl Read,
        third: bool,
    ) -> Result<(Self, Info)> {
        let mut bytes = vec![];
        reader.read_to_end(&mut bytes)?;
        let text: String = bytes
            .into_iter()
            .map(|b| if b.is_ascii() { b as char } else { '\u{fffd}' })
            .collect();
        // BufferedReader.readLine accepts CR-only input in addition to LF and CRLF.
        let text = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text
        };
        let mut model = if third {
            bo3(&text, Path::new(path.ok_or("BO3 requires a file")?))?
        } else {
            bo2(&text)?
        };
        if model.blocks.is_empty() {
            return Err("no blocks found in custom object".into());
        }
        let mut s = Stream::empty();
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        let mut entries = Vec::with_capacity(model.blocks.len());
        let mut palette = HashMap::new();
        model.order_blocks();
        for pos in model.order {
            let spec = model.blocks.remove(&pos).unwrap();
            for i in 0..3 {
                min[i] = min[i].min(pos[i]);
                max[i] = max[i].max(pos[i]);
            }
            let coords = point(&mut s, pos);
            let combined = (spec.id << 4) | spec.data;
            if combined < 0 {
                return Err("negative legacy material index".into());
            }
            let material = *palette.entry(combined).or_insert_with(|| {
                s.object(
                    "org.pepsoft.minecraft.Material",
                    &[
                        ("blockType", Number((combined >> 4).into())),
                        ("data", Number((combined & 15).into())),
                    ],
                )
            });
            let branch = spec
                .branch
                .map(|b| {
                    s.append_node(Node::PrimitiveArray(
                        b'I',
                        b.into_iter().flat_map(i32::to_be_bytes).collect(),
                        Handle::default(),
                    ))
                })
                .unwrap_or_default();
            let spec_handle = s.object(
                if third { SPEC3 } else { SPEC2 },
                &[
                    ("coords", Ref(coords)),
                    ("branch", Ref(branch)),
                    ("material", Ref(material)),
                    ("blockId", Number(-1)),
                    ("data", Number(-1)),
                ],
            );
            if let Some(value) = spec.tile {
                let tag = s.jnbt_node("", &value);
                let tile = s.object("org.pepsoft.minecraft.TileEntity", &[("tag", Ref(tag))]);
                s.set_field(spec_handle, "tileEntity", Ref(tile))?;
            }
            entries.push((coords, spec_handle));
        }
        let mut size = [0; 3];
        for i in 0..3 {
            size[i] = (i64::from(max[i]) - i64::from(min[i]) + 1).try_into()?;
        }
        let dims = point(&mut s, size);
        let origin = point(&mut s, min.map(i32::wrapping_neg));
        let blocks = s.map_node(entries);
        let entries = model
            .properties
            .iter()
            .map(|(k, v)| (s.text_node(k), s.text_node(v)))
            .collect();
        let properties = s.map_node(entries);
        let name = s.text_node(name);
        let root = s.object(
            if third { BO3 } else { BO2 },
            &[
                ("name", Ref(name)),
                ("properties", Ref(properties)),
                ("blocks", Ref(blocks)),
                ("dimensions", Ref(dims)),
                ("origin", Ref(origin)),
                ("version", Number(if third { 2 } else { 3 })),
            ],
        );
        if let Some(file) = path {
            Edit::File(Some(file.into())).apply(&mut s, root)?;
        }
        if min != [0; 3] {
            Edit::Offset(Some(min)).apply(&mut s, root)?;
        }
        if third {
            if !model
                .properties
                .get("RotateRandomly")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            {
                Edit::Attribute("randomRotation".into(), Some(0)).apply(&mut s, root)?;
            }
        } else {
            for (key, value) in s.bo2_attributes(root)? {
                Edit::Attribute(key.into(), Some(value)).apply(&mut s, root)?;
            }
        }
        let mut obj = Self {
            source: s,
            root,
            bound: HashMap::new(),
            structure_cells: None,
            decoded: None,
        };
        if obj.guess_connections()? {
            Edit::Attribute("connectBlocks".into(), Some(1)).apply(&mut obj.source, root)?;
        }
        let info = obj.info()?;
        Ok((obj, info))
    }
}
