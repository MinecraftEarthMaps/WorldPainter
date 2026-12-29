// SPDX-License-Identifier: GPL-3.0-or-later
//! WPObjectExporter and WPObjectUtils.
use super::{transform::Transform, Object, Point};
use crate::{
    anvil::Result,
    chunk_factory::{MaterialId, TerrainPalette},
    dimension::FeatureDimension,
    export::Region,
    materials::NamedPalette,
};
use fastnbt::Value;
use std::collections::HashMap;

const SIDES: [(i32, i32, &str, &str); 4] = [
    (-1, 0, "west", "east"),
    (0, -1, "north", "south"),
    (1, 0, "east", "west"),
    (0, 1, "south", "north"),
];
pub(super) fn connects(p: &NamedPalette, a: MaterialId, b: MaterialId) -> bool {
    let (first, second) = (p.properties(a), p.properties(b));
    if first.very_insubstantial || second.very_insubstantial {
        return false;
    }
    let (a, b) = (p.name(a), p.name(b));
    (first.connecting || second.connecting || a == "cobblestone_wall" || b == "cobblestone_wall")
        && (a == b || first.opacity == 15 || second.opacity == 15)
}
#[derive(Clone, Copy)]
pub struct Placement {
    pub anchor: Point,
    pub floating: bool,
    pub transform: Transform,
}
impl Placement {
    pub(super) fn entity_target(
        self,
        o: &Object,
        local: [f64; 3],
        fixup: bool,
    ) -> ([f64; 3], (i32, i32)) {
        let pos = self.transform.entity_position(local, o, self.anchor);
        // CachingMinecraftWorld casts towards zero during fixups.
        // WorldRegion floors coordinates during initial placement.
        let chunk = |n: f64| (if fixup { n } else { n.floor() }) as i32 >> 4;
        (pos, (chunk(pos[0]), chunk(pos[1])))
    }
    pub(super) fn tile_target(self, o: &Object, local: Point) -> Option<(Point, (i32, i32))> {
        let pos = self.transform.block(local, o.offset, self.anchor)?;
        Some((pos, (pos[0] >> 4, pos[1] >> 4)))
    }
}
pub struct Renderer<'a> {
    pub d: &'a dyn FeatureDimension,
    pub region: &'a mut Region,
    pub p: &'a mut NamedPalette,
    pub wet_leaves: bool,
    pub cache: &'a mut HashMap<(MaterialId, Transform), MaterialId>,
}
impl Renderer<'_> {
    pub fn id(&self, [x, y, z]: Point) -> MaterialId {
        self.region.block(x, y, z).unwrap_or(self.p.materials().air)
    }
    pub fn fits_exported_area(&self, o: &Object, place: Placement) -> bool {
        let region = |local| {
            place
                .transform
                .block(local, o.offset, place.anchor)
                .map(|[x, y, _]| (x >> 9, y >> 9))
        };
        matches!((region([0;3]),region(o.size.map(|v|v-1))),(Some(a),Some(b)) if a == self.region.coords && b == self.region.coords)
    }
    fn ordered_blocks(o: &Object, place: Placement) -> Option<Vec<(Point, &super::Block)>> {
        let mut blocks = Vec::with_capacity(o.blocks.len());
        for b in &o.blocks {
            blocks.push((place.transform.block(b.pos, o.offset, place.anchor)?, b));
        }
        blocks.sort_unstable_by_key(|(pos, _)| *pos);
        Some(blocks)
    }
    // Both isRoom and renderObject read the transformed WPObject. A state
    // discriminator can change the collision flags when a block is turned.
    fn transformed(&mut self, raw: MaterialId, t: Transform) -> Result<MaterialId> {
        if let Some(&id) = self.cache.get(&(raw, t)) {
            return Ok(id);
        }
        let id = t.material(self.p, raw, self.p.numbered())?;
        self.cache.insert((raw, t), id);
        Ok(id)
    }
    pub fn room(&mut self, o: &Object, place: Placement) -> Result<bool> {
        let (min, max) = self.d.base().build_limits();
        let floor = min + i32::from(!self.d.base().bottomless);
        let top = i64::from(place.anchor[2]) + i64::from(o.offset[2]) + i64::from(o.size[2]) - 1;
        // WPObjectExporter.isSane checks the complete transformed box, even
        // for sparse objects and when the collision check is disabled.
        if top >= max as i64
            || top < min as i64
            || place
                .transform
                .block([0; 3], o.offset, place.anchor)
                .is_none()
            || place
                .transform
                .block(o.size.map(|n| n - 1), o.offset, place.anchor)
                .is_none()
        {
            return Ok(false);
        }
        let mode = o.attr("collisionMode", 2);
        if !place.floating && mode == 3 {
            return Ok(true);
        }
        let collide_floor = !o.flag("spawnOnWater.noCollide", false);
        // Only random blocks make collision traversal order observable.
        let ordered = if o.blocks.iter().any(|b| !b.choices.is_empty()) {
            let Some(v) = Self::ordered_blocks(o, place) else {
                return Ok(false);
            };
            Some(v)
        } else {
            None
        };
        for (i, original) in o.blocks.iter().enumerate() {
            let (position, b) = match &ordered {
                Some(blocks) => (Some(blocks[i].0), blocks[i].1),
                None => (None, original),
            };
            let material = self.transformed(b.sample(), place.transform)?;
            if self.p.properties(material).very_insubstantial {
                continue;
            }
            let Some([x, y, z]) =
                position.or_else(|| place.transform.block(b.pos, o.offset, place.anchor))
            else {
                return Ok(false);
            };
            if z < floor || z >= max {
                return Ok(false);
            }
            if z <= self.d.int_height_at(x, y).unwrap_or(i32::MIN) {
                if place.floating && collide_floor {
                    return Ok(false);
                }
                continue;
            }
            if mode == 3 {
                continue;
            }
            let old = self.id([x, y, z]);
            let props = self.p.properties(old);
            if if mode == 1 {
                !matches!(self.p.name(old), "water" | "lava" | "air")
                    && (place.floating || !props.empty)
            } else {
                !props.very_insubstantial
            } {
                return Ok(false);
            }
            if SIDES.iter().any(|&(dx, dy, _, _)| {
                connects(
                    self.p,
                    material,
                    self.id([x.wrapping_add(dx), y.wrapping_add(dy), z]),
                )
            }) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn write(&mut self, o: &Object, [x, y, z]: Point, mut id: MaterialId) -> Result<()> {
        let old = self.id([x, y, z]);
        let wet = self.p.properties(old).contains_water;
        let leaf = self.p.properties(id).leaf;
        if leaf && o.attr("leafDecay", 1) != 1 {
            id = self.p.with_property(
                id,
                "persistent",
                if o.attr("leafDecay", 1) == 2 {
                    "false"
                } else {
                    "true"
                },
            )?;
        }
        if !self.p.numbered()
            && o.flag("manageWaterlogged", true)
            && (self.p.properties(old).opacity < 15 || self.p.properties(old).waterloggable)
            && (if leaf {
                self.wet_leaves
            } else {
                self.p.properties(id).waterloggable
            })
        {
            id = self
                .p
                .with_property(id, "waterlogged", if wet { "true" } else { "false" })?;
        }
        let props = self.p.properties(id);
        if props.very_insubstantial && wet && !props.contains_water && !props.empty {
            return Ok(());
        }
        let connector = props.connecting;
        if !self.p.numbered()
            && o.flag("connectBlocks", false)
            && (connector || (!props.very_insubstantial && props.opacity == 15))
        {
            for (dx, dy, side, reverse) in SIDES {
                let (u, v) = (x.wrapping_add(dx), y.wrapping_add(dy));
                let other = self.id([u, v, z]);
                if connects(self.p, id, other) {
                    if connector {
                        id = self.p.with_property(id, side, "true")?;
                    }
                    if self.p.properties(other).connecting {
                        let updated = self.p.with_property(other, reverse, "true")?;
                        self.region.set_block(u, v, z, self.p.stored(updated));
                    }
                }
            }
        }
        self.region.set_block(x, y, z, self.p.stored(id));
        Ok(())
    }
    pub fn render(&mut self, o: &Object, place: Placement) -> Result<()> {
        self.render_object(o, place, false)
    }
    pub(super) fn render_object(
        &mut self,
        o: &Object,
        place: Placement,
        fixup: bool,
    ) -> Result<()> {
        let (min, max) = self.d.base().build_limits();
        let floor = min + i32::from(!self.d.base().bottomless);
        let underground = o.attr("undergroundMode", 1);
        let extend = o.flag("extendFoundation", false);
        let t = place.transform;
        let blocks = Self::ordered_blocks(o, place).ok_or("object coordinate overflow")?;
        for ([x, y, z], b) in blocks {
            let raw = b.sample();
            if z < floor || z >= max {
                continue;
            }
            let mut id = self.transformed(raw, t)?;
            if o.replace == Some(id) {
                id = self.p.materials().air;
            }
            // A border chunk may exist without a corresponding terrain tile.
            // WPObjectExporter permits overhangs there but skips foundations.
            let terrain = self.d.int_height_at(x, y).unwrap_or(i32::MIN);
            let solid = !self.p.properties(id).very_insubstantial;
            let soft = self.p.properties(self.id([x, y, z])).very_insubstantial;
            if if z <= terrain {
                match underground {
                    1 => true,
                    2 => solid,
                    _ => soft,
                }
            } else {
                soft
            } {
                self.write(o, [x, y, z], id)?;
            }
            if extend && b.pos[2] == 0 && terrain != i32::MIN && z > terrain && solid {
                for h in (min..z).rev() {
                    if !self.p.properties(self.id([x, y, h])).very_insubstantial {
                        break;
                    }
                    self.write(o, [x, y, h], id)?;
                }
            }
        }
        for (local, tag) in &o.tile_entities {
            let Some(([x, y, z], target)) = place.tile_target(o, *local) else {
                continue;
            };
            if !(min..max).contains(&z) || !self.region.accepts_tile_entity(target, z) {
                continue;
            }
            if let Some(c) = self.region.chunks.get_mut(&target) {
                let mut tag = tag.clone();
                let Value::Compound(fields) = &mut tag.value else {
                    continue;
                };
                for (key, n) in [("x", x), ("y", z), ("z", y)] {
                    fields.insert(key.into(), Value::Int(n));
                }
                c.nbt.block_entities.push(tag);
            }
        }
        for (local, tag) in &o.entities {
            let ([x, y, z], target) = place.entity_target(o, *local, fixup);
            if !(min as f64..max as f64).contains(&z) {
                continue;
            }
            if let Some(c) = self.region.chunks.get_mut(&target) {
                let mut tag = tag.clone();
                t.entity(&mut tag.value);
                let Value::Compound(fields) = &mut tag.value else {
                    continue;
                };
                super::transform::set_position(fields, [x, z, y]);
                let (most, least) = uuid::Uuid::new_v4().as_u64_pair();
                fields.remove("UUID");
                fields.insert("UUIDMost".into(), Value::Long(most as i64));
                fields.insert("UUIDLeast".into(), Value::Long(least as i64));
                c.nbt.entities.push(tag);
            }
        }
        Ok(())
    }
}
