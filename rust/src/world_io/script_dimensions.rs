// SPDX-License-Identifier: GPL-3.0-or-later
//! Constructor state from World2 and Dimension, independent of height map import.
use super::*;
use crate::object_stream::Field::{Float, Number, Ref};

impl World2 {
    pub fn script_world(id: &str, min: i32, max: i32) -> Result<Self> {
        let mut world = Self::prepare_height_import("Generated World".into(), None)?;
        world.init_world(id, min, max)?;
        Ok(world)
    }

    // WorldIO.migrate keeps the old tile factory and exporter settings in
    // the same arena so their object references survive the conversion.
    pub(super) fn init_world(&mut self, id: &str, min: i32, max: i32) -> Result<()> {
        let platform = platform::Platform::get(id)?;
        if !(platform.min_min_height..=platform.max_min_height).contains(&min)
            || !(platform.min_max_height..=platform.max_max_height).contains(&max)
        {
            return Err(format!(
                "build limits {min}..{max} outside {} limits",
                platform.display_name
            )
            .into());
        }
        let s = &mut self.stream;
        let id = s.text_node(id);
        let platform = s.object("org.pepsoft.worldpainter.Platform", &[("id", Ref(id))]);
        self.source = s.object(
            "org.pepsoft.worldpainter.World2",
            &[
                ("platform", Ref(platform)),
                ("minHeight", Number(min.into())),
                ("maxheight", Number(max.into())),
                ("wpVersion", Number(13)),
                ("createGoodiesChest", Number(1)),
                ("mapFeatures", Number(1)),
                ("difficulty", Number(2)),
                ("allowMerging", Number(1)),
            ],
        );
        Ok(())
    }

    // World2.addDimension also populates the legacy World2.generator field.
    // This is independent of Dimension.generator on current project versions.
    pub fn mark_low_surface(&mut self) -> Result<()> {
        let flat = self.stream.text_node("FLAT");
        self.stream.set_field(self.source, "generator", Ref(flat))
    }

    /// A dimension can be detached while the world's custom slots change.
    /// Rebuild the export palette on attachment, including any cleared slots.
    pub fn attach_script_dimension(&mut self, anchor: Anchor, mut project: ProjectDimension) {
        let d = &mut project.dimension;
        d.terrain_biomes = Default::default();
        for (terrain, h) in self.stream.custom_terrains(self.source) {
            d.set_terrain_biome(terrain, u8::try_from(self.stream.int(h, "biome", -1)).ok());
        }
        for &(_, terrain) in &self.repaired_terrains {
            d.set_terrain_biome(terrain, Some(1));
        }
        self.dimensions.insert(anchor, project);
    }

    pub fn script_dimension(
        &mut self,
        a: &Anchor,
        name: &str,
        seeds: [i64; 2],
        limits: [i32; 3],
        lava: bool,
        init: bool,
    ) -> Result<ProjectDimension> {
        let [seed, mc] = seeds;
        let [min, max, water] = limits;
        let s = &mut self.stream;
        let role = s.text_node(&a.role);
        let anchor = s.object(
            "org.pepsoft.worldpainter.Dimension$Anchor",
            &[
                ("dim", Number(a.dim.into())),
                ("id", Number(a.id.into())),
                ("invert", Number(a.invert.into())),
                ("role", Ref(role)),
            ],
        );
        let generator = if init && a.role == "DETAIL" {
            let kind = ["DEFAULT", "NETHER", "END"]
                .get(a.dim as usize)
                .ok_or("unknown realm")?;
            generator::build(s, &serde_json::json!({"kind":kind,"seed":mc.to_string()}))?
        } else {
            Handle::default()
        };
        let fields = [
            ("id", Ref(s.new_id())),
            ("world", Ref(self.source)),
            ("anchor", Ref(anchor)),
            ("name", Ref(s.text_node(name))),
            ("wpVersion", Number(10)),
            ("scriptDimension", Number(1)),
            ("importWaterHeight", Number(water.into())),
            ("scriptLava", Number(lava.into())),
            ("seed", Number(seed)),
            ("minecraftSeed", Number(mc)),
            ("generator", Ref(generator)),
            ("minHeight", Number(min.into())),
            ("maxHeight", Number(max.into())),
            ("ceilingHeight", Number(max.into())),
            ("subsurfaceMaterial", Ref(s.text_node("STONE_MIX"))),
            ("borderLevel", Number(62)),
            ("borderSize", Number(2)),
            ("gridSize", Number(128)),
            ("biomesConverted", Number(1)),
            ("contourSeparation", Number(10)),
            ("contoursEnabled", Number(1)),
            ("topLayerMinDepth", Number(3)),
            ("topLayerVariation", Number(4)),
            (
                "lastViewPosition",
                Ref(s.object("java.awt.Point", &[("x", Number(0)), ("y", Number(0))])),
            ),
            ("coverSteepTerrain", Number(1)),
            ("scale", Float(1.)),
        ];
        let h = s.object("org.pepsoft.worldpainter.Dimension", &fields);
        Ok(read_dimension(s, h, &mut self.layers)?.1)
    }
}
