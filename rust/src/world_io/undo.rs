// SPDX-License-Identifier: GPL-3.0-or-later
//! Script UndoManager frames. The dimension shares its tile table and tile
//! buffers until the first edit. Properties and tile membership stay live.
use super::*;
use crate::object_stream::Field;
use std::collections::HashSet;

pub struct UndoFrame {
    source: Handle,
    saved: Dimension,
    managed: Handle,
    removed: HashSet<(i32, i32)>,
}

impl World2 {
    pub fn dimension_snapshot(&mut self, anchor: &Anchor) -> Result<ProjectDimension> {
        let p = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        Ok(ProjectDimension {
            dimension: p.dimension.clone(),
            minecraft_seed: p.minecraft_seed,
            ceiling_height: p.ceiling_height,
            custom_biomes: p.custom_biomes.clone(),
            source: self.stream.copy_object(p.source)?,
        })
    }

    pub fn undo_frame(&self, anchor: &Anchor) -> Result<UndoFrame> {
        let p = self.dimensions.get(anchor).ok_or("unknown dimension")?;
        Ok(UndoFrame {
            source: p.source,
            saved: p.dimension.clone(),
            managed: self.stream.reference(p.source, "managedAttributes"),
            removed: HashSet::new(),
        })
    }
}

impl UndoFrame {
    pub fn unregister_tile(&mut self, x: i32, y: i32) {
        self.removed.insert((x, y));
    }

    /// Swap rather than copy so this frame can be replayed in either direction.
    pub fn exchange(
        &mut self,
        world: &mut World2,
        anchor: &Anchor,
    ) -> Result<(bool, Vec<(i32, i32, u8)>)> {
        let p = world
            .dimensions
            .get_mut(anchor)
            .ok_or("unknown dimension")?;
        if p.source != self.source {
            return Err("undo frame belongs to a different dimension".into());
        }
        let current = world.stream.reference(p.source, "managedAttributes");
        let changed = current != self.managed;
        if changed {
            world
                .stream
                .set_field(p.source, "managedAttributes", Field::Ref(self.managed))?;
            self.managed = current;
        }
        let changes = p.dimension.exchange_buffers(&mut self.saved, &self.removed);
        Ok((changed, changes))
    }
}
