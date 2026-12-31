// SPDX-License-Identifier: GPL-3.0-or-later
//! Bo2LayerExporter.addFeatures and the Bo2ObjectTube weighted provider.
use super::{
    render::{Placement, RenderMode, Renderer},
    transform::Transform,
    Block, Object,
};
use crate::{
    anvil::Result,
    chunk_factory::MaterialId,
    dimension::Dimension,
    export::{Region, SecondPassLayerExporter, Stage},
    materials::NamedPalette,
    random::Random,
    tile::{Layer, FLOOD_WITH_LAVA},
    world_io::World2,
};
use std::{
    collections::HashMap,
    ops::{Deref, Range},
    sync::{Arc, OnceLock},
};

/// Bo2LayerExporter performs Java int arithmetic and asks Random for a
/// draw only at painted locations. Incidental placements use their own scale.
pub fn placement_draw(
    rng: &mut Random,
    density: i32,
    strength: i32,
    incidental: bool,
) -> std::result::Result<bool, &'static str> {
    if strength <= 0 {
        return Ok(false);
    }
    let bound = density.wrapping_mul(if incidental { 20 } else { 64 });
    if bound <= 0 {
        return Err("bound must be positive");
    }
    let threshold = strength.wrapping_mul(strength) / if incidental { 225 } else { 1 };
    Ok(rng.bounded(bound) <= threshold)
}

/// The Java remainder operator accepts negative spacing, including -1.
pub fn on_grid(coordinate: i32, spacing: i32) -> std::result::Result<bool, &'static str> {
    match spacing {
        0 => Err("/ by zero"),
        1 | -1 => Ok(true),
        _ => Ok(coordinate.wrapping_rem(spacing) == 0),
    }
}

/// Java rounds to a long before narrowing the displaced coordinates to int.
pub fn displace(rng: &mut Random, xx: i32, yy: i32, radius: i32) -> (i32, i32) {
    let angle = rng.fraction() * std::f64::consts::TAU;
    let dist = rng.fraction() * radius as f64;
    let displace = |base: i32, rate: f64| {
        let v = f64::from(base) + rate * dist;
        let floor = v.floor();
        (floor as i64 + i64::from(v - floor >= 0.5)) as i32
    };
    let x = displace(xx, angle.sin());
    let y = displace(yy, angle.cos());
    (x, y)
}

pub fn anchor_height(rng: &mut Random, base: i32, offset: i32, variation: i32) -> Option<i32> {
    let bias = if variation > 0 {
        let n = variation.checked_add(1)?;
        rng.bounded(n) - n / 2
    } else {
        0
    };
    Some(base.wrapping_add(offset).wrapping_add(bias))
}

// WPObjectExporter visits transformed X, then Y, then increasing Z. A
// quarter turn swaps the horizontal axes. Mirroring and half turns only
// change the direction in which we visit rows and columns. Share both
// sparse indexes across placements, worker clones and deferred fixups.
struct PreparedObject {
    object: Object,
    columns: [OnceLock<Vec<Range<usize>>>; 2],
}

impl Deref for PreparedObject {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}

fn directed<I: DoubleEndedIterator>(iter: I, backwards: bool) -> impl Iterator<Item = I::Item> {
    if backwards {
        rayon::iter::Either::Left(iter.rev())
    } else {
        rayon::iter::Either::Right(iter)
    }
}

impl PreparedObject {
    fn room(&self, w: &mut Renderer, place: Placement) -> Result<bool> {
        w.room_in(self, place, self.ordered(place.transform))
    }
    fn render(&self, w: &mut Renderer, place: Placement, mode: RenderMode) -> Result<()> {
        w.render_in(self, place, mode, self.ordered(place.transform))
    }

