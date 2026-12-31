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
use std::borrow::Cow;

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
    pub const IDENTITY: Self = Self {
        mirror: Mirror::None,
        turns: 0,
    };
    pub fn pick(o: &Object, rng: &mut Random) -> Self {
        Self::random(
            rng,
            o.flag("randomRotation", true),
            o.flag("randomMirroringOnly", false),
            o.flag("randomRotationOnly", false),
        )
    }
    pub fn random(rng: &mut Random, both: bool, mirror_only: bool, rotate_only: bool) -> Self {
        let mirror = if (both || mirror_only) && rng.next(1) != 0 {
            if !both && rng.next(1) != 0 {
                Mirror::Y
            } else {
                Mirror::X
            }
        } else {
            Mirror::None
        };
        let turns = if both || rotate_only {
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
    /// Transform about the anchor block centre. Saved entity positions use
    /// the object's dimensions and Java's separate offset arithmetic below.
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
    // MirroredObject and RotatedObject transform relPos inside the box,
    // and keep the integer placement offset separate. Combining these first
    // changes rounding at block and chunk boundaries.
    pub(crate) fn relative_entity(
        self,
        [mut x, mut y, z]: [f64; 3],
        size: Point,
        mut offset: Point,
    ) -> ([f64; 3], Point) {
        let [width, length, _] = size.map(f64::from);
        let flip = |axis: usize| 1_i32.wrapping_sub(size[axis]).wrapping_sub(offset[axis]);
        match self.mirror {
            Mirror::X => {
                x = width - x;
                offset[0] = flip(0);
            }
            Mirror::Y => {
                y = length - y;
                offset[1] = flip(1);
            }
            Mirror::None => {}
        }
        let [ox, oy, oz] = offset;
        let reverse_x = 1_i32.wrapping_sub(size[0]).wrapping_sub(ox);
        let reverse_y = 1_i32.wrapping_sub(size[1]).wrapping_sub(oy);
        match self.turns {
            1 => ([length - y, x, z], [reverse_y, ox, oz]),
            2 => ([width - x, length - y, z], [reverse_x, reverse_y, oz]),
            3 => ([y, width - x, z], [oy, reverse_x, oz]),
            _ => ([x, y, z], offset),
        }
    }

    pub(super) fn entity_position(
        self,
        local: [f64; 3],
        object: &Object,
        anchor: Point,
    ) -> [f64; 3] {
        let (relative, offset) = self.relative_entity(local, object.size, object.offset);
        std::array::from_fn(|i| f64::from(anchor[i]) + relative[i] + f64::from(offset[i]))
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
        self.apply_scheme(state, None).into_owned()
    }

    /// Material tests the legacy representation for every possible rotation
    /// or mirror of each scheme independently against the original state.
    fn numbered_state<'a>(self, state: &'a str, specified: Option<&str>) -> Cow<'a, str> {
        let axes = [Mirror::X, Mirror::Y].map(|mirror| Self { mirror, turns: 0 });
        let turns = [1, 2, 3].map(|turns| Self { turns, ..self });
        let alternatives: &[Self] = if self.mirror != Mirror::None {
            &axes
        } else {
            &turns
        };
        let mut result = Cow::Borrowed(state);
        let inferred = [
            "north",
            "axis",
            "facing",
            "rotation",
            "shape",
            "stair_corner",
            "type",
            "hinge",
        ];
        let schemes = specified.as_slice();
        for &scheme in if schemes.is_empty() {
            &inferred[..]
        } else {
            schemes
        } {
            let property = match scheme {
                "stair_corner" => "shape",
                "facing_asym" => "facing",
                other => other,
            };
            if !state
                .split(['[', ','])
                .any(|field| field.split_once('=').is_some_and(|(k, _)| k == property))
            {
                continue;
            }
            if let Cow::Owned(target) = self.apply_scheme(&result, Some(scheme)) {
                if alternatives.iter().all(|t| {
                    crate::numbered::identity_number(&t.apply_scheme(state, Some(scheme))).is_some()
                }) {
                    result = Cow::Owned(target);
                }
            }
        }
        result
    }

    // Borrowed means Java returned the very same Material instance. A
    // property write calls Material.get even if the resulting text is
    // unchanged, which can select a different legacy ID for replacement.
    fn apply_scheme<'a>(self, state: &'a str, scheme: Option<&str>) -> Cow<'a, str> {
        if self.mirror == Mirror::None && self.turns == 0 {
            return Cow::Borrowed(state);
        }
        let Some((name, props)) = state.split_once('[') else {
            return Cow::Borrowed(state);
        };
        let mut wrote_property = false;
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
            // These schemes always invoke withProperty/withProperties,
            // including a symmetric mirror or a half-turn of straight rail.
            wrote_property |= (cardinal && group == "north")
                || (key == "facing" && SIDES.contains(&value))
                || (key == "shape"
                    && self.turns != 0
                    && matches!(value, "east_west" | "north_south"));
            let original = (key, value);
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
            wrote_property |= original != (key, value.as_str());
            fields.push(format!("{key}={value}"));
        }
        if !wrote_property {
            return Cow::Borrowed(state);
        }
        fields.sort_unstable();
        Cow::Owned(format!("{name}[{}]", fields.join(",")))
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
    pub(crate) fn material(
        self,
        p: &mut NamedPalette,
        raw: MaterialId,
        numbered: bool,
    ) -> Result<MaterialId> {
        // Each wrapper returns a Material. A mirrored state may match a
        // different discriminator and therefore use another rotation scheme.
        let mut raw = raw;
        if self.mirror != Mirror::None {
            raw = Self { turns: 0, ..self }.orient(p, raw, numbered)?;
        }
        if self.turns != 0 {
            raw = Self {
                mirror: Mirror::None,
                ..self
            }
            .orient(p, raw, numbered)?;
        }
        Ok(raw)
    }

    fn orient(self, p: &mut NamedPalette, raw: MaterialId, numbered: bool) -> Result<MaterialId> {
        let scheme = p.properties(raw).horizontal;
        let state = match (numbered, scheme) {
            (_, Some("none")) => return Ok(raw),
            (true, _) => self.numbered_state(p.state(raw), scheme),
            (false, _) => self.apply_scheme(p.state(raw), scheme),
        };
        match state {
            Cow::Borrowed(_) => Ok(raw),
            Cow::Owned(state) => p.by_identity(&state),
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
                    // getMask rejects translated coordinates outside the
                    // original object, even if its sparse map has an entry.
                    if !(0..2).all(|i| (0..self.size[i]).contains(&b.pos[i])) {
                        return false;
                    }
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
            *pos = transform.relative_entity(*pos, self.size, [0; 3]).0;
            transform.entity(&mut tag.value);
        }
        self.size = size;
        Ok(())
    }
}
