// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldIO stream overloads. File streams stay in the host, including when
//! the caller has already consumed or written a prefix.
use super::*;
use rquickjs::{function::Func, Ctx, Exception, TypedArray};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{BufWriter, Write},
    rc::Rc,
};
use wp_slope::object_stream::Node;

#[derive(Default)]
pub(super) struct Outputs {
    files: HashMap<usize, File>,
    next: usize,
}
impl Outputs {
    pub(super) fn open(&mut self, path: &str, options: &[Value]) -> Result<usize> {
        let mut mode = OpenOptions::new();
        mode.write(true);
        for option in options {
            match option.as_str() {
                Some("WRITE" | "SPARSE") => continue,
                Some("CREATE") => mode.create(true),
                Some("CREATE_NEW") => mode.create_new(true),
                Some("APPEND") => mode.append(true),
                Some("TRUNCATE_EXISTING") => mode.truncate(true),
                _ => return Err(format!("Unsupported output option {option}").into()),
            };
        }
        let file = mode.open(path)?;
        let id = self.next;
        self.next += 1;
        self.files.insert(id, file);
        Ok(id)
    }
    pub(super) fn close(&mut self, id: usize) {
        self.files.remove(&id);
    }
    fn file(&self, id: usize) -> Result<&File> {
        self.files.get(&id).ok_or_else(|| "Stream Closed".into())
    }
}

fn metadata(world: &World2) -> Option<Value> {
    let s = &world.stream;
    let &root = s.roots.first()?;
    if root == world.source {
        return None;
    }
    let mut data = json!({});
    for (key, value) in s.entries(root).ok()? {
        let Some(key) = s.text(key) else { continue };
        data[key] = match s.node(value) {
            Node::Text(text) => json!(text),
            Node::Objects(items, _) => json!(items
                .iter()
                .map(|h| s.elements(*h).filter_map(|v| s.text(v)).collect::<Vec<_>>())
                .collect::<Vec<_>>()),
            Node::Object { annotations, .. } if s.class_name(value) == Some("java.util.Date") => {
                let millis = annotations.iter().find_map(|&h| match s.node(h) {
                    Node::Block(bytes) => {
                        Some(i64::from_be_bytes(bytes.as_slice().try_into().ok()?))
                    }
                    _ => None,
                });
                json!(millis)
            }
            _ => Value::Null,
        };
    }
    Some(data)
}

impl Host {
    pub(super) fn add_project(&mut self, world: World2) -> Value {
        let info = json!({"index":self.worlds.len(),"name":world.name,"metadata":metadata(&world)});
        self.worlds.push(world);
        info
    }
    fn write_project(&mut self, request: &str, out: impl Write) -> Result<()> {
        let a: Value = serde_json::from_str(request)?;
        let wi = index(&a[0])?;
        let world = self.worlds.get(wi).ok_or("unknown world")?;
        let mut out = BufWriter::new(out);
        let cleanup = world.write_project(
            &mut out,
            a[1].as_array().map(Vec::as_slice),
            Some(&mut |slot| {
                a[2].get(slot)
                    .filter(|v| !v.is_null())
                    .map(|v| self.material_bytes(v))
                    .transpose()
            }),
            a[3] == true,
        )?;
        out.flush()?;
        cleanup.apply(&mut self.worlds[wi]);
        Ok(())
    }
}

pub(crate) fn install<'js>(ctx: &Ctx<'js>, host: Rc<RefCell<Host>>) -> rquickjs::Result<()> {
    let files = host.clone();
    ctx.globals().set(
        "__outputBytes",
        Func::from(
            move |ctx: Ctx<'js>, id: usize, bytes: TypedArray<'js, i8>| {
                // SAFETY: no JS calls are made while the typed array is borrowed.
                let result = unsafe { bytes.as_bytes() }
                    .ok_or("detached output buffer".into())
                    .and_then(|data| -> Result<()> {
                        files.borrow().outputs.file(id)?.write_all(data)?;
                        Ok(())
                    });
                result.map_err(|e| Exception::throw_message(&ctx, &e.to_string()))
            },
        ),
    )?;
    let source = host.clone();
    ctx.globals().set(
        "__loadProjectBytes",
        Func::from(move |ctx: Ctx<'js>, bytes: TypedArray<'js, i8>| {
            // SAFETY: WorldIO finishes decoding before QuickJS resumes.
            let world = unsafe { bytes.as_bytes() }
                .ok_or("detached input buffer".into())
                .and_then(|bytes| World2::load_script_stream(bytes))
                .map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
            Ok::<_, rquickjs::Error>(source.borrow_mut().add_project(world).to_string())
        }),
    )?;
    ctx.globals().set(
        "__saveProject",
        Func::from(move |ctx: Ctx<'js>, request: String, id: i32| {
            let mut host = host.borrow_mut();
            let mut data = Vec::new();
            let result = if id < 0 {
                host.write_project(&request, &mut data)
            } else {
                host.outputs
                    .file(id as usize)
                    .and_then(|f| Ok(f.try_clone()?))
                    .and_then(|file| host.write_project(&request, file))
            };
            result.map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
            TypedArray::new(ctx, data)
        }),
    )?;
    Ok(())
}
