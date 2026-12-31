// SPDX-License-Identifier: GPL-3.0-or-later
//! World2.getAttribute and Dimension.getAttribute. Resolve one key at a time
//! so unrelated plugin values can stay in the original object stream.
use super::*;
use crate::object_stream::Field::Ref;
use serde_json::{json, Value};

impl World2 {
    pub fn script_attribute(
        &mut self,
        dimension: Option<&Anchor>,
        name: &str,
        edit: &Value,
    ) -> Result<Value> {
        let h = match dimension {
            Some(a) => self.dimensions.get(a).ok_or("unknown dimension")?.source,
            None => self.source,
        };
        let s = &mut self.stream;
        let attr = s.reference(h, "attributes");
        let tracked = s.reference(h, "managedAttributes");
        let mut unmanaged = s.entries(attr)?;
        let mut managed = if dimension.is_some() {
            s.entries(tracked)?
        } else {
            vec![]
        };
        let find =
            |items: &[(Handle, Handle)]| items.iter().position(|(k, _)| s.text(*k) == Some(name));
        let normal = find(&unmanaged);
        let undo = find(&managed);
        if edit.is_null() {
            let value = if let Some(i) = undo {
                managed[i].1
            } else if let Some(i) = normal {
                unmanaged[i].1
            } else {
                return Ok(Value::Null);
            };
            return Ok(json!({"managed":undo.is_some(),"items":s.attribute_items(value)?}));
        }
        let enable_undo = dimension.is_some() && edit["managed"] == true;
        if !enable_undo && undo.is_some() {
            return Err(format!("Attribute {name} was previously added with undo support").into());
        }
        if !enable_undo && edit["remove"] == true {
            if attr == Handle::default() {
                return Err("NullPointerException: attributes".into());
            }
            if let Some(i) = normal {
                unmanaged.remove(i);
            }
        } else {
            let value = s.import_attribute(serde_json::from_value(edit["items"].clone())?)?;
            let key = undo
                .map(|i| managed[i].0)
                .or_else(|| normal.map(|i| unmanaged[i].0))
                .unwrap_or_else(|| s.text_node(name));
            if enable_undo {
                if let Some(i) = normal {
                    unmanaged.remove(i);
                }
                if let Some(i) = undo {
                    managed[i].1 = value;
                } else {
                    managed.push((key, value));
                }
                let map = s.map_node(managed);
                s.set_field(h, "managedAttributes", Ref(map))?;
            } else if let Some(i) = normal {
                unmanaged[i].1 = value;
            } else {
                unmanaged.push((key, value));
            }
        }
        if !enable_undo || normal.is_some() {
            let map = if unmanaged.is_empty() && !enable_undo {
                Handle::default()
            } else {
                s.map_node(unmanaged)
            };
            s.set_field(h, "attributes", Ref(map))?;
        }
        Ok(Value::Null)
    }
}
