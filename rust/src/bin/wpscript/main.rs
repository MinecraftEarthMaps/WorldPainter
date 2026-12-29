// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter ScriptingTool command line. Scripts must be trusted: the
//! scripting API can read local files and export or replace saved worlds.
use rquickjs::{
    context::EvalOptions,
    function::{Func, MutFn},
    CatchResultExt, Context, Ctx, Runtime, Value,
};
use std::{collections::BTreeMap, env, fs, path::Path};
use wp_slope::anvil::Result;
mod assets;
mod bitmap;
mod host;
mod mapping;

fn evaluate<'js>(ctx: Ctx<'js>, file: String) -> rquickjs::Result<Value<'js>> {
    let mut options = EvalOptions::default();
    options.strict = false;
    ctx.eval_file_with_options(file, options)
}

fn run() -> Result<()> {
    let mut args = env::args().skip(1);
    let script = args
        .next()
        .ok_or("usage: wpscript SCRIPT.js [arguments ...]")?;
    let path = fs::canonicalize(&script).map_err(|e| format!("{script}: {e}"))?;
    if !path.is_file() || path.extension() != Some("js".as_ref()) {
        return Err("expected a JavaScript file".into());
    }
    let mut argv = vec![script.clone()];
    let mut params = BTreeMap::new();
    for arg in args {
        if let Some(flag) = arg
            .strip_prefix("--")
            .filter(|s| !s.is_empty() && !s.starts_with('-'))
        {
            let (key, value) = flag.split_once('=').unwrap_or((flag, "true"));
            params.insert(key.to_owned(), value.to_owned());
        } else if arg.starts_with('-')
            && !arg.starts_with("--")
            && arg.len() > 1
            && arg.parse::<i32>().is_err()
        {
            for key in arg[1..].chars() {
                params.insert(key.to_string(), "true".into());
            }
        } else {
            argv.push(arg)
        }
    }
    let dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy()
        .into_owned();
    let version = include_str!("../../../../WorldPainter/WPCore/pom.xml")
        .split_once("<version>")
        .unwrap()
        .1
        .split_once("</version>")
        .unwrap()
        .0;
    let rt = Runtime::new()?;
    let context = Context::full(&rt)?;
    context.with(|ctx| -> Result<()> {
        let globals = ctx.globals();
        globals.set("argv", argv)?;
        globals.set("scriptDir", dir)?;
        globals.set("params", ctx.json_parse(serde_json::to_string(&params)?)?)?;
        globals.set("__version", version)?;
        globals.set("__print", Func::from(|line: String| println!("{line}")))?;
        globals.set("__gc", Func::from(|ctx: Ctx| ctx.run_gc()))?;
        globals.set("load", Func::from(evaluate))?;
        let mut host = host::Host::default();
        globals.set(
            "__invoke",
            Func::from(MutFn::from(move |request: String| {
                match host.invoke(&request) {
                    Ok(value) => serde_json::json!({"value":value}),
                    Err(err) => serde_json::json!({"error":err.to_string()}),
                }
                .to_string()
            })),
        )?;
        let execute = || -> rquickjs::Result<()> {
            ctx.eval::<(), _>(include_str!("bindings.js"))?;
            evaluate(ctx.clone(), script)?;
            ctx.eval::<(), _>("wp.checkGoCalled(null)")?;
            Ok(())
        };
        execute().catch(&ctx).map_err(|e| format!("{e}").into())
    })
}
fn main() {
    if let Err(e) = run() {
        eprintln!("ScriptException: {e}");
        std::process::exit(2)
    }
}
