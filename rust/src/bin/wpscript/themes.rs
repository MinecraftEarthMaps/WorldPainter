// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::assets::LayerAsset, *};
use std::collections::HashMap;
use wp_slope::world_io::script_theme::SimpleTheme;

impl Host {
    pub(super) fn config_theme(&mut self, config: usize) -> Result<Value> {
        let bytes = self.configs.get(config).ok_or("unknown configuration")?;
        let s = Stream::read(bytes.as_slice())?;
        let h = s.reference(
            *s.roots.first().ok_or("empty configuration")?,
            "heightMapDefaultTheme",
        );
        let mut members = HashMap::new();
        s.read_simple_theme(h, |key| {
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
        let (settings, keys) = self.theme_members(wi, data)?;
        self.worlds[wi].build_simple_theme(settings, &keys)
    }
    pub(super) fn theme_members(
        &mut self,
        wi: usize,
        data: &Value,
    ) -> Result<(SimpleTheme, HashMap<usize, wp_slope::tile::Layer>)> {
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
