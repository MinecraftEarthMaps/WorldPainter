// SPDX-License-Identifier: GPL-3.0-or-later
//! Accept MC Earth Maps' ScriptingTool commands in the native executable.
//! Only the script and its arguments cross the main-class boundary.
use std::{collections::BTreeMap, env, path::Path, sync::OnceLock};
use wp_slope::anvil::Result;

const MAIN: &str = "org.pepsoft.worldpainter.tools.ScriptingTool";
const THREADS: &str = "org.pepsoft.worldpainter.threads";
const EXPECTED: &str = "Expected MC Earth Maps ScriptingTool command";

struct Backend {
    properties: BTreeMap<String, String>,
    heap_bytes: usize,
    classpath: String,
}
static BACKEND: OnceLock<Backend> = OnceLock::new();

pub fn backend() -> bool {
    BACKEND.get().is_some()
}

pub fn raster_budget() -> Option<usize> {
    BACKEND.get().map(|b| b.heap_bytes)
}

pub fn threads() -> Option<String> {
    BACKEND
        .get()
        .and_then(|b| b.properties.get(THREADS).cloned())
        .or_else(|| env::var("WP_THREADS").ok())
}

pub fn properties() -> Option<&'static BTreeMap<String, String>> {
    BACKEND.get().map(|b| &b.properties)
}

pub fn classpath() -> Option<&'static str> {
    BACKEND.get().map(|b| b.classpath.as_str())
}

fn heap_size(value: &str) -> Option<usize> {
    let power = match value.as_bytes().last()?.to_ascii_lowercase() {
        b'k' => 1,
        b'm' => 2,
        b'g' => 3,
        b't' => 4,
        b'0'..=b'9' => 0,
        _ => return None,
    };
    let digits = &value[..value.len() - usize::from(power != 0)];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<usize>().ok().filter(|&n| n > 0)?;
    n.checked_mul(1024usize.checked_pow(power)?)
}

pub fn arguments() -> Result<Vec<String>> {
    let mut args = env::args();
    let program = args.next().unwrap_or_default();
    let mut args: Vec<_> = args.collect();
    // MCEM can resolve the private java symlink before launching. Preserve
    // direct script invocations even when a script name starts with -Xmx.
    let private = Path::new(&program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("java"));
    let wrapped = args
        .first()
        .is_some_and(|arg| arg == "--mcem-scripting-tool");
    let backend_option = args.first().is_some_and(|s| {
        !s.ends_with(".js")
            && (s.starts_with("-Xmx")
                || s.starts_with("-D")
                || matches!(s.as_str(), "-cp" | "-classpath" | "--class-path"))
    });
    if !private && !wrapped && !backend_option {
        return Ok(args);
    }

    let mut options = args[usize::from(wrapped)..].iter();
    let mut properties = BTreeMap::new();
    let mut heap_bytes = None;
    let mut classpath = None;
    loop {
        let arg = options.next().ok_or(EXPECTED)?;
        if let Some(size) = arg.strip_prefix("-Xmx") {
            heap_bytes = Some(heap_size(size).ok_or("Invalid MC Earth Maps heap size")?);
        } else if let Some(property) = arg.strip_prefix("-D") {
            let (key, value) = property.split_once('=').unwrap_or((property, ""));
            if key != "java.awt.headless" && !key.starts_with("org.pepsoft.worldpainter.") {
                return Err(EXPECTED.into());
            }
            properties.insert(key.to_owned(), value.to_owned());
        } else if matches!(arg.as_str(), "-cp" | "-classpath" | "--class-path") {
            classpath = Some(options.next().ok_or(EXPECTED)?.clone());
        } else if arg == MAIN {
            break;
        } else {
            return Err(EXPECTED.into());
        }
    }
    if options.len() == 0 || properties.get("java.awt.headless").map(String::as_str) != Some("true")
    {
        return Err(EXPECTED.into());
    }
    // Review scripts omit the worker override. Leave the pool at its
    // default size unless the caller supplies a WorldPainter thread count.
    if let Some(count) = properties.get(THREADS) {
        if !count.bytes().all(|b| b.is_ascii_digit()) || !count.parse::<i32>().is_ok_and(|n| n > 0)
        {
            return Err("Invalid WorldPainter thread count".into());
        }
    }
    let start = args.len() - options.len();
    BACKEND
        .set(Backend {
            properties,
            heap_bytes: heap_bytes.ok_or("Missing MC Earth Maps heap size")?,
            classpath: classpath.ok_or(EXPECTED)?,
        })
        .map_err(|_| "ScriptingTool command already initialised")?;
    args.drain(..start);
    Ok(args)
}
