// SPDX-License-Identifier: GPL-3.0-or-later
//! MirroredObject followed by RotatedObject. Coordinates are relative to the
//! placement anchor, so the same transform also accounts for the object offset.
use super::{Object, Point};
use crate::{
    anvil::Result,
    chunk_factory::MaterialId,
    materials::NamedPalette,
    object_stream::{Handle, Stream},
    random::Random,
};
use fastnbt::Value;

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub enum Mirror {
    None,
    X,
    Y,
}
#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub struct Transform {
    pub mirror: Mirror,
    pub turns: i32,
}
const SIDES: [&str; 4] = ["north", "east", "south", "west"];
impl Transform {
    pub fn pick(o: &Object, rng: &mut Random) -> Self {
        let both = o.flag("randomRotation", true);
        let mirror = if (both || o.flag("randomMirroringOnly", false)) && rng.next(1) != 0 {
            if !both && rng.next(1) != 0 {
                Mirror::Y
            } else {
                Mirror::X
            }
        } else {
            Mirror::None
        };
        let turns = if both || o.flag("randomRotationOnly", false) {
            rng.bounded(4)
        } else {
            0
        };
        Self { mirror, turns }
    }
    pub fn block(self, local: Point, offset: Point, anchor: Point) -> Option<Point> {
        let [mut x, mut y, z] = std::array::from_fn(|i| i64::from(local[i]) + i64::from(offset[i]));
        match self.mirror {
            Mirror::X => x = -x,
            Mirror::Y => y = -y,
            _ => (),
        }
        for _ in 0..self.turns {
            (x, y) = (-y, x);
        }
        Some([
            (x + anchor[0] as i64).try_into().ok()?,
            (y + anchor[1] as i64).try_into().ok()?,
            (z + anchor[2] as i64).try_into().ok()?,
        ])
    }
    pub fn position(self, local: [f64; 3], offset: Point, anchor: Point) -> [f64; 3] {
        let [mut x, mut y, z] = std::array::from_fn(|i| local[i] + offset[i] as f64);
        match self.mirror {
            Mirror::X => x = 1. - x,
            Mirror::Y => y = 1. - y,
            _ => (),
        }
        for _ in 0..self.turns {
            (x, y) = (1. - y, x);
        }
        [
            x + anchor[0] as f64,
            y + anchor[1] as f64,
            z + anchor[2] as f64,
        ]
    }
    fn angle(self, i: i32, units: i32) -> i32 {
        let mirrored = match self.mirror {
            Mirror::X => -i,
            Mirror::Y => units / 2 - i,
            Mirror::None => i,
        };
        (mirrored + self.turns * units / 4).rem_euclid(units)
    }
    fn side(self, name: &str) -> Option<&'static str> {
        SIDES
            .iter()
            .position(|&s| s == name)
            .map(|i| SIDES[self.angle(i as i32, 4) as usize])
    }
    fn shape(self, value: &str) -> String {
        // Material only assigns orientation schemes to these exact values.
        if !matches!(
            value,
            "east_west"
                | "north_south"
                | "north_east"
                | "north_west"
                | "south_east"
                | "south_west"
                | "ascending_north"
                | "ascending_south"
                | "ascending_east"
                | "ascending_west"
                | "inner_left"
                | "inner_right"
                | "outer_left"
                | "outer_right"
        ) {
            return value.into();
        }
        if let Some(side) = value.strip_prefix("ascending_").and_then(|s| self.side(s)) {
            return format!("ascending_{side}");
        }
        if let Some((a, b)) = value.split_once('_') {
            if let (Some(a), Some(b)) = (self.side(a), self.side(b)) {
                return match (a, b) {
                    ("east", "west") | ("west", "east") => "east_west".into(),
                    ("north", "south") | ("south", "north") => "north_south".into(),
                    ("east" | "west", _) => format!("{b}_{a}"),
                    _ => format!("{a}_{b}"),
                };
            }
            if self.mirror != Mirror::None
                && matches!(a, "inner" | "outer")
                && matches!(b, "left" | "right")
            {
                return format!("{a}_{}", if b == "left" { "right" } else { "left" });
            }
        }
        value.into()
    }
    pub fn state(self, state: &str) -> String {
        self.apply_scheme(state, None)
    }

    /// Material.determineLegacyHorizontalOrientationsForMirroring/Rotating
    /// checks each independent property against all alternatives. Mirroring
    /// runs first, so rotation starts from the already mirrored material.
    fn numbered_state(self, state: &str, specified: Option<&str>) -> String {
        let mut result = state.to_owned();
        if self.mirror != Mirror::None {
            let axes = [Mirror::X, Mirror::Y].map(|mirror| Self { mirror, turns: 0 });
            result = Self { turns: 0, ..self }.legacy_step(&result, &axes, specified);
        }
        if self.turns != 0 {
            let turns = [1, 2, 3].map(|turns| Self {
                mirror: Mirror::None,
                turns,
            });
            result = Self {
                mirror: Mirror::None,
                ..self
            }
            .legacy_step(&result, &turns, specified);
        }
        result
    }
    fn legacy_step(self, state: &str, alternatives: &[Self], specified: Option<&str>) -> String {
        if let Some(s) = specified {
            if alternatives
                .iter()
                .all(|t| crate::numbered::numeric(&t.apply_scheme(state, Some(s))).is_some())
            {
                return self.apply_scheme(state, Some(s));
            }
            return state.into();
        }
        let Some((_, props)) = state.split_once('[') else {
            return state.into();
        };
        let mut result = state.to_owned();
        for scheme in [
            "north",
            "axis",
            "facing",
            "rotation",
            "shape",
            "stair_corner",
            "type",
            "hinge",
        ] {
            let property = if scheme == "stair_corner" {
                "shape"
            } else {
                scheme
            };
            if !props
                .split(',')
                .any(|field| field.split_once('=').is_some_and(|(k, _)| k == property))
            {
                continue;
            }
            let target = self.apply_scheme(&result, Some(scheme));
            if target != result
                && alternatives.iter().all(|t| {
                    crate::numbered::numeric(&t.apply_scheme(state, Some(scheme))).is_some()
                })
            {
                result = target;
            }
        }
        result
    }
    fn apply_scheme(self, state: &str, scheme: Option<&str>) -> String {
        if self.mirror == Mirror::None && self.turns == 0 {
            return state.into();
        }
        let Some((name, props)) = state.split_once('[') else {
            return state.into();
        };
        let props = props.trim_end_matches(']');
        let cardinal = SIDES
            .iter()
            .all(|s| props.split(',').any(|p| p.split('=').next() == Some(s)));
        let mut fields = Vec::new();
        for field in props.split(',') {
            let Some((key, value)) = field.split_once('=') else {
                continue;
            };
            // The four cardinal properties form a single orientation scheme.
            let group = if cardinal && SIDES.contains(&key) {
                "north"
            } else if key == "shape" && (value.starts_with("inner_") || value.starts_with("outer_"))
            {
                "stair_corner"
            } else if key == "facing" && scheme == Some("facing_asym") {
                "facing_asym"
            } else {
                key
            };
            if scheme.is_some_and(|s| s != group) {
                fields.push(field.to_owned());
                continue;
            }
            let key = if cardinal {
                self.side(key).unwrap_or(key)
            } else {
                key
            };
            let value = match key {
                "facing" if scheme == Some("facing_asym") && self.mirror != Mirror::None => {
                    // Java mirrors an asymmetric facing across the adjacent diagonal.
                    Self {
                        turns: (self.turns + 1) % 4,
                        ..self
                    }
                    .side(value)
                    .unwrap_or(value)
                    .into()
                }
                "facing" => self.side(value).unwrap_or(value).into(),
                "axis" if self.turns % 2 == 1 => match value {
                    "x" => "z",
                    "z" => "x",
                    _ => value,
                }
                .into(),
                "rotation" => value
                    .parse::<i32>()
                    .ok()
                    .filter(|i| (0..16).contains(i) && i.to_string() == value)
                    .map(|i| self.angle(i, 16).to_string())
                    .unwrap_or_else(|| value.into()),
                "shape" => self.shape(value),
                "type" | "hinge" if self.mirror != Mirror::None => match value {
                    "left" => "right",
                    "right" => "left",
                    _ => value,
                }
                .into(),
                _ => value.into(),
            };
            fields.push(format!("{key}={value}"));
        }
        fields.sort_unstable();
        format!("{name}[{}]", fields.join(","))
    }
    pub fn entity(self, tag: &mut Value) {
        // MirroredObject and RotatedObject are only wrapped when a
        // transform was selected. Preserve an unmodified negative yaw.
        if self.mirror == Mirror::None && self.turns == 0 {
            return;
        }
        let Value::Compound(fields) = tag else { return };
        let rotation = fields
            .entry("Rotation".to_owned())
            .or_insert_with(|| Value::List(vec![Value::Float(0.); 2]));
        if let Value::List(rot) = rotation {
            if let Some(Value::Float(yaw)) = rot.first_mut() {
                *yaw = match self.mirror {
                    Mirror::X => (-*yaw).rem_euclid(360.),
                    Mirror::Y => (180. - *yaw).rem_euclid(360.),
                    Mirror::None => *yaw,
                };
                if self.turns != 0 {
                    *yaw = (*yaw + self.turns as f32 * 90.).rem_euclid(360.);
                }
            }
        }
        if self.mirror != Mirror::None {
            // Entity.mirror negates one velocity component. Entity.rotate
            // leaves the velocity unchanged.
            let velocity = fields
                .entry("Motion".to_owned())
                .or_insert_with(|| Value::List(vec![Value::Double(0.); 3]));
            if let Value::List(motion) = velocity {
                if let Some(Value::Double(v)) =
                    motion.get_mut(if self.mirror == Mirror::X { 0 } else { 2 })
                {
                    *v = -*v;
                }
            }
        }
        for (key, values) in [("facing", [0, 1, 2, 3]), ("Facing", [3, 4, 2, 5])] {
            if let Some(Value::Byte(v)) = fields.get_mut(key) {
                if let Some(i) = values.iter().position(|n| n == v) {
                    *v = values[self.angle(i as i32, 4) as usize];
                }
            }
        }
    }
}

