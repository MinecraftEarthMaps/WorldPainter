// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use worldpainter::world_io::ProjectDimension;

pub(super) struct Loose {
    owner: usize,
    anchor: Anchor,
    project: ProjectDimension,
}

pub(super) fn lookup<'a>(
    slots: &'a [Option<Loose>],
    slot: usize,
    wi: usize,
    anchor: &Anchor,
) -> Result<&'a worldpainter::dimension::Dimension> {
    let d = slots
        .get(slot)
        .and_then(Option::as_ref)
        .filter(|d| d.owner == wi && &d.anchor == anchor)
        .ok_or("invalid detached dimension")?;
    Ok(&d.project.dimension)
}

impl Host {
    pub(super) fn snapshot_slot(&mut self, owner: usize, anchor: Anchor) -> Result<Value> {
        let project = self.worlds[owner].dimension_snapshot(&anchor)?;
        let slot = self.loose.len();
        self.loose.push(Some(Loose {
            owner,
            anchor,
            project,
        }));
        Ok(json!(slot))
    }

    pub(super) fn capture_snapshot_tiles(
        &mut self,
        owner: usize,
        anchor: &Anchor,
        slot: usize,
    ) -> Result<Value> {
        let snapshot = self
            .loose
            .get_mut(slot)
            .and_then(Option::as_mut)
            .filter(|p| p.owner == owner && &p.anchor == anchor)
            .ok_or("unknown snapshot dimension")?;
        let source = self.worlds[owner]
            .dimensions
            .get(anchor)
            .ok_or("unknown dimension")?;
        snapshot
            .project
            .dimension
            .capture_snapshot_tiles(&source.dimension);
        Ok(Value::Null)
    }

    pub(super) fn loose_slot(&self, owner: &Value, route: &Value) -> Result<usize> {
        let slot = index(&route["loose"])?;
        lookup(
            &self.loose,
            slot,
            index(owner)?,
            &serde_json::from_value(route.clone())?,
        )?;
        Ok(slot)
    }

    // A constructor does not register the dimension. Give existing native methods
    // its view only for this synchronous request, even if an attached sibling
    // uses the same anchor. Restore the old view on both success and failure.
    pub(super) fn invoke_loose(&mut self, a: Value, slot: usize) -> Result<Value> {
        let Loose {
            owner,
            anchor,
            project,
        } = self.loose[slot].take().unwrap();
        let key = (owner, anchor.clone());
        let cached = self.themes.remove(&key);
        let dims = &mut self.worlds[owner].dimensions;
        let old = dims.insert(anchor.clone(), project);
        let result = self.dispatch(a);
        let dims = &mut self.worlds[owner].dimensions;
        let project = dims.remove(&anchor).unwrap();
        if let Some(p) = old {
            dims.insert(anchor.clone(), p);
        }
        self.themes.remove(&key);
        if let Some(theme) = cached {
            self.themes.insert(key, theme);
        }
        self.loose[slot] = Some(Loose {
            owner,
            anchor,
            project,
        });
        result
    }

    pub(super) fn dimension_registry(&mut self, a: &Value) -> Result<Value> {
        let op = string(&a[0])?;
        if op == "newWorld" {
            let world = World2::script_world(
                string(&a[1])?,
                serde_json::from_value(a[2].clone())?,
                serde_json::from_value(a[3].clone())?,
            )?;
            let wi = self.worlds.len();
            self.worlds.push(world);
            return Ok(json!({"index":wi}));
        }
        let owner = index(&a[1])?;
        let anchor: Anchor = serde_json::from_value(a[2].clone())?;
        if op == "attachDimension" {
            let slot = self.loose_slot(&a[1], &a[2])?;
            let world = &mut self.worlds[owner];
            if world.dimensions.contains_key(&anchor) {
                return Err("dimension already exists".into());
            }
            if anchor.dim == 0 && a[3] == true {
                world.mark_low_surface()?;
            }
            let project = self.loose[slot].take().unwrap().project;
            world.attach_script_dimension(anchor, project);
            return Ok(Value::Null);
        }
        let world = self.worlds.get_mut(owner).ok_or("unknown world")?;
        let project = match op {
            "newDimension" => world.script_dimension(
                &anchor,
                string(&a[3])?,
                [string(&a[4])?.parse()?, string(&a[5])?.parse()?],
                serde_json::from_value(a[6].clone())?,
                a[7] == true,
                a[8] == true,
            )?,
            "removeDimension" => {
                self.themes.remove(&(owner, anchor.clone()));
                world
                    .dimensions
                    .remove(&anchor)
                    .ok_or("missing dimension")?
            }
            _ => return Err("unknown dimension operation".into()),
        };
        let slot = self
            .loose
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.loose.len());
        if slot == self.loose.len() {
            self.loose.push(None);
        }
        self.loose[slot] = Some(Loose {
            owner,
            anchor,
            project,
        });
        Ok(json!(slot))
    }
}
