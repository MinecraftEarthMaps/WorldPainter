// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter ScriptingTool command line. Scripts must be trusted: the
//! scripting API can read local files and export or replace saved worlds.
use rquickjs::{
    context::EvalOptions,
    function::{Func, MutFn},
    CatchResultExt, Context, Ctx, Runtime, Value,
};
use std::{cell::RefCell, collections::BTreeMap, env, fs, path::Path, rc::Rc};
use wp_slope::anvil::Result;
mod assets;
mod bitmap;
mod canvas;
mod configuration;
mod dimension;
mod export;
mod filters;
mod finish;
mod forest;
mod heights;
mod host;
mod mapping;
mod models;
mod nashorn;
mod preview;
mod save;

fn evaluate<'js>(ctx: Ctx<'js>, file: String) -> rquickjs::Result<Value<'js>> {
    let mut options = EvalOptions::default();
    options.strict = false;
    let source = fs::read_to_string(&file)?;
    options.filename = Some(file);
    ctx.eval_with_options(nashorn::lower(&source).as_bytes(), options)
}

enum Samples {
    Integers(Vec<i32>),
    Doubles(Vec<f64>),
}
impl<'js> rquickjs::IntoJs<'js> for Samples {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        Ok(match self {
            Self::Integers(v) => rquickjs::TypedArray::<i32>::new(ctx.clone(), v)?.into_value(),
            Self::Doubles(v) => rquickjs::TypedArray::<f64>::new(ctx.clone(), v)?.into_value(),
        })
    }
}

// QuickJS may release handles during collection. Defer changes to the Rust
// arena until the next host call, outside the collector.
type Releases = Rc<RefCell<Vec<(usize, u8)>>>;
struct Lease(usize, Releases, u8);
impl Drop for Lease {
    fn drop(&mut self) {
        self.1.borrow_mut().push((self.0, self.2));
    }
}

// ScriptingTool reports launcher errors separately from script exceptions.
// Use the invoked name for language selection and the real path for scriptDir.
fn launch(args: &[String]) -> Result<String> {
    let script = args
        .first()
        .ok_or("Usage: wpscript <scriptfile> [<scriptarg> ...]")?;
    let file = Path::new(script);
    if !file.is_file() {
        return Err(format!("{script} does not exist or is not a regular file").into());
    }
    let name = file
        .file_name()
        .ok_or("missing script filename")?
        .to_string_lossy();
    let (_, extension) = name
        .rsplit_once('.')
        .ok_or_else(|| format!("Script file name {name} has no extension"))?;
    if extension != "js" {
        return Err(format!("Script file language {extension} not supported").into());
    }
    let path = fs::canonicalize(file)?;
    if args.len() > 1 {
        eprintln!(
            "Executing script \"{name}\" with arguments \"{}\"\n",
            args[1..].join("\", \"")
        );
    } else {
        eprintln!("Executing script \"{name}\" with no arguments.\n");
    }
    Ok(path
        .parent()
        .ok_or("missing script directory")?
        .to_string_lossy()
        .into_owned())
}

