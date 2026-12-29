// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractTunnelLayerExporter.addFeatures and the floor/roof dimension views.
use super::*;
use crate::{
    ground_cover::GroundCover,
    mixed_material::NoiseHeightMap,
    objects::layer::Bo2LayerExporter,
    plants::PlantLayer,
    tile::{DECIDUOUS, JUNGLE, PINE, SWAMP},
    trees::TreesExporter,
};

pub(crate) fn settings(s: &Stream, h: Handle, roof: bool) -> Result<Vec<(Handle, Handle)>> {
    if !roof && s.int(h, "wpVersion", 0) < 2 {
        return s.entries(s.reference(h, "floorLayers"));
    }
    let field = if roof {
        "orderedRoofLayers"
    } else {
        "orderedFloorLayers"
    };
    Ok(s.list(s.reference(h, field))?
        .into_iter()
        .map(|v| (s.reference(v, "layer"), v))
        .collect())
}
enum Kind {
    Cover(Box<GroundCover>),
    Plants(PlantLayer),
    Trees(TreesExporter),
    Objects(Box<Bo2LayerExporter>),
}
struct Item {
    kind: Kind,
    min: i32,
    max: i32,
    level: i32,
    variation: Option<NoiseHeightMap>,
    hash: i64,
}
#[derive(Default)]
pub(super) struct Decorations {
    floor: Vec<Item>,
    roof: Vec<Item>,
    flood: i32,
    fixup_view: Option<Dimension>,
}
impl Decorations {
    pub fn load(
        w: &World2,
        d: &Dimension,
        h: Handle,
        custom: bool,
        p: &mut NamedPalette,
        pending: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let s = &w.stream;
        let mut out = Self {
            flood: s.int(h, "floodLevel", i32::MIN),
            ..Default::default()
        };
        if s.int(h, "wpVersion", 0) < 1 && out.flood == 0 {
            out.flood = i32::MIN;
        }
        for roof in [false, true] {
            if !roof && custom {
                continue;
            }
            for (i, (key, cfg)) in settings(s, h, roof)?.into_iter().enumerate() {
                let id = s.layer_id(key)?;
                let &(layer, _) = w.layers.get(id).ok_or("unregistered tunnel layer")?;
                let kind = match s.class_name(key).and_then(|v| v.rsplit('.').next()) {
                    Some("GroundCoverLayer") => {
                        Kind::Cover(Box::new(GroundCover::read(w, d, p, layer, key)?))
                    }
                    Some("PlantLayer") => {
                        if let Some(l) = PlantLayer::read(w, layer, key)? {
                            Kind::Plants(l)
                        } else {
                            continue;
                        }
                    }
                    Some("Bo2Layer") => {
                        Kind::Objects(Box::new(Bo2LayerExporter::read(w, layer, key, p)?))
                    }
                    _ if matches!(layer, PINE | DECIDUOUS | SWAMP | JUNGLE) => {
                        Kind::Trees(TreesExporter::read(s, Handle::default(), layer, id, 0, 0)?)
                    }
                    _ => {
                        pending.insert(format!("unsupported incidental layer {id}"));
                        continue;
                    }
                };
                let noise = s.reference(cfg, "variation");
                let variation = (noise != Handle::default())
                    .then(|| NoiseHeightMap::load(s, noise, d.seed().wrapping_add(i as i64)))
                    .transpose()?;
                let hash = id
                    .encode_utf16()
                    .fold(0i32, |v, c| v.wrapping_mul(31).wrapping_add(c as i32))
                    as i64;
                let list = if roof { &mut out.roof } else { &mut out.floor };
                list.push(Item {
                    kind,
                    hash,
                    variation,
                    min: s.int(cfg, "minLevel", i32::MIN),
                    max: s.int(cfg, "maxLevel", i32::MAX),
                    level: s.int(cfg, "intensity", 50),
                });
            }
        }
        Ok(out)
    }
    pub fn margin(&self) -> i32 {
        self.floor
            .iter()
            .chain(&self.roof)
            .filter_map(|item| {
                if let Kind::Objects(o) = &item.kind {
                    Some(o.margin())
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(1)
    }
    pub fn apply(
        &mut self,
        shape: &Shape,
        d: &Dimension,
        r: &mut Region,
        p: &mut NamedPalette,
    ) -> Result<()> {
        if self.floor.is_empty() && self.roof.is_empty() {
            return Ok(());
        }
        let (min, max) = d.build_limits();
        let axis = min + max - 1;
        let mut chunks = r.chunks.keys().copied().collect::<Vec<_>>();
        chunks.sort_unstable_by_key(|&(x, y)| (x >> 3, y >> 3, x, y));
        let mut columns = Vec::new();
        for (cx, cy) in chunks {
            let Some(t) = d.tile(cx >> 3, cy >> 3) else {
                continue;
            };
            if !t.layers().any(|l| l == shape.layer) {
                continue;
            }
            for x in cx * 16..cx * 16 + 16 {
                for y in cy * 16..cy * 16 + 16 {
                    if d.value(shape.layer, x, y) != 0 {
                        if let Some(c) = shape.column(d, x, y) {
                            columns.push(c);
                        }
                    }
                }
            }
        }
        if columns.is_empty() {
            return Ok(());
        }
        for roof in [false, true] {
            let list = if roof {
                &mut self.roof
            } else {
                &mut self.floor
            };
            if list.is_empty() {
                continue;
            }
            let mut view = d.clone();
            let mut counts = Vec::new();
            if roof {
                let (rx, ry) = r.coords;
                let pad = list
                    .iter()
                    .filter_map(|i| {
                        if let Kind::Objects(o) = &i.kind {
                            Some(o.margin())
                        } else {
                            None
                        }
                    })
                    .max()
                    .unwrap_or(1);
                let pad = (pad + 7) / 8;
                for t in d.tiles_in(
                    [rx * 4 - pad, ry * 4 - pad],
                    [rx * 4 + 3 + pad, ry * 4 + 3 + pad],
                ) {
                    let dest = view.ensure_tile(t.x, t.y);
                    for u in 0..128 {
                        for v in 0..128 {
                            dest.set_height(u, v, axis as f32 - t.height(u, v));
                            dest.set_water_level(u, v, min);
                        }
                    }
                }
                counts.extend(
                    r.chunks
                        .values()
                        .map(|c| (c.nbt.entities.len(), c.nbt.block_entities.len())),
                );
                flip(r, p)?;
            }
            for c in &columns {
                if let Some((t, u, v)) = view.at_mut(c.x, c.y) {
                    t.set_height(u, v, if roof { axis - c.roof - 1 } else { c.floor } as f32);
                    if !roof {
                        t.set_water_level(u, v, self.flood.clamp(min, max - 1));
                    }
                }
            }
            for c in &columns {
                let (x, y) = (c.x, c.y);
                let z = if roof { c.roof } else { c.floor + 1 };
                let pos = [x, y, if roof { axis - z } else { z }];
                for item in list.iter_mut() {
                    if z < item.min || z > item.max {
                        continue;
                    }
                    let strength = if let Some(noise) = &item.variation {
                        (item.level as f64 + noise.variation(x, y, z as f32) + 0.5)
                            .floor()
                            .clamp(0., 100.) as i32
                    } else {
                        item.level
                    };
                    if strength <= 0 {
                        continue;
                    }
                    let seed = d.seed().wrapping_add(
                        x as i64 + y as i64 * 4099 + pos[2] as i64 * 65537 + item.hash,
                    );
                    match &mut item.kind {
                        Kind::Cover(l) => l.incidental(&view, r, p, pos),
                        Kind::Trees(l) => l.incidental(&view, r, p, pos, strength)?,
                        Kind::Plants(l) => l.incidental(&view, r, p, pos, strength, seed)?,
                        Kind::Objects(l) => l.incidental(&view, r, p, pos, strength, seed)?,
                    }
                }
            }
            if roof {
                flip(r, p)?;
                for (chunk, initial) in r.chunks.values_mut().zip(counts) {
                    crate::ceiling::flip_entities(chunk, axis, initial);
                }
                for item in list {
                    if let Kind::Objects(o) = &mut item.kind {
                        o.discard_fixups();
                    }
                }
            } else if list.iter().any(|i| matches!(i.kind, Kind::Objects(_))) {
                self.fixup_view = Some(view);
            }
        }
        Ok(())
    }
    pub fn defers_objects(&self) -> bool {
        self.floor
            .iter()
            .any(|i| matches!(i.kind, Kind::Objects(_)))
    }
    pub fn take_objects(&mut self, out: &mut Vec<crate::objects::layer::ObjectFixup>) {
        self.fixup_view = None;
        for i in &mut self.floor {
            if let Kind::Objects(o) = &mut i.kind {
                o.take_objects(out);
            }
        }
    }
    pub fn finish(&mut self, r: &mut Region, p: &mut NamedPalette) -> Result<()> {
        if let Some(view) = self.fixup_view.take() {
            for item in &mut self.floor {
                if let Kind::Objects(o) = &mut item.kind {
                    o.finish(&view, r, p)?;
                }
            }
        }
        Ok(())
    }
    pub fn discard(&mut self) {
        self.fixup_view = None;
        for item in &mut self.floor {
            if let Kind::Objects(o) = &mut item.kind {
                o.discard_fixups();
            }
        }
    }
}
fn flip(r: &mut Region, p: &mut NamedPalette) -> Result<()> {
    let mut ids = Vec::with_capacity(p.state_count());
    for i in 0..p.state_count() {
        ids.push(p.intern(&crate::ceiling::inverted(p.state(i as u16)))?);
    }
    for c in r.chunks.values_mut() {
        for col in &mut c.columns {
            col.reverse();
            for id in col {
                *id = ids[*id as usize];
            }
        }
    }
    Ok(())
}
