// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep seed identities in the project arena. Parent and child may form
//! cycles, so allocate a node before resolving either link.
use super::{Field::*, *};
use crate::dimension::Dimension;
use serde_json::{json, Value};

const RIVER: &str = "org.pepsoft.worldpainter.themes.impl.fancy.RiverNode";

impl Stream {
    fn seed_handle(&self, id: usize) -> Result<Handle> {
        let h = Handle(id);
        if id == 0
            || (id < self.nodes.len()
                && (self.class_name(h) == Some(RIVER)
                    || self.instance_of(h, "org.pepsoft.worldpainter.gardenofeden.Seed")))
        {
            Ok(h)
        } else {
            Err("unknown garden seed".into())
        }
    }
    pub fn script_seed(&mut self, id: Option<usize>, update: &Value) -> Result<Value> {
        let Some(id) = id else {
            let pos = self.object("javax.vecmath.Point3i", &[]);
            return Ok(json!(self.object(RIVER, &[("location", Ref(pos))]).0));
        };
        let h = self.seed_handle(id)?;
        if id == 0 {
            return Err("null seed".into());
        }
        let p = self.reference(h, "location");
        if update.is_null() {
            return Ok(json!({
                "river":self.class_name(h)==Some(RIVER),
                "parent":self.reference(h,"parent").0, "child":self.reference(h,"child").0,
                "location":(["x","y","z"].map(|k|self.int(p,k,0))),
                "area":self.int(h,"crossSectionalArea",0),"category":self.int(h,"category",0),
                "time":self.int(h,"germinationTime",0),"sprouted":self.int(h,"sprouted",0)!=0,
                "seed":self.number(h,"seed").unwrap_or(0).to_string()
            }));
        }
        let (parent, child, xyz, area, time, sprouted): (usize, usize, [i32; 3], i32, i32, bool) =
            serde::Deserialize::deserialize(update)?;
        if self.class_name(h) == Some(RIVER) {
            self.set_field(h, "parent", Ref(self.seed_handle(parent)?))?;
            self.set_field(h, "child", Ref(self.seed_handle(child)?))?;
            self.set_field(h, "crossSectionalArea", Number(area.into()))?;
            self.set_field(h, "category", Number(5))?;
            self.set_field(h, "seed", Number(0))?;
        }
        self.set_field(h, "germinationTime", Number(time.into()))?;
        self.set_field(h, "sprouted", Number(sprouted.into()))?;
        for (key, v) in ["x", "y", "z"].into_iter().zip(xyz) {
            self.set_field(p, key, Number(v.into()))?;
        }
        Ok(Value::Null)
    }
    pub fn script_tile_seeds(
        &mut self,
        d: &mut Dimension,
        x: i32,
        y: i32,
        update: &Value,
    ) -> Result<Value> {
        let old = d.tile(x, y).ok_or("missing tile")?.seeds;
        if update.is_null() {
            if old == Handle::default() {
                return Ok(Value::Null);
            }
            return Ok(json!(self
                .set_elements(old)?
                .into_iter()
                .map(|h| h.0)
                .collect::<Vec<_>>()));
        }
        let ids: Vec<usize> = serde::Deserialize::deserialize(update)?;
        let seeds = ids
            .into_iter()
            .map(|id| self.seed_handle(id))
            .collect::<Result<Vec<_>>>()?;
        // Membership is copy-on-write for tile undo frames and snapshots.
        let set = self.object("java.util.HashSet", &[]);
        if let Node::Object { annotations, .. } = &mut self.nodes[set.0] {
            *annotations = seeds;
        }
        d.ensure_tile(x, y).seeds = set;
        Ok(Value::Null)
    }
}
