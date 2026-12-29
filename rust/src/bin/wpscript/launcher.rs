// SPDX-License-Identifier: GPL-3.0-or-later
//! Accept MC Earth Maps' ScriptingTool command in the native executable.
//! This is a single launcher contract, not a general JVM option parser.
use std::{env, path::Path, sync::OnceLock};
use wp_slope::anvil::Result;

struct Backend {
    threads: String,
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
        .map(|b| b.threads.clone())
        .or_else(|| env::var("WP_THREADS").ok())
}

pub fn classpath() -> Option<&'static str> {
    BACKEND.get().map(|b| b.classpath.as_str())
}

pub fn arguments() -> Result<Vec<String>> {
    let mut args = env::args();
    let program = args.next().unwrap_or_default();
    let mut args: Vec<_> = args.collect();
    // MCEM resolves symlinks before launching, so recognise its argument
    // sequence even if the surviving executable name is wpscript.
    let private = Path::new(&program)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("java"));
    let wrapped = args
        .first()
        .is_some_and(|arg| arg == "--mcem-scripting-tool");
    let offset = usize::from(wrapped);
    let args_start = &args[offset..];
    if !private
        && !wrapped
        && !args_start
            .first()
            .is_some_and(|arg| arg.starts_with("-Xmx") && arg.ends_with('M'))
    {
        return Ok(args);
    }
    let [heap, headless, workers, cp, classpath, main, _script, ..] = args_start else {
        return Err("Expected MC Earth Maps ScriptingTool command".into());
    };
    let positive =
        |s: &str| s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| n > 0);
    let heap_bytes = heap
        .strip_prefix("-Xmx")
        .and_then(|s| s.strip_suffix('M'))
        .filter(|s| positive(s))
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|mb| mb.checked_mul(1024 * 1024))
        .ok_or("Invalid MC Earth Maps heap size")?;
    if headless != "-Djava.awt.headless=true"
        || cp != "-cp"
        || main != "org.pepsoft.worldpainter.tools.ScriptingTool"
    {
        return Err("Expected MC Earth Maps ScriptingTool command".into());
    }
    let threads = workers
        .strip_prefix("-Dorg.pepsoft.worldpainter.threads=")
        .filter(|s| positive(s))
        .ok_or("Invalid WorldPainter thread count")?;
    BACKEND
        .set(Backend {
            threads: threads.into(),
            heap_bytes,
            classpath: classpath.clone(),
        })
        .map_err(|_| "ScriptingTool command already initialised")?;
    args.drain(..offset + 6);
    Ok(args)
}
