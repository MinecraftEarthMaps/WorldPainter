// SPDX-License-Identifier: GPL-3.0-or-later
//! HeightMapTileFactory.setTheme calls SimpleTheme.setMinMaxHeight with
//! HeightTransform.IDENTITY before HeightMapImporter creates the first tile.
use super::*;
use crate::object_stream::Field::{Number, Ref};

struct Limits {
    old_min: i32,
    old_max: i32,
    min: i32,
    max: i32,
}
impl Limits {
    // Terrain range keys refer to exclusive lower boundaries and use
    // maxHeight - 1. HeightFilter endpoints use maxHeight itself.
    fn extend(&self, n: i32, offset: i32) -> i32 {
        let old_end = self.old_max - offset;
        let end = self.max - offset;
        if n < self.old_min {
            self.min - 1
        } else if n == self.old_min {
            self.min
        } else if n == old_end {
            end
        } else if n > old_end {
            end + 1
        } else {
            n.clamp(self.min, end)
        }
    }

    fn resize_filter(&self, s: &mut Stream, filter: Handle) -> Result<Handle> {
        if s.class_name(filter) != Some("org.pepsoft.worldpainter.themes.HeightFilter") {
            return Ok(filter);
        }
        let lo = self.extend(s.int(filter, "startHeight", self.old_min), 0);
        let hi = self.extend(s.int(filter, "stopHeight", self.old_max), 0);
        let resized = s.copy_object(filter)?;
        set_height_filter(
            s,
            resized,
            self.min,
            self.max,
            lo,
            hi,
            s.int(filter, "feather", 0) != 0,
        )?;
        Ok(resized)
    }
}

// HeightFilter stores both input and derived bounds, including the two
// feathered shoulders. The same fields are persisted on the default frost band.
pub(super) fn set_height_filter(
    s: &mut Stream,
    h: Handle,
    min: i32,
    max: i32,
    lo: i32,
    hi: i32,
    feather: bool,
) -> Result<()> {
    let (start, full_start) = if !feather {
        (lo, lo)
    } else if lo > min {
        ((lo - 2).max(min), lo + 2)
    } else {
        (min, min)
    };
    let (full_end, end) = if !feather {
        (hi, hi)
    } else if hi < max - 1 {
        (hi - 2, (hi + 2).min(max - 1))
    } else {
        (max - 1, max - 1)
    };
    for (field, n) in [
        ("startHeight", lo),
        ("stopHeight", hi),
        ("start", start),
        ("fullStart", full_start),
        ("fullEnd", full_end),
        ("end", end),
    ] {
        s.set_field(h, field, Number(n.into()))?;
    }
    s.set_field(h, "feather", Number(feather.into()))
}

impl Stream {
    pub(super) fn resize_import_theme(&mut self, h: Handle, min: i32, max: i32) -> Result<()> {
        if h == Handle::default() {
            return Ok(());
        }
        let limits = Limits {
            old_min: self.int(h, "minHeight", 0),
            old_max: self.int(h, "maxHeight", max),
            min,
            max,
        };
        if (min, max) == (limits.old_min, limits.old_max) {
            return Ok(());
        }
        self.set_field(h, "minHeight", Number(min.into()))?;
        self.set_field(h, "maxHeight", Number(max.into()))?;
        if self.class_name(h) != Some("org.pepsoft.worldpainter.themes.SimpleTheme") {
            return Ok(());
        }
        let water = self.int(h, "waterHeight", 62).clamp(min, max - 1);
        self.set_field(h, "waterHeight", Number(water.into()))?;
        let ranges = self.reference(h, "terrainRanges");
        let table: Vec<_> = if ranges != Handle::default() {
            let mut bands = BTreeMap::new();
            for (key, terrain) in self.entries(ranges)? {
                let z = limits.extend(self.int(key, "value", limits.old_min - 1), 1);
                bands.insert(z, terrain);
            }
            let (&first, &terrain) = bands.first_key_value().ok_or("empty terrain ranges")?;
            if first >= min {
                bands.remove(&first);
                bands.insert(min - 1, terrain);
            }
            let table = (min..max)
                .map(|z| *bands.range(..z).next_back().unwrap().1)
                .collect();
            let entries = bands
                .into_iter()
                .map(|(z, t)| (self.boxed_int(z), t))
                .collect();
            let map = self.map_node(entries);
            self.set_field(h, "terrainRanges", Ref(map))?;
            self.set_field(h, "resizedRanges", Number(1))?;
            table
        } else {
            let old: Vec<_> = self
                .elements(self.reference(h, "terrainRangesTable"))
                .collect();
            if old.is_empty() {
                return Err("empty theme terrain table".into());
            }
            (min..max)
                .map(|z| old[(z.saturating_sub(limits.old_min).max(0) as usize).min(old.len() - 1)])
                .collect()
        };
        let table = self.append_node(Node::Objects(table, Handle::default()));
        self.set_field(h, "terrainRangesTable", Ref(table))?;
        let layers = self.reference(h, "layerMap");
        if layers != Handle::default() {
            let mut entries = Vec::new();
            for (filter, layer) in self.entries(layers)? {
                entries.push((limits.resize_filter(self, filter)?, layer));
            }
            let map = self.map_node(entries);
            self.set_field(h, "layerMap", Ref(map))?;
        }
        Ok(())
    }
}

// A script can call Dimension.applyTheme for every column. Keep the decoded
// noise generator and height-filter tables alive across those calls.
pub struct DimensionTheme(pub(super) crate::master::theme::Theme);

