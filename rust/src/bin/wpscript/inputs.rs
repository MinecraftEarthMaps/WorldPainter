// SPDX-License-Identifier: GPL-3.0-or-later
//! FileInputStream handles and binary model loading. Keep compressed files
//! on the native side and use typed arrays for script-provided bytes.
use super::{host, models};
use rquickjs::{function::Func, Ctx, Exception, TypedArray};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    rc::Rc,
};
use worldpainter::anvil::Result;

#[derive(Default)]
pub(super) struct Inputs {
    next: usize,
    files: HashMap<usize, BufReader<File>>,
}
impl Inputs {
    pub fn open(&mut self, path: &str) -> Result<usize> {
        let file = host::reader(path)?;
        if file.get_ref().metadata()?.is_dir() {
            return Err(format!("{path} is a directory").into());
        }
        let id = self.next;
        self.next += 1;
        self.files.insert(id, file);
        Ok(id)
    }
    pub fn close(&mut self, id: usize) {
        self.files.remove(&id);
    }
    pub fn reader(&mut self, id: usize) -> Result<&mut BufReader<File>> {
        self.files
            .get_mut(&id)
            .ok_or_else(|| "IOException: Stream Closed".into())
    }
    pub fn command(&mut self, id: usize, op: &str, value: &Value) -> Result<Value> {
        if op == "close" {
            self.close(id);
            return Ok(Value::Null);
        }
        let file = self.reader(id)?;
        match op {
            "available" => Ok(json!(file
                .get_ref()
                .metadata()?
                .len()
                .saturating_sub(file.stream_position()?)
                .min(i32::MAX as u64))),
            "position" => Ok(json!(file.stream_position()?)),
            "reset" => Ok(json!(file.seek(SeekFrom::Start(
                value.as_u64().ok_or("invalid stream position")?
            ))?)),
            "skip" => {
                let before = file.stream_position()?;
                let after = file.seek(SeekFrom::Current(value.as_i64().ok_or("invalid skip")?))?;
                Ok(json!(i128::from(after) - i128::from(before)))
            }
            _ => Err("Unknown input operation".into()),
        }
    }
    fn read(&mut self, id: usize, limit: i32) -> Result<Vec<u8>> {
        let input = self.reader(id)?;
        let mut bytes = Vec::new();
        let n = if limit < 0 { u64::MAX } else { limit as u64 };
        input.take(n).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

pub(super) fn install<'js>(ctx: &Ctx<'js>, host: Rc<RefCell<host::Host>>) -> rquickjs::Result<()> {
    let files = host.clone();
    ctx.globals().set(
        "__inputBytes",
        Func::from(move |ctx: Ctx<'js>, id: usize, n: i32| {
            let data = files
                .borrow_mut()
                .inputs
                .read(id, n)
                .map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
            TypedArray::new(ctx, data)
        }),
    )?;
    ctx.globals().set(
        "__loadObjectBytes",
        Func::from(
            move |ctx: Ctx<'js>, format: String, name: String, bytes: TypedArray<'js, i8>| {
                // SAFETY: decode runs synchronously in Rust without re-entering
                // QuickJS. Its result owns all decoded data before the next JS call.
                let loaded = unsafe { bytes.as_bytes() }
                    .ok_or("detached input buffer".into())
                    .and_then(|data| models::decode(data, None, &format, &name))
                    .map_err(|e| Exception::throw_message(&ctx, &e.to_string()))?;
                Ok::<_, rquickjs::Error>(host.borrow_mut().add_model(loaded).to_string())
            },
        ),
    )?;
    Ok(())
}