    fn ordered(&self, transform: Transform) -> impl Iterator<Item = &Block> {
        let major = (transform.turns & 1) as usize;
        let blocks = &self.object.blocks;
        let columns = self.columns[major].get_or_init(|| {
            // Object::load already sorted the masked blocks in local X/Y/Z order.
            let mut ranges = Vec::new();
            let mut start = 0;
            for column in blocks.chunk_by(|a, b| a.pos[..2] == b.pos[..2]) {
                ranges.push(start..start + column.len());
                start += column.len();
            }
            if major == 1 {
                ranges.sort_unstable_by_key(|r| {
                    let [x, y, _] = blocks[r.start].pos;
                    (y, x)
                });
            }
            ranges
        });
        let [dx, dy, _] = transform.block([1, 1, 0], [0; 3], [0; 3]).unwrap();
        let rows =
            columns.chunk_by(move |a, b| blocks[a.start].pos[major] == blocks[b.start].pos[major]);
        directed(rows, dx < 0)
            .flat_map(move |row| directed(row.iter(), dy < 0))
            .flat_map(move |range| &blocks[range.clone()])
    }
}

/// Bo2ObjectTube.initWeightedObjects and getObject. The keys are Java
/// signed int totals. TreeMap.put replaces the value for a duplicate key,
/// and tailMap includes a key equal to the random draw.
#[derive(Clone)]
pub struct ObjectPicker {
    cumulative: Arc<[(i32, usize)]>,
    total: i32,
}
impl ObjectPicker {
    pub fn new(weights: impl IntoIterator<Item = i32>) -> Self {
        let mut total = 0i32;
        let mut map = std::collections::BTreeMap::new();
        for (index, weight) in weights.into_iter().enumerate() {
            total = total.wrapping_add(weight);
            map.insert(total, index);
        }
        Self {
            cumulative: map.into_iter().collect(),
            total,
        }
    }

    pub fn pick(&self, rng: &mut Random) -> Option<usize> {
        // Random.nextInt checks its bound at draw time, not when loading
        // the layer. A never-selected tube can have no positive weight.
        if self.total <= 0 {
            return None;
        }
        let draw = rng.bounded(self.total);
        let index = self.cumulative.partition_point(|&(n, _)| n < draw);
        Some(self.cumulative[index].1)
    }
}

#[derive(Clone)]
pub struct Bo2LayerExporter {
    layer: Layer,
    order: crate::layer_order::LayerOrder<String>,
    density: i32,
    grid: [i32; 2],
    displacement: i32,
    objects: Arc<[Arc<PreparedObject>]>,
    picker: Option<ObjectPicker>,
    wet_leaves: bool,
    cache: HashMap<(MaterialId, Transform), MaterialId>,
    fixups: Vec<(usize, Placement)>,
}

impl Bo2LayerExporter {
    pub fn load(
        world: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        Self::load_in(world, d, p, crate::world_export::LayerScope::Main)
    }
    pub(crate) fn load_in(
        world: &World2,
        d: &Dimension,
        p: &mut NamedPalette,
        scope: crate::world_export::LayerScope,
    ) -> Result<Vec<Box<dyn SecondPassLayerExporter>>> {
        let s = &world.stream;
        let mut layers: Vec<_> = world
            .layers
            .values()
            .copied()
            .filter(|&(l, h)| {
                s.class_name(h) == Some("org.pepsoft.worldpainter.layers.Bo2Layer")
                    && scope.includes_custom(s, h)
                    && d.has_layer(l)
            })
            .collect();
        layers.sort_by_key(|&(layer, _)| layer);
        let mut result: Vec<Box<dyn SecondPassLayerExporter>> = Vec::new();
        for (layer, h) in layers {
            result.push(Box::new(Self::read_provider(
                world,
                layer,
                h,
                p,
                crate::world_io::platform::mcem(),
            )?));
        }
        Ok(result)
    }
    pub(crate) fn read(
        world: &World2,
        layer: Layer,
        h: crate::object_stream::Handle,
        p: &mut NamedPalette,
    ) -> Result<Self> {
        // IncidentalLayerExporter.apply uses the original picker in both releases.
        Self::read_provider(world, layer, h, p, false)
    }

