// SPDX-License-Identifier: GPL-3.0-or-later
//! Material.findSpec and derived flags. Resolve once per palette entry.
mod custom;
pub use custom::CustomMaterials;
use std::{collections::HashMap, sync::OnceLock};
#[derive(Clone, Copy, Default)]
pub struct Properties {
    pub(crate) vertical: Option<&'static str>,
    pub(crate) horizontal: Option<&'static str>,
    pub air: bool,
    pub empty: bool,
    pub leaf: bool,
    pub sustains_leaves: bool,
    pub connecting: bool,
    pub opacity: u8,
    pub receives_light: bool,
    pub terrain: bool,
    pub(crate) deepslate: bool,
    pub insubstantial: bool,
    pub very_insubstantial: bool,
    pub resource: bool,
    pub tile_entity: bool,
    pub tree_related: bool,
    pub vegetation: bool,
    pub block_light: u8,
    pub natural: bool,
    pub watery: bool,
    pub contains_water: bool,
    pub water: bool,
    pub any_water: bool,
    pub lava: bool,
    /// Material.hasProperty uses the definition, even for states omitting a value.
    pub waterloggable: bool,
    /// None means the definition has no snowy descriptor.
    pub snowy: Option<bool>,
    pub zero_layers: bool,
}
pub(crate) struct Spec {
    selector: &'static str,
    flags: Properties,
    pub descriptors: &'static str,
    pub tile_entity_id: Option<&'static str>,
    pub colour: Option<i32>,
}
type Specs = HashMap<&'static str, Vec<Spec>>;
pub(crate) fn specification(name: &str, fields: &str) -> Option<&'static Spec> {
    find_spec(database().specs.get(name)?, fields)
}
fn find_spec<'a>(rows: &'a [Spec], fields: &str) -> Option<&'a Spec> {
    rows.iter()
        .find(|row| rows.len() == 1 || matches_selector(row.selector, fields))
}
#[derive(Default)]
struct Database {
    specs: Specs,
    entities: HashMap<&'static str, Vec<&'static str>>,
}
pub(crate) fn entity_blocks(id: &str) -> Option<&'static [&'static str]> {
    database().entities.get(id).map(Vec::as_slice)
}
fn database() -> &'static Database {
    static SPECS: OnceLock<Database> = OnceLock::new();
    SPECS.get_or_init(|| {
        let mut db = Database::default();
        for row in include_str!(
            "../../WorldPainter/WPCore/src/main/resources/org/pepsoft/minecraft/mc-materials.csv"
        )
        .lines()
        .skip(1)
        .filter(|r| !r.is_empty())
        {
            let mut quoted = false;
            let fields: Vec<_> = row
                .split(|c| {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    c == ',' && !quoted
                })
                .map(|s| s.trim_matches('"'))
                .collect();
            let name = fields[0].strip_prefix("minecraft:").unwrap_or(fields[0]);
            let flag = |i: usize| fields[i] == "true";
            let declares = |name: &str| {
                fields[2]
                    .split(',')
                    .any(|d| d.split_once(':').is_some_and(|(key, _)| key == name))
            };
            let p = Properties {
                waterloggable: declares("waterlogged"),
                snowy: declares("snowy").then_some(false),
                opacity: fields[3].parse().unwrap_or(0),
                receives_light: flag(4),
                terrain: flag(5),
                insubstantial: flag(6),
                very_insubstantial: flag(7),
                resource: flag(8),
                tile_entity: flag(9),
                tree_related: flag(11),
                vegetation: flag(12),
                block_light: fields[13].parse().unwrap_or(0),
                natural: flag(14),
                watery: flag(15),
                ..Default::default()
            };
            if !fields[10].is_empty() {
                db.entities.entry(fields[10]).or_default().push(name);
            }
            db.specs.entry(name).or_default().push(Spec {
                selector: fields[1],
                flags: p,
                descriptors: fields[2],
                tile_entity_id: (!fields[10].is_empty()).then_some(fields[10]),
                colour: fields
                    .get(16)
                    .and_then(|value| u32::from_str_radix(value, 16).ok())
                    .map(|c| c as i32),
            });
        }
        db
    })
}
fn matches_selector(selector: &str, props: &str) -> bool {
    !selector.is_empty()
        && selector.split(',').all(|condition| {
            props
                .split(',')
                .any(|pair| pair == condition || pair.split('=').next() == Some(condition))
        })
}
impl Properties {
    fn guess(name: &str) -> Self {
        let simple = name.rsplit(':').next().unwrap();
        let receives_light = simple.ends_with("_slab") || simple.ends_with("_stairs");
        // Material.guessOpacity and guessResource inspect the full
        // namespaced id, but log, wood and stem checks are suffixes.
        let opaque = receives_light
            || name.contains("block")
            || name.contains("bricks")
            || ["_log", "_wood", "_stem", "_hyphea"]
                .iter()
                .any(|s| name.ends_with(s));
        Self {
            opacity: if opaque {
                15
            } else if name.contains("leaves") {
                1
            } else {
                0
            },
            receives_light,
            resource: name.contains("ore"),
            tree_related: ["_log", "_wood", "_stem", "_hyphea", "_leaves", "_sapling"]
                .iter()
                .any(|s| simple.ends_with(s)),
            ..Default::default()
        }
    }
    pub fn resolve(state: &str) -> Self {
        Self::resolve_with(state, None)
    }
    fn resolve_with(state: &str, custom: Option<&CustomMaterials>) -> Self {
        let (name, props) = state.split_once('[').unwrap_or((state, ""));
        let props = props.trim_end_matches(']');
        let simple = name.rsplit(':').next().unwrap();
        let builtin = database().specs.get(name);
        let mut p = custom
            .and_then(|db| db.lookup(name, props, builtin.is_some()))
            .or_else(|| find_spec(builtin?, props).map(|row| row.flags))
            .unwrap_or_else(|| Self::guess(name));
        let has = |value: &str| props.split(',').any(|v| v == value);
        let zero_or_absent = |key: &str| {
            props
                .split(',')
                .find_map(|pair| pair.strip_prefix(key))
                .is_none_or(|v| v.parse::<i32>() == Ok(0))
        };
        p.contains_water =
            p.watery || has("waterlogged=true") || (name == "water" && zero_or_absent("level="));
        p.deepslate = name == "deepslate";
        p.water = name == "water";
        p.any_water = p.contains_water || p.water;
        p.lava = name == "lava";
        p.zero_layers = zero_or_absent("layers=");
        p.snowy = p.snowy.map(|_| has("snowy=true"));
        p.air = matches!(name, "air" | "cave_air" | "void_air");
        p.empty = p.air || name == "light";
        p.leaf = simple.ends_with("_leaves");
        // As with the Nether constants below, MC_IRON_BARS includes
        // the namespace and cannot equal Material.simpleName.
        p.connecting = simple.ends_with("_fence") || simple.ends_with("glass_pane");
        // Material compares simpleName with namespaced Nether constants,
        // so only the suffix checks can succeed for a valid block name.
        p.sustains_leaves = simple.ends_with("_log") || simple.ends_with("_wood");
        p
    }
}