fn run(args: Vec<String>, dir: String) -> Result<()> {
    if let Ok(count) = env::var("WP_THREADS") {
        let count = count.parse::<usize>()?;
        if count == 0 {
            return Err("invalid WP_THREADS".into());
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(count)
            .build_global()?;
    }
    let script = args[0].clone();
    let mut argv = Vec::new();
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
    if argv.is_empty() {
        return Err("No positional script argument".into());
    }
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
        let host = Rc::new(RefCell::new(host::Host::default()));
        // Keep the per-pixel path out of the JSON dispatcher. Resolve the
        // anchor once, but look up the tile on every edit as tiles can change.
        let water = host.clone();
        globals.set(
            "__waterWriter",
            Func::from(move |world: usize, id: String| {
                let host = water.clone();
                let anchor = serde_json::from_str::<wp_slope::world_io::Anchor>(&id).ok();
                Func::from(move |x: i32, y: i32, z: i32| {
                    let Some(anchor) = &anchor else {
                        return Some("invalid dimension".to_owned());
                    };
                    host.borrow_mut()
                        .set_water(world, anchor, x, y, z)
                        .err()
                        .map(|e| e.to_string())
                })
            }),
        )?;
        let maps = host.clone();
        globals.set(
            "__heightReader",
            Func::from(move |id: usize| {
                let map = maps.borrow().height_maps.get(id).ok()?.clone();
                Some(Func::from(move |x: f64, y: f64, float: bool| {
                    if float {
                        map.sample_scaled(x as f32, y as f32)
                    } else {
                        map.sample(x as i32, y as i32)
                    }
                }))
            }),
        )?;
        let raster = host.clone();
        globals.set(
            "__samples",
            Func::from(
                move |index: usize, x: usize, y: usize, width: usize, band: usize| {
                    raster
                        .borrow()
                        .samples(index, x, y, width, band, |n| n as i64 as i32)
                        .map(Samples::Integers)
                },
            ),
        )?;
        let raster = host.clone();
        globals.set(
            "__sampleDoubles",
            Func::from(
                move |index: usize, x: usize, y: usize, width: usize, band: usize| {
                    raster
                        .borrow()
                        .samples(index, x, y, width, band, |n| n)
                        .map(Samples::Doubles)
                },
            ),
        )?;
        let raster = host.clone();
        globals.set(
            "__writeSamples",
            Func::from(
                move |index: usize, x: usize, y: usize, band: usize, values: Vec<f64>| {
                    raster
                        .borrow_mut()
                        .write_samples(index, x, y, band, &values)
                        .err()
                        .map(|e| e.to_string())
                },
            ),
        )?;
        // Bo2ObjectTube uses a TreeMap keyed by cumulative frequencies.
        // tailMap(n) includes n, and a zero frequency replaces the last entry.
        globals.set(
            "__objectPicker",
            Func::from(|weights: Vec<i32>| {
                let mut rng = wp_slope::random::Random::unseeded();
                let mut total = 0i32;
                let mut map = BTreeMap::new();
                for (i, n) in weights.into_iter().enumerate() {
                    total = total.wrapping_add(n);
                    map.insert(total, i);
                }
                Func::from(MutFn::from(move |seed: rquickjs::function::Opt<String>| {
                    if let Some(seed) = seed.0 {
                        rng = wp_slope::random::Random::new(seed.parse().ok()?);
                        return Some(0usize);
                    }
                    if total <= 0 {
                        return None;
                    }
                    map.range(rng.bounded(total)..).next().map(|(_, i)| *i)
                }))
            }),
        )?;
        globals.set(
            "__realisePlant",
            Func::from(|index: usize, growth: i32, legacy: bool| {
                wp_slope::plants::RealisedPlant::new(index, growth, legacy).map(|plant| {
                    let height = plant.height();
                    rquickjs::prelude::List((height, Func::from(move |z: i32| plant.state(z))))
                })
            }),
        )?;
        let expired = Rc::new(RefCell::new(Vec::new()));
        let queue = expired.clone();
        globals.set(
            "__lease",
            Func::from(move |id: usize, kind: rquickjs::function::Opt<u8>| {
                let lease = Lease(id, queue.clone(), kind.0.unwrap_or(0));
                Func::from(move || {
                    let _keep = &lease;
                    id
                })
            }),
        )?;
        globals.set(
            "__invoke",
            Func::from(MutFn::from(move |request: String| {
                let mut host = host.borrow_mut();
                for (id, kind) in expired.borrow_mut().drain(..) {
                    host.release(id, kind);
                }
                match host.invoke(&request) {
                    Ok(value) => serde_json::json!({"value":value}),
                    Err(err) => serde_json::json!({"error":err.to_string()}),
                }
                .to_string()
            })),
        )?;
        let execute = || -> rquickjs::Result<()> {
            ctx.eval::<(), _>(include_str!("heights.js"))?;
            ctx.eval::<(), _>(include_str!("platforms.js"))?;
            ctx.eval::<(), _>(include_str!("generators.js"))?;
            ctx.eval::<(), _>(include_str!("themes.js"))?;
            ctx.eval::<(), _>(include_str!("bindings.js"))?;
            evaluate(ctx.clone(), script)?;
            ctx.eval::<(), _>("wp.checkGoCalled(null)")?;
            Ok(())
        };
        execute().catch(&ctx).map_err(|e| format!("{e}").into())
    })
}
fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let dir = launch(&args).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    if let Err(e) = run(args, dir) {
        eprintln!("ScriptException: {e}");
        std::process::exit(2)
    }
}