    fn read_provider(
        world: &World2,
        layer: Layer,
        h: crate::object_stream::Handle,
        p: &mut NamedPalette,
        clone_provider: bool,
    ) -> Result<Self> {
        let s = &world.stream;
        let platform = s.string_field(s.reference(world.source, "platform"), "id");
        let wet_leaves = matches!(
            platform,
            Some(
                "org.pepsoft.anvil.1.19"
                    | "org.pepsoft.anvil.1.20.5"
                    | "org.pepsoft.anvil.1.21.11"
                    | "org.pepsoft.anvil.26.1"
            )
        );
        let provider = s.reference(h, "objectProvider");
        let tube =
            s.class_name(provider) == Some("org.pepsoft.worldpainter.layers.bo2.Bo2ObjectTube");
        // The bundled addFeatures clones the provider. Bo2ObjectTube.clone
        // rebuilds the picker from today's list and frequencies, even when
        // the original picker predates edits. Share immutable decoded models
        // across regions, whose provider RNGs are already independent.
        let handles = if tube {
            let members = if clone_provider {
                s.reference(provider, "objects")
            } else {
                s.selection_members(provider)
            };
            s.list(members)?
        } else {
            vec![provider]
        };
        let density = s.int(h, "density", 20);
        let grid = [s.int(h, "gridX", 1), s.int(h, "gridY", 1)];
        let displacement = s.int(h, "randomDisplacement", 0);
        let mut objects = Vec::with_capacity(handles.len());
        let mut prepared = HashMap::<_, Arc<PreparedObject>>::new();
        for item in handles {
            // A tube can repeat the same object many times. Keep the table
            // entries separate but share decoded blocks and oriented columns.
            let object = match prepared.entry(item) {
                std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                std::collections::hash_map::Entry::Vacant(e) => e
                    .insert(Arc::new(PreparedObject {
                        object: Object::load(s, item, p)?,
                        columns: Default::default(),
                    }))
                    .clone(),
            };
            objects.push(object);
        }
        let picker = if !tube {
            None
        } else if let Some(selection) = s.tube_selections.get(&provider).filter(|_| !clone_provider)
        {
            let weights = &selection.weights;
            if weights.len() != objects.len() {
                return Err("object frequency count mismatch".into());
            }
            Some(ObjectPicker::new(weights.iter().copied()))
        } else {
            Some(ObjectPicker::new(
                objects.iter().map(|o| o.attr("frequency", 100)),
            ))
        };

        Ok(Self {
            layer,

            order: crate::layer_order::LayerOrder::load(s, h, 50),
            density,
            grid,
            displacement,
            objects: objects.into(),
            picker,
            wet_leaves,
            cache: HashMap::new(),
            fixups: Vec::new(),
        })
    }
    fn pick(picker: Option<&ObjectPicker>, rng: &mut Random) -> Result<usize> {
        match picker {
            None => Ok(0), // A direct provider always returns itself.
            Some(picker) => picker
                .pick(rng)
                .ok_or_else(|| "Object weight must be positive".into()),
        }
    }