// Observed columns must be written by the JS Tile setters, since a listener
// can inspect or modify the next layer before its turn. The ordinary path
// applies the same sequence directly and reports just a change count.
pub enum ThemeWrites {
    Count(usize),
    Live {
        terrain: u8,
        simple: bool,
        layers: Vec<(Layer, u8)>,
    },
}

impl DimensionTheme {
    pub fn apply_at(
        &self,
        world: &mut World2,
        anchor: &Anchor,
        detached: Option<&mut Dimension>,
        x: i32,
        y: i32,
    ) -> Result<()> {
        self.script_apply_at(world, anchor, detached, x, y, false)
            .map(|_| ())
    }

    // A callback can itself apply a theme. Consume the shared random stream
    // only when the corresponding bit layer is reached.
    pub fn sample_bit(level: u8) -> bool {
        crate::master::theme::sample_bit(level)
    }

    pub fn script_apply_at(
        &self,
        world: &mut World2,
        anchor: &Anchor,
        detached: Option<&mut Dimension>,
        x: i32,
        y: i32,
        live: bool,
    ) -> Result<ThemeWrites> {
        let paint = if let crate::master::theme::Theme::Fancy(fancy) = &self.0 {
            let d = match detached.as_deref() {
                Some(grid) => grid,
                None => {
                    &world
                        .dimensions
                        .get(anchor)
                        .ok_or("unknown dimension")?
                        .dimension
                }
            };
            Some(fancy.paint(Some(world), x, y, d.height_at(x, y)))
        } else {
            None
        };
        let d = match detached {
            Some(grid) => grid,
            None => {
                &mut world
                    .dimensions
                    .get_mut(anchor)
                    .ok_or("unknown dimension")?
                    .dimension
            }
        };
        let Some((tile, u, v)) = d.at_mut(x, y) else {
            return Ok(ThemeWrites::Count(0));
        };
        let simple = paint.is_none();
        let (terrain, levels) = match (&self.0, paint.as_ref()) {
            (crate::master::theme::Theme::Simple(theme), _) => {
                let (z, t) = theme.column(tile, u, v);
                (t.0, Some((theme, z)))
            }
            (_, Some(p)) => (p.terrain.0, None),
            _ => unreachable!(),
        };
        let mut layers = Vec::new();
        let mut changes = 0;
        if !live && (!simple || tile.terrain(u, v) != terrain) {
            tile.set_terrain(u, v, terrain);
            changes += 1;
        }
        let mut write = |layer, value| {
            if live {
                layers.push((layer, value));
            } else if (!simple || tile.value(layer, u, v) != value)
                && tile.write_layer_value(layer, u, v, value)
            {
                changes += 1;
            }
        };
        if let Some((theme, z)) = levels {
            theme.visit_layers(z, live, &mut write);
        } else if let Some(p) = paint {
            p.visit_layers(&mut write);
        }
        Ok(if live {
            ThemeWrites::Live {
                terrain,
                simple,
                layers,
            }
        } else {
            ThemeWrites::Count(changes)
        })
    }

    pub fn apply(&self, tile: &mut Tile, x: usize, y: usize) {
        self.0.apply(tile, x, y)
    }
}
impl World2 {
    pub fn compile_simple_theme(
        &mut self,
        settings: super::script_theme::SimpleTheme,
        keys: &HashMap<usize, Layer>,
    ) -> Result<DimensionTheme> {
        // Only layer registrations and the compiled arrays outlive this
        // operation. A standalone theme does not replace the tile factory.
        let start = self.stream.checkpoint();
        let result = self
            .build_simple_theme(settings, keys)
            .and_then(|h| self.compile_standalone(h));
        self.stream
            .retain_part(start, self.layers.values_mut().map(|(_, h)| h));
        result
    }

    fn compile_standalone(&self, h: Handle) -> Result<DimensionTheme> {
        let min = self.stream.int(h, "minHeight", 0);
        let max = self.stream.int(h, "maxHeight", 0);
        if !(1..=65536).contains(&(i64::from(max) - i64::from(min))) {
            return Err("invalid theme height range".into());
        }
        let dimension = Dimension::new(Realm::Normal, 0, min, max);
        self.compile_theme(h, Handle::default(), &dimension)
    }

    pub fn dimension_theme(&mut self, anchor: &Anchor) -> Result<DimensionTheme> {
        use crate::master::{factory_theme, theme::Theme};
        let project = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        let d = &project.dimension;
        let s = &self.stream;
        let factory = s.reference(project.source, "tileFactory");
        let h = if factory == Handle::default() {
            let theme = s.reference(project.source, "importTheme");
            if theme == Handle::default() {
                let water = s
                    .number(project.source, "importWaterHeight")
                    .ok_or("missing tile factory")?;
                let (min, max) = d.build_limits();
                return Ok(DimensionTheme(Theme::imported(
                    d.seed(),
                    min,
                    max,
                    water as i32,
                )));
            }
            theme
        } else {
            factory_theme(s, factory)
        };
        // Detail worlds may have an unpainted theme layer missing from the
        // tile layer registry. Register it only when the script uses it.
        for (_, key) in s.entries(s.reference(h, "layerMap"))? {
            layer(s, key, &mut self.layers)?;
        }
        let snow = s.reference(h, "snowLayer");
        if snow != Handle::default() {
            layer(s, snow, &mut self.layers)?;
        }
        self.compile_theme(h, factory, d)
    }

    fn compile_theme(&self, h: Handle, factory: Handle, d: &Dimension) -> Result<DimensionTheme> {
        use crate::master::theme::Theme;
        let mut pending = std::collections::BTreeSet::new();
        let theme = Theme::load(self, h, factory, None, d, &mut pending)?;
        if let Some(reason) = pending.into_iter().next() {
            return Err(reason.into());
        }
        Ok(DimensionTheme(theme))
    }
}
