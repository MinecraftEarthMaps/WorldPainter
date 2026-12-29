// SPDX-License-Identifier: GPL-3.0-or-later
//! AbstractObject wrappers retain the original model and a shallow copy of
//! its attributes. Export and script reads share the same transformation.
use super::*;
use crate::object_stream::Field::Float;
use crate::objects::transform::{Mirror, Transform};

const ROTATED: &str = "org.pepsoft.worldpainter.objects.RotatedObject";
const MIRRORED: &str = "org.pepsoft.worldpainter.objects.MirroredObject";
const SKEWED: &str = "org.pepsoft.worldpainter.objects.SkewedObject";

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wrapper {
    Rotate { steps: i32, platform: String },
    Mirror { y: bool, platform: String },
    Skew { x: f32, y: f32 },
}
impl Wrapper {
    pub(super) fn read(s: &Stream, h: Handle) -> Option<Self> {
        let platform = || {
            s.string_field(s.reference(h, "platform"), "id")
                .unwrap_or_default()
                .to_owned()
        };
        match s.class_name(h)? {
            ROTATED => Some(Self::Rotate {
                steps: s.int(h, "steps", 0),
                platform: platform(),
            }),
            MIRRORED => Some(Self::Mirror {
                y: s.int(h, "mirrorYAxis", 0) != 0,
                platform: platform(),
            }),
            SKEWED => Some(Self::Skew {
                x: s.real(h, "xSkew", 0.) as f32,
                y: s.real(h, "ySkew", 0.) as f32,
            }),
            _ => None,
        }
    }
    fn transform(&self) -> Result<Transform> {
        match self {
            Self::Rotate { steps, platform } => {
                super::super::platform::Platform::get(platform)?;
                if !(0..=3).contains(steps) {
                    return Err("invalid rotation steps".into());
                }
                Ok(Transform {
                    turns: *steps,
                    mirror: Mirror::None,
                })
            }
            Self::Mirror { y, platform } => {
                super::super::platform::Platform::get(platform)?;
                Ok(Transform {
                    turns: 0,
                    mirror: if *y { Mirror::Y } else { Mirror::X },
                })
            }
            Self::Skew { .. } => Ok(Transform::IDENTITY),
        }
    }

    pub fn orient(
        &self,
        p: &mut NamedPalette,
        m: super::super::scripted::Material,
    ) -> Result<String> {
        let state = m.state();
        let numbered = match self {
            Self::Rotate { platform, .. } | Self::Mirror { platform, .. } => matches!(
                platform.as_str(),
                "org.pepsoft.mcregion" | "org.pepsoft.anvil"
            ),
            _ => false,
        };
        let id = p.by_identity(&state)?;
        let id = self.transform()?.material(p, id, numbered)?;
        Ok(p.state(id).to_owned())
    }
}
impl ScriptModel {
    pub fn child(&self) -> Result<Self> {
        Wrapper::read(&self.source, self.root).ok_or("not an object wrapper")?;
        Self::copy(&self.source, self.source.reference(self.root, "object"))
    }

    pub fn wrap(&mut self, spec: Wrapper) -> Result<Self> {
        let transform = spec.transform()?;
        let info = self.info()?;
        let mut copy = self.duplicate()?;
        let s = &mut copy.source;
        let child = copy.root;
        let mut size = info.size;
        let attributes = s.reference(child, "attributes");
        let mut fields = vec![("object", Ref(child)), ("attributes", Ref(attributes))];
        let class = match &spec {
            Wrapper::Rotate { steps, .. } => {
                if steps % 2 != 0 {
                    size.swap(0, 1);
                }
                fields.push(("steps", Number((*steps).into())));
                ROTATED
            }
            Wrapper::Mirror { y, .. } => {
                fields.push(("mirrorYAxis", Number((*y).into())));
                MIRRORED
            }
            Wrapper::Skew { x, y } => {
                let dx = (size[2] as f32 * x) as i32;
                let dy = (size[2] as f32 * y) as i32;
                fields.extend([
                    ("objectDimensions", Ref(bo::point(s, size))),
                    ("dx", Number(dx.into())),
                    ("dy", Number(dy.into())),
                    ("xSkew", Float((*x).into())),
                    ("ySkew", Float((*y).into())),
                ]);
                size[0] = size[0].wrapping_add(dx);
                size[1] = size[1].wrapping_add(dy);
                SKEWED
            }
        };
        if let Wrapper::Rotate { platform, .. } | Wrapper::Mirror { platform, .. } = &spec {
            let id = s.text_node(platform);
            let platform = s.object("org.pepsoft.worldpainter.Platform", &[("id", Ref(id))]);
            fields.push(("platform", Ref(platform)));
        }
        fields.push(("dimensions", Ref(bo::point(s, size))));
        copy.root = s.object(class, &fields);
        let offset = transform
            .relative_entity([0.; 3], info.size, info.offset.unwrap_or_default())
            .1;
        if class != SKEWED {
            Edit::Offset((offset != [0; 3]).then_some(offset)).apply(s, copy.root)?;
            if s.entries(s.reference(copy.root, "attributes"))?.is_empty() {
                s.set_field(copy.root, "attributes", Ref(Handle::default()))?;
            }
        } else {
            let entries = s.entries(attributes)?;
            let map = s.map_node(entries);
            s.set_field(copy.root, "attributes", Ref(map))?;
        }
        Ok(copy)
    }

    /// Child edits affect the wrapped object (including already installed
    /// copies), but never recompute the wrapper's own offset or attributes.
    pub fn edit_child(&mut self, worlds: &mut [World2], depth: usize, edit: &Edit) -> Result<()> {
        fn apply(s: &mut Stream, mut h: Handle, depth: usize, edit: &Edit) -> Result<()> {
            for _ in 0..depth {
                h = s.reference(h, "object");
            }
            edit.apply(s, h)
        }
        apply(&mut self.source, self.root, depth, edit)?;
        self.decoded = None;
        for (&wi, &h) in &self.bound {
            apply(&mut worlds[wi].stream, h, depth, edit)?;
        }
        Ok(())
    }
}