    pub(crate) fn incidental(
        &mut self,
        d: &dyn crate::dimension::FeatureDimension,
        r: &mut Region,
        p: &mut NamedPalette,
        [x, y, z]: [i32; 3],
        intensity: i32,
        seed: i64,
    ) -> Result<()> {
        let mut rng = Random::new(seed);
        if !placement_draw(&mut rng, self.density, intensity, true)? {
            return Ok(());
        }
        let index = Self::pick(self.picker.as_ref(), &mut Random::new(seed.wrapping_add(1)))?;
        let o = &self.objects[index];
        let height = anchor_height(
            &mut rng,
            if o.attr("heightMode", 1) == 1 { z } else { 0 },
            o.attr("verticalOffset", 0),
            o.attr("yVariation", 0),
        )
        .ok_or("bound must be positive")?;
        let (min, max) = d.base().build_limits();
        if !(min..max).contains(&height) {
            return Ok(());
        }
        let mut w = Renderer {
            d,
            region: r,
            p,
            cache: &mut self.cache,
            wet_leaves: self.wet_leaves,
        };
        let current = w.p.name(w.id([x, y, height]));
        let soft = height == min || w.p.properties(w.id([x, y, height - 1])).very_insubstantial;
        if !(o.flag("spawnInLava", false) && current == "lava"
            || o.flag("spawnInWater", false) && current == "water"
            || o.flag("spawnOnLand", true) && !soft
            || !o.flag("needsFoundation", true) && soft)
        {
            return Ok(());
        }
        let place = Placement {
            anchor: [x, y, height],
            floating: false,
            transform: Transform::pick(o, &mut rng),
        };
        if o.room(&mut w, place)? {
            if w.fits_exported_area(o, place) {
                o.render(&mut w, place, RenderMode::Normal)?;
            } else {
                self.fixups.push((index, place));
            }
        }
        Ok(())
    }
    fn placement(
        w: &Renderer,
        o: &Object,
        x: i32,
        y: i32,
        rng: &mut Random,
    ) -> Result<Option<Placement>> {
        let (Some(ground), Some(water)) = (w.d.int_height_at(x, y), w.d.water_at(x, y)) else {
            return Ok(None);
        };
        let relative = o.attr("heightMode", 1) == 1;
        let mut z = anchor_height(
            rng,
            if relative { ground.wrapping_add(1) } else { 0 },
            o.attr("verticalOffset", 0),
            o.attr("yVariation", 0),
        )
        .ok_or("bound must be positive")?;
        let (min, max) = w.d.base().build_limits();
        if !(min..max).contains(&z) {
            return Ok(None);
        }
        let flooded = (relative || z > ground) && water >= z;
        let floating = if flooded {
            let lava = w.d.base().value(FLOOD_WITH_LAVA, x, y) != 0;
            let under = o.flag(if lava { "spawnInLava" } else { "spawnInWater" }, false);
            let on = o.flag(if lava { "spawnOnLava" } else { "spawnOnWater" }, false);
            match (under, on) {
                (true, true) => rng.next(1) == 0,
                (false, false) => return Ok(None),
                _ => on,
            }
        } else {
            let soft = z == min || w.p.properties(w.id([x, y, z - 1])).very_insubstantial;
            if if soft {
                o.flag("needsFoundation", true)
            } else {
                !o.flag("spawnOnLand", true)
            } {
                return Ok(None);
            }
            false
        };
        let transform = Transform::pick(o, rng);
        if floating {
            z = water.wrapping_add(1);
        }
        let anchor = [x, y, z];
        Ok(Some(Placement {
            anchor,
            floating,
            transform,
        }))
    }
}
impl SecondPassLayerExporter for Bo2LayerExporter {
    fn required_layer(&self) -> Option<crate::tile::Layer> {
        Some(self.layer)
    }
    fn priority(&self) -> i32 {
        self.order.priority
    }
    fn export_index(&self) -> Option<i32> {
        self.order.index
    }
    fn order(&self) -> crate::layer_order::LayerOrder<&str> {
        self.order.view()
    }
    fn supports(&self, s: Stage) -> bool {
        s == Stage::AddFeatures
    }
    fn render(
        &mut self,
        _: Stage,
        d: &Dimension,
        region: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        // Bo2LayerExporter walks the full 544-block area. A missing chunk
        // can still supply a displaced anchor or an overhanging object.
        let (rx, ry) = region.coords;
        let chunks = |r: i32| (r * 32 - 1)..=(r * 32 + 32);
        let coords = chunks(rx).flat_map(|x| chunks(ry).map(move |y| (x, y)));
        let mut w = Renderer {
            region,
            d,
            p,
            wet_leaves: self.wet_leaves,
            cache: &mut self.cache,
        };
        for (cx, cy) in coords {
            let Some(tile) = d.tile(cx >> 3, cy >> 3) else {
                continue;
            };
            let read = tile.layer_reader(self.layer);
            if read.is_none() && !self.grid.contains(&0) {
                continue;
            }
            // A zero-strength position consumes no random draws. Restrict
            // this shortcut to normal unit grids, preserving invalid-grid errors.
            let painted = if self.grid == [1, 1] && self.layer.size == crate::tile::DataSize::Nibble
            {
                tile.painted_columns(self.layer, cx, cy)
            } else {
                [u16::MAX; 16]
            };
            let seed = d.seed().wrapping_add(cx as i64 * 65537 + cy as i64 * 4099);
            let mut rng = Random::new(seed);
            let mut provider = Random::new(seed);
            for (dx, mut rows) in painted.into_iter().enumerate() {
                let xx = (cx << 4) + dx as i32;
                if !on_grid(xx, self.grid[0])? {
                    continue;
                }
                while rows != 0 {
                    let dy = rows.trailing_zeros() as i32;
                    rows &= rows - 1;
                    let yy = (cy << 4) + dy;
                    if !on_grid(yy, self.grid[1])? {
                        continue;
                    }
                    // Only the displaced point can fall outside this tile.
                    let Some(read) = &read else { continue };
                    let strength = read((xx & 127) as usize, (yy & 127) as usize) as i32;
                    if !placement_draw(&mut rng, self.density, strength, false)? {
                        continue;
                    }
                    let (x, y) = if self.displacement > 0 {
                        let (x, y) = displace(&mut rng, xx, yy, self.displacement);
                        if d.value(self.layer, x, y) == 0 {
                            continue;
                        }
                        (x, y)
                    } else {
                        (xx, yy)
                    };
                    let index = Self::pick(self.picker.as_ref(), &mut provider)?;
                    let o = &self.objects[index];
                    let Some(place) = Self::placement(&w, o, x, y, &mut rng)? else {
                        continue;
                    };
                    if !o.room(&mut w, place)? {
                        continue;
                    }
                    if w.fits_exported_area(o, place) {
                        o.render(&mut w, place, RenderMode::Normal)?;
                    } else {
                        self.fixups.push((index, place));
                    }
                }
            }
        }
        Ok(())
    }
    fn defers_objects(&self) -> bool {
        true
    }
    fn take_objects(&mut self, out: &mut Vec<ObjectFixup>) {
        out.extend(self.fixups.drain(..).map(|(i, place)| ObjectFixup {
            object: self.objects[i].clone(),
            place,
            wet_leaves: self.wet_leaves,
        }));
    }
    fn discard_fixups(&mut self) {
        self.fixups.clear();
    }
}

