// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::assets::LayerAsset, *};
use std::collections::HashMap;
use worldpainter::world_io::script_theme::SimpleTheme;

impl Host {
    pub(super) fn config_theme(&mut self, config: usize) -> Result<Value> {
        let bytes = self.configs.get(config).ok_or("unknown configuration")?;
        let s = Stream::read(bytes.as_slice())?;
        let h = s.reference(
            *s.roots.first().ok_or("empty configuration")?,
            "heightMapDefaultTheme",
        );
        let mut members = HashMap::new();
        s.read_script_theme(h, |key| {
            if let Some(info) = members.get(&key) {
                return Ok(Value::clone(info));
            }
            let data = if let Some(layer) = s.builtin_layer(key) {
                json!({"index":LayerAsset::builtin_reference(&mut self.layers,layer)})
            } else {
                let (asset, mut data) = LayerAsset::embedded(&s, key, &mut self.terrains)?;
                data["index"] = json!(self.layers.len());
                self.layers.push(asset);
                data
            };
            members.insert(key, data.clone());
            Ok(data)
        })
    }
    pub(super) fn bind_theme(&mut self, wi: usize, data: &Value) -> Result<Handle> {
        if data["fancy"] == true {
            return self.bind_fancy(wi, None, data);
        }
        let (settings, keys) = self.theme_members(wi, data)?;
        self.worlds[wi].build_simple_theme(settings, &keys)
    }
    fn bind_fancy(&mut self, wi: usize, factory: Option<Handle>, data: &Value) -> Result<Handle> {
        let settings: worldpainter::world_io::script_theme::FancySettings =
            serde_json::from_value(data.clone())?;
        let snow = self.bind_layer(wi, settings.snow)?;
        self.worlds[wi].build_fancy_theme(
            factory,
            settings,
            snow,
            serde_json::from_value(data["rows"].clone())?,
            index(&data["root"])?,
        )
    }
    pub(super) fn theme_members(
        &mut self,
        wi: usize,
        data: &Value,
    ) -> Result<(SimpleTheme, HashMap<usize, worldpainter::tile::Layer>)> {
        self.worlds.get(wi).ok_or("unknown world")?;
        let settings: SimpleTheme = serde_json::from_value(data.clone())?;
        let mut keys = HashMap::new();
        for i in settings.layer_indices() {
            if let std::collections::hash_map::Entry::Vacant(e) = keys.entry(i) {
                e.insert(self.bind_layer(wi, i)?);
            }
        }
        Ok((settings, keys))
    }
}

impl Host {
    pub(super) fn factory_method(
        &mut self,
        wi: usize,
        anchor: Anchor,
        method: &str,
        arg: &Value,
    ) -> Result<Value> {
        let world = self.worlds.get_mut(wi).ok_or("unknown world")?;
        let f = world.script_factory(&anchor)?;
        if f == Handle::default() {
            return Ok(Value::Null);
        }
        let s = &world.stream;
        match method {
            "factoryInfo" => Ok(json!({
                "fancy":s.class_name(s.reference(f,"theme")).is_some_and(|n|n.contains(".themes.impl.fancy.")),
                "seed":s.number(f,"seed").unwrap_or(0).to_string(),
                "min":s.number(f,"minHeight").unwrap_or(0),
                "max":s.number(f,"maxHeight").unwrap_or(256),
                "lava":s.number(f,"floodWithLava").unwrap_or(0)!=0
            })),
            "factoryMapRows" => Ok(serde_json::to_value(world.factory_map_rows(f))?),
            "factoryRaster" => {
                world.set_raster_factory(f, self.height_maps.get(index(arg)?)?.clone());
                Ok(Value::Null)
            }
            "factorySetMap" => {
                world.set_factory_map(f, serde_json::from_value(arg.clone())?)?;
                Ok(Value::Null)
            }
            "factoryResize" => {
                world.resize_factory(f, serde_json::from_value(arg.clone())?)?;
                self.themes.remove(&(wi, anchor));
                Ok(Value::Null)
            }
            "factoryHeights" => {
                Ok(json!({"index":self.height_maps.store(world.factory_heights(f)?)}))
            }
            "factoryTheme" => {
                let (mut data, keys) = world.factory_theme_data(f)?;
                let mut resolve = |value: &mut Value| -> Result<()> {
                    *value = layer_info(
                        world,
                        wi,
                        keys[index(value)?],
                        &mut self.layers,
                        &mut self.material_refs,
                    );
                    Ok(())
                };
                if data["fancy"] == true {
                    resolve(&mut data["snow"])?;
                }
                for row in data
                    .get_mut("layers")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    resolve(&mut row[1])?;
                }
                for row in data
                    .get_mut("discrete")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    resolve(&mut row[0])?;
                }
                Ok(data)
            }
            "factorySetFancy" => {
                self.bind_fancy(wi, Some(f), arg)?;
                self.themes.remove(&(wi, anchor));
                Ok(Value::Null)
            }
            "factorySetTheme" => {
                let theme = self.bind_theme(wi, arg)?;
                self.worlds[wi].set_factory_theme(f, theme)?;
                self.themes.remove(&(wi, anchor));
                Ok(Value::Null)
            }
            "factorySeed" => {
                world.seed_factory(f, string(arg)?.parse()?)?;
                self.themes.remove(&(wi, anchor));
                Ok(Value::Null)
            }
            _ => Err("unknown tile factory method".into()),
        }
    }
}