/// Entity.setPos also updates the attachment block for hanging entities.
pub(crate) fn set_position(fields: &mut std::collections::HashMap<String, Value>, pos: [f64; 3]) {
    fields.insert("Pos".into(), Value::List(pos.map(Value::Double).to_vec()));
    if fields.contains_key("TileX") {
        for (key, n) in ["TileX", "TileY", "TileZ"].into_iter().zip(pos) {
            fields.insert(key.into(), Value::Int(n.floor() as i32));
        }
    }
}

impl Transform {
    pub(super) fn material(
        self,
        p: &mut NamedPalette,
        raw: MaterialId,
        numbered: bool,
    ) -> Result<MaterialId> {
        let scheme = p.properties(raw).horizontal;
        let state = match (numbered, scheme) {
            (_, Some("none")) => return Ok(raw),
            (true, _) => self.numbered_state(p.state(raw), scheme),
            (false, Some(_)) => self.apply_scheme(p.state(raw), scheme),
            (false, None) => self.state(p.state(raw)),
        };
        if state == p.state(raw) {
            Ok(raw)
        } else {
            p.intern(&state)
        }
    }
}

impl Object {
    pub(super) fn apply_wrapper(
        &mut self,
        s: &Stream,
        h: Handle,
        p: &mut NamedPalette,
    ) -> Result<()> {
        let size = s.point(s.reference(h, "dimensions"));
        if size.iter().any(|&n| n <= 0) {
            return Err("invalid WPObject wrapper dimensions".into());
        }
        let transform = match s.class_name(h) {
            Some("org.pepsoft.worldpainter.objects.MirroredObject") => Transform {
                mirror: if s.int(h, "mirrorYAxis", 0) != 0 {
                    Mirror::Y
                } else {
                    Mirror::X
                },
                turns: 0,
            },
            Some("org.pepsoft.worldpainter.objects.RotatedObject") => {
                let turns = s.int(h, "steps", 0);
                if !(0..4).contains(&turns) {
                    return Err("invalid object rotation".into());
                }
                Transform {
                    mirror: Mirror::None,
                    turns,
                }
            }
            Some("org.pepsoft.worldpainter.objects.SkewedObject") => {
                if !self.entities.is_empty() || !self.tile_entities.is_empty() {
                    return Err("SkewedObject does not support entities or tile entities".into());
                }
                let skew = ["xSkew", "ySkew"].map(|k| s.real(h, k, 0.) as f32);
                let delta = ["dx", "dy"].map(|k| s.int(h, k, 0).min(0));
                // Invert SkewedObject.translate to move only masked blocks.
                self.blocks.retain_mut(|b| {
                    for i in 0..2 {
                        b.pos[i] = b.pos[i]
                            .wrapping_add((b.pos[2] as f32 * skew[i]) as i32)
                            .wrapping_sub(delta[i]);
                    }
                    (0..3).all(|i| (0..size[i]).contains(&b.pos[i]))
                });
                self.size = size;
                return Ok(());
            }
            _ => return Err("invalid WPObject wrapper".into()),
        };
        // Translate the rotated or mirrored box back to local coordinates.
        let corner = transform
            .block(self.size.map(|n| n - 1), [0; 3], [0; 3])
            .ok_or("invalid object box")?;
        if corner.map(|n| n.abs() + 1) != size {
            return Err("inconsistent object wrapper size".into());
        }
        let shift = corner.map(|n| -n.min(0));
        let local = |pos| {
            transform
                .block(pos, [0; 3], shift)
                .ok_or("wrapped coordinate overflow")
        };
        let numbered = match s.string_field(s.reference(h, "platform"), "id") {
            Some("org.pepsoft.mcregion" | "org.pepsoft.anvil") => true,
            Some(_) => false,
            None => p.numbered(),
        };
        let mut cache = std::collections::HashMap::new();
        let mut orient = |id: &mut MaterialId| -> Result<()> {
            if let Some(&mapped) = cache.get(id) {
                *id = mapped;
            } else {
                let mapped = transform.material(p, *id, numbered)?;
                cache.insert(*id, mapped);
                *id = mapped;
            }
            Ok(())
        };
        for block in &mut self.blocks {
            block.pos = local(block.pos)?;
            orient(&mut block.material)?;
            for (id, _) in &mut block.choices {
                orient(id)?;
            }
        }
        for (pos, _) in &mut self.tile_entities {
            *pos = local(*pos)?;
        }
        for (pos, tag) in &mut self.entities {
            *pos = transform.position(*pos, [0; 3], shift);
            transform.entity(tag);
        }
        self.size = size;
        Ok(())
    }
}
