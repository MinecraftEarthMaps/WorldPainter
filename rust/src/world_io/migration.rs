// SPDX-License-Identifier: GPL-3.0-or-later
//! World.readObject and WorldIO.migrate for projects predating World2.
use super::*;
use crate::{
    master::{factory_theme, HEIGHT_MAP_FACTORY},
    object_stream::Field::{Number, Ref},
    resources,
};

impl World2 {
    pub(super) fn migrate_original(&mut self) -> Result<()> {
        let old = self.source;
        let (anchor, project) = self
            .dimensions
            .first_key_value()
            .ok_or("missing legacy surface")?;
        let anchor = anchor.clone();
        let d = &project.dimension;
        let (min, max) = d.build_limits();
        let seeds = [d.seed(), project.minecraft_seed];
        let s = &self.stream;
        let factory = s.reference(old, "tileFactory");
        let water = s.int(factory_theme(s, factory), "waterHeight", 62);
        let low = s.instance_of(factory, HEIGHT_MAP_FACTORY) && water < 32;
        let flat = low && crate::master::base_height(s, factory).is_some_and(|z| z < 32.);
        let settings = s.reference(old, "layerSettings");
        let deposits = s
            .entries(settings)?
            .into_iter()
            .find_map(|(key, value)| {
                (s.class_name(key) == Some("org.pepsoft.worldpainter.layers.Resources"))
                    .then_some(value)
            })
            .unwrap_or_default();
        let minimum = resources::configured_minimum(s, old, deposits).unwrap_or_default();
        let mut rows = if deposits == Handle::default() {
            resources::defaults(d, 0, true)
        } else {
            resources::saved(s, deposits)?
        };
        resources::restore_terrain(&mut rows, true);
        let original = s.string_field(old, "subsurfaceMaterial");
        let chest = original.is_none() || s.int(old, "createGoodiesChest", 0) != 0;
        let subsurface = match original {
            None | Some("RESOURCES") => "STONE",
            Some(material) => material,
        }
        .to_owned();
        let border = s.string_field(old, "border").map(str::to_owned);
        self.init_world("org.pepsoft.mcregion", min, max)?;
        // World2.addDimension checks water alone for the deprecated world
        // generator. WorldIO also checks the base for the actual dimension.
        if low {
            self.mark_low_surface()?;
        }
        let dim = self
            .script_dimension(&anchor, "Surface", seeds, [min, max, water], false, true)?
            .source;
        let s = &mut self.stream;
        let west = s.text_node("WEST");
        for (field, value) in [
            ("upIs", Ref(west)),
            ("askToRotate", Number(1)),
            ("dontAskToConvertToAnvil", Number(0)),
            ("allowMerging", Number(0)),
            ("createGoodiesChest", Number(chest.into())),
            ("importedFrom", Ref(s.reference(old, "importedFrom"))),
        ] {
            s.set_field(self.source, field, value)?;
        }
        let material = s.text_node(&subsurface);
        s.set_field(dim, "subsurfaceMaterial", Ref(material))?;
        s.set_field(dim, "tileFactory", Ref(factory))?;
        s.set_field(dim, "layerSettings", Ref(settings))?;
        s.set_field(dim, "contoursEnabled", Number(0))?;
        s.set_field(dim, "populate", Number(s.int(old, "populate", 0).into()))?;
        if let Some(name) = border {
            // World.Border and Dimension.Border have distinct Java classes.
            let name = s.text_node(&name);
            s.set_field(dim, "border", Ref(name))?;
        }
        for (flag, field) in [("darkLevel", "roofType"), ("bedrockWall", "wallType")] {
            if s.int(old, flag, 0) != 0 {
                let bedrock = s.text_node("BEDROCK");
                s.set_field(dim, field, Ref(bedrock))?;
            }
        }
        // Keep read_tile's legacy layer conversion and the existing tile order.
        // The obsolete root must not pin the original tile arrays after compaction.
        for root in &mut s.roots {
            if *root == old {
                *root = self.source;
            }
        }
        let project = self.dimensions.get_mut(&anchor).unwrap();
        project.source = dim;
        project.dimension.border = crate::border::Border::load(s, dim)?;
        if flat {
            let preset = crate::superflat::Preset::default_for(0);
            self.set_script_generator(
                &anchor,
                &serde_json::json!({"kind":"FLAT","settings":preset}),
            )?;
        }
        self.set_script_settings(
            &anchor,
            "Resources",
            &layer_settings::resource_data(minimum, rows),
            None,
        )?;
        self.init_legacy_history(true)
    }
}
