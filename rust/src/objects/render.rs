// SPDX-License-Identifier: GPL-3.0-or-later
//! WPObjectExporter and WPObjectUtils.
use super::{transform::Transform, Block, Object, Point};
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
#[derive(Clone, Copy, PartialEq)]
pub(super) enum RenderMode {
    Normal,
    Fixup,
    Inverted,
    Obliterate,
}

// WPObjectExporter reads these once before traversing the object.
#[derive(Clone, Copy)]
struct PlacementRules {
    decay: i32,
    waterlogged: bool,
    connect: bool,
}

#[derive(Default)]
struct TerrainColumn(Option<([i32; 2], i32)>);
impl TerrainColumn {
    fn height(&mut self, dimension: &dyn FeatureDimension, x: i32, y: i32) -> i32 {
        if let Some((pos, height)) = self.0 {
            if pos == [x, y] {
                return height;
            }
        }
        let height = dimension.int_height_at(x, y).unwrap_or(i32::MIN);
        self.0 = Some(([x, y], height));
        height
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
        if t == Transform::IDENTITY {
            return Ok(raw);
        }
        if let Some(&id) = self.cache.get(&(raw, t)) {
            return Ok(id);
        }
        let id = t.material(self.p, raw, self.p.numbered())?;
        self.cache.insert((raw, t), id);
        Ok(id)
    }
    pub fn room(&mut self, o: &Object, place: Placement) -> Result<bool> {
        let Some(blocks) = Self::ordered_blocks(o, place) else {
            return Ok(false);
        };
        self.room_in(o, place, blocks.into_iter().map(|(_, block)| block))
    }
    pub(super) fn room_in<'a>(
        &mut self,
        o: &Object,
        place: Placement,
        blocks: impl Iterator<Item = &'a Block>,
    ) -> Result<bool> {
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
        let mut column = TerrainColumn::default();
        let collide_floor = !o.flag("spawnOnWater.noCollide", false);
        for b in blocks {
            let material = self.transformed(b.sample(), place.transform)?;
            if self.p.properties(material).very_insubstantial {
                continue;
            }
            let Some([x, y, z]) = place.transform.block(b.pos, o.offset, place.anchor) else {
                return Ok(false);
            };
            if z < floor || z >= max {
                return Ok(false);
            }
            if z <= column.height(self.d, x, y) {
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
    fn write(
        &mut self,
        rules: PlacementRules,
        [x, y, z]: Point,
        mut id: MaterialId,
        old: MaterialId,
    ) -> Result<()> {
        let wet = self.p.properties(old).contains_water;
        let leaf = self.p.properties(id).leaf;
        if leaf && rules.decay != 1 {
            id = self.p.with_property(
                id,
                "persistent",
                if rules.decay == 2 { "false" } else { "true" },
            )?;
        }
        if rules.waterlogged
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
        let connector = props.connecting;
        let mut reverse = [false; 4];
        if rules.connect && (connector || (!props.very_insubstantial && props.opacity == 15)) {
            for (i, (dx, dy, side, _)) in SIDES.into_iter().enumerate() {
                let other = self.id([x.wrapping_add(dx), y.wrapping_add(dy), z]);
                if connects(self.p, id, other) {
                    if connector {
                        id = self.p.with_property(id, side, "true")?;
                    }
                    reverse[i] = true;
                }
            }
        }
        // WPObjectUtils.placeBlock applies the water check to the resolved
        // state. Reverse connections happen only after the block is placed.
        let props = self.p.properties(id);
        if props.very_insubstantial && wet && !props.contains_water && !props.empty {
            return Ok(());
        }
        self.region.set_block(x, y, z, self.p.stored(id));
        // EnumSet iterates Direction in declaration order (N,E,S,W).
        for i in [1, 2, 3, 0] {
            if reverse[i] {
                let (dx, dy, _, side) = SIDES[i];
                let (u, v) = (x.wrapping_add(dx), y.wrapping_add(dy));
                let other = self.id([u, v, z]);
                if self.p.properties(other).connecting {
                    let updated = self.p.with_property(other, side, "true")?;
                    self.region.set_block(u, v, z, self.p.stored(updated));
                }
            }
        }
        Ok(())
    }
    pub fn render(&mut self, o: &Object, place: Placement) -> Result<()> {
        self.render_mode(o, place, RenderMode::Normal)
    }
    /// WPObjectExporter.renderObjectInverted grows downward from the anchor.
    /// Block states retain their original vertical orientation.
    pub fn render_inverted(&mut self, o: &Object, place: Placement) -> Result<()> {
        self.render_mode(o, place, RenderMode::Inverted)
    }
    /// WPObjectExporter.renderObject with obliterate=true allows replacing
    /// solid blocks and bedrock but still applies WPObjectUtils.placeBlock.
    pub fn render_obliterating(&mut self, o: &Object, place: Placement) -> Result<()> {
        self.render_mode(o, place, RenderMode::Obliterate)
    }
    fn render_mode(&mut self, o: &Object, place: Placement, mode: RenderMode) -> Result<()> {
        // Realised plants are a single bottom-to-top column.
        if o.size[..2] == [1, 1] && o.blocks.is_sorted_by_key(|b| b.pos[2]) {
            return self.render_in(o, place, mode, o.blocks.iter());
        }
        let blocks = Self::ordered_blocks(o, place).ok_or("object coordinate overflow")?;
        self.render_in(o, place, mode, blocks.into_iter().map(|(_, block)| block))
    }
    pub(super) fn render_in<'a>(
        &mut self,
        o: &Object,
        place: Placement,
        mode: RenderMode,
        blocks: impl Iterator<Item = &'a Block>,
    ) -> Result<()> {
        let (min, max) = self.d.base().build_limits();
        let inverted = mode == RenderMode::Inverted;
        let top = if inverted {
            i64::from(place.anchor[2]) - i64::from(o.offset[2])
        } else {
            i64::from(place.anchor[2]) + i64::from(o.offset[2]) + i64::from(o.size[2]) - 1
        };
        if top >= i64::from(max) {
            return Ok(());
        }
        let floor = min
            + i32::from(!inverted && mode != RenderMode::Obliterate && !self.d.base().bottomless);
        let underground = o.attr("undergroundMode", 1);
        let extend = !inverted && o.flag("extendFoundation", false);
        let t = place.transform;
        let mut column = TerrainColumn::default();
        let rules = PlacementRules {
            decay: o.attr("leafDecay", 1),
            waterlogged: !self.p.numbered() && o.flag("manageWaterlogged", true),
            connect: !self.p.numbered() && o.flag("connectBlocks", false),
        };
        for b in blocks {
            let [x, y, z] = t
                .block(b.pos, o.offset, place.anchor)
                .ok_or("object coordinate overflow")?;
            let z = if inverted {
                place.anchor[2]
                    .wrapping_sub(b.pos[2])
                    .wrapping_sub(o.offset[2])
            } else {
                z
            };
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
            let terrain = if inverted {
                i32::MIN
            } else {
                column.height(self.d, x, y)
            };
            let solid = !self.p.properties(id).very_insubstantial;
            let old = self.id([x, y, z]);
            let soft = self.p.properties(old).very_insubstantial;
            let replace = if mode == RenderMode::Obliterate {
                true
            } else if z > terrain || inverted {
                soft
            } else {
                match underground {
                    1 => true,
                    2 => solid,
                    3 => soft,
                    _ => false,
                }
            };
            if replace {
                self.write(rules, [x, y, z], id, old)?;
            }
            if extend && b.pos[2] == 0 && terrain != i32::MIN && z > terrain && solid {
                for h in (min..z).rev() {
                    let old = self.id([x, y, h]);
                    if !self.p.properties(old).very_insubstantial {
                        break;
                    }
                    self.write(rules, [x, y, h], id, old)?;
                }
            }
        }
        for (local, tag) in &o.tile_entities {
            let Some(([x, y, z], target)) = place.tile_target(o, *local) else {
                continue;
            };
            let z = if inverted {
                place.anchor[2]
                    .wrapping_sub(local[2])
                    .wrapping_sub(o.offset[2])
            } else {
                z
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
            let ([x, y, z], target) = place.entity_target(o, *local, mode == RenderMode::Fixup);
            let z = if inverted {
                f64::from(place.anchor[2]) - local[2] - f64::from(o.offset[2])
            } else {
                z
            };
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