/// WPObjectFixup keeps the chosen object and transform across region passes.
#[derive(Clone)]
pub struct ObjectFixup {
    object: Arc<PreparedObject>,
    place: Placement,
    wet_leaves: bool,
}
impl ObjectFixup {
    pub(crate) fn entity_chunks(
        &self,
        (min, max): (i32, i32),
    ) -> std::collections::BTreeSet<(i32, i32)> {
        let o = &self.object;
        let entities = o.entities.iter().filter_map(|(local, _)| {
            let (pos, target) = self.place.entity_target(o, *local, true);
            (min as f64..max as f64).contains(&pos[2]).then_some(target)
        });
        let tiles = o.tile_entities.iter().filter_map(|(local, _)| {
            let (pos, target) = self.place.tile_target(o, *local)?;
            (min..max).contains(&pos[2]).then_some(target)
        });
        entities.chain(tiles).collect()
    }
    pub(crate) fn bounds(&self) -> Result<([i32; 3], [i32; 3])> {
        let corner = |v| {
            self.place
                .transform
                .block(v, self.object.offset, self.place.anchor)
                .ok_or("invalid object bounds")
        };
        let a = corner([0; 3])?;
        let b = corner(self.object.size.map(|n| n - 1))?;
        Ok((
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        ))
    }
    pub(crate) fn apply(
        &self,
        d: &Dimension,
        region: &mut Region,
        p: &mut NamedPalette,
        cache: &mut HashMap<(MaterialId, Transform), MaterialId>,
    ) -> Result<bool> {
        let mut w = Renderer {
            d,
            region,
            p,
            cache,
            wet_leaves: self.wet_leaves,
        };
        if !self.object.room(&mut w, self.place)? {
            return Ok(false);
        }
        let (lo, hi) = self.bounds()?;
        self.object.render(&mut w, self.place, RenderMode::Fixup)?;
        w.region.object_fixups.push((
            [self.place.anchor[0], self.place.anchor[1]],
            [lo[0], lo[1], hi[0], hi[1]],
        ));
        Ok(true)
    }
}
