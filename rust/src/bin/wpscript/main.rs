// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter ScriptingTool command line. Scripts must be trusted: the
//! scripting API can read local files and export or replace saved worlds.
use rquickjs::{
    context::EvalOptions,
    function::{Func, MutFn},
    CatchResultExt, Context, Ctx, Runtime, Value,
};
use std::{cell::RefCell, fs, path::Path, rc::Rc};
use wp_slope::{anvil::Result, world_io::platform};
mod assets;
mod bitmap;
mod raster;
mod canvas;
mod configuration;
mod dimension;
mod export;
mod filters;
mod finish;
mod forest;
mod geometry;
mod heights;
mod host;
mod inputs;
mod launcher;
mod mapping;
mod models;
mod nashorn;
mod preview;
mod save;
mod script_paths;
mod subsurface;
mod surface;
mod bo2;
mod plants;
mod trees;
mod caves;
mod tunnel;
mod terrain_column;
mod border;
mod fixup;
mod block_calculator;
mod volume;
mod inverted;

// Nashorn's Source distinguishes Reader input (ScriptingTool), File
// input (load) and script text with a virtual source name.
fn evaluate<'js>(
    ctx: Ctx<'js>,
    name: String,
    source: String,
    directory: Option<String>,
) -> rquickjs::Result<Value<'js>> {
    let mut options = EvalOptions::default();
    options.strict = false;
    let base = directory.as_deref().or_else(|| {
        name.rfind('/')
            .or_else(|| name.rfind('\\'))
            .map(|i| &name[..=i])
    });
    let lowered = nashorn::lower(&source, &name, base);
    options.filename = Some(name);
    ctx.eval_with_options(lowered.as_bytes(), options)
}

fn load<'js>(
    ctx: Ctx<'js>,
    name: String,
    path: Option<String>,
    script: Option<String>,
) -> rquickjs::Result<Value<'js>> {
    if let Some(path) = path {
        let file = std::path::absolute(path)?;
        let base = file
            .parent()
            .map(|p| format!("{}{}", p.display(), std::path::MAIN_SEPARATOR));
        let source = fs::read_to_string(&file).map_err(|e| {
            rquickjs::Exception::throw_message(
                &ctx,
                &format!("Cannot load {}: {e}", file.display()),
            )
        })?;
        evaluate(ctx, name, source, base)
    } else {
        evaluate(ctx, name, script.unwrap_or_default(), None)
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

fn version() -> &'static str {
    if platform::mcem() {
        return platform::MCEM_VERSION;
    }
    include_str!("../../../../WorldPainter/WPCore/pom.xml")
        .split_once("<version>")
        .unwrap()
        .1
        .split_once("</version>")
        .unwrap()
        .0
}

const USAGE: &str = "Usage:

    wpscript <scriptfile> [<scriptarg> ...]

Where <scriptfile> is the filename, including extension, of the script to
execute, and [<scriptarg> ...] an optional list of one or more arguments for
the script, which will be available to the script in the arguments (from index
0) or argv (from index 1) array.";

// ScriptingTool reports launcher errors separately from script exceptions.
// Use the invoked name for language selection and the real path for scriptDir.
fn launch(args: &[String]) -> Result<String> {
    let script = args.first().ok_or(USAGE)?;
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
    Ok(script_paths::display(
        path.parent().ok_or("missing script directory")?,
    ))
}

// The MC Earth Maps launcher keeps a bounded output tail and separately
// collects "Caused by" lines. QuickJS's default exception display omits
// Error.cause, including the original I/O error wrapped by GetHeightMapOp.
fn diagnostic(error: rquickjs::CaughtError<'_>) -> String {
    use rquickjs::{CaughtError, Error, Exception, Object};
    use std::fmt::Write;

    if matches!(error, CaughtError::Error(Error::Allocation)) {
        return format!("java.lang.OutOfMemoryError: {error}");
    }
    let mut text = error.to_string();
    if let CaughtError::Exception(root) = error {
        let mut chain = vec![root.into_object()];
        while chain.len() < 32 {
            let Ok(cause) = chain.last().unwrap().get::<_, Object>("cause") else {
                break;
            };
            if chain.contains(&cause) {
                break;
            }
            let Some(exception) = Exception::from_object(cause) else {
                break;
            };
            let name = exception
                .as_object()
                .get::<_, String>("name")
                .unwrap_or_else(|_| "Error".into());
            let message = exception.message().unwrap_or_default();
            let _ = write!(text, "\nCaused by: {name}: {message}");
            chain.push(exception.into_object());
        }
    }
    text
}

fn run(args: Vec<String>, dir: String) -> Result<()> {
    if let Some(count) = launcher::threads() {
        let count = count.parse::<usize>()?;
        if count == 0 {
            return Err("invalid WP_THREADS".into());
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(count)
            .build_global()?;
    }
    raster::init()?;
    let script = args[0].clone();
    let mut argv = Vec::new();
    // Preserve insertion order for colliding HashMap keys and repeat flags.
    let mut params = Vec::new();
    for arg in args {
        if let Some(flag) = arg
            .strip_prefix("--")
            .filter(|s| !s.is_empty() && !s.starts_with('-'))
        {
            let (key, value) = flag.split_once('=').unwrap_or((flag, "true"));
            params.push((key.to_owned(), value.to_owned()));
        } else if arg.starts_with('-')
            && !arg.starts_with("--")
            && arg.len() > 1
            && arg.parse::<i32>().is_err()
        {
            for key in arg[1..].chars() {
                params.push((key.to_string(), "true".into()));
            }
        } else {
            argv.push(arg)
        }
    }
    if argv.is_empty() {
        return Err("No positional script argument".into());
    }
    let rt = Runtime::new()?;
    let context = Context::full(&rt)?;
    context.with(|ctx| -> Result<()> {
        let globals = ctx.globals();
        globals.set("argv", argv)?;
        globals.set("scriptDir", dir)?;
        globals.set("__fileSeparator", std::path::MAIN_SEPARATOR_STR)?;
        globals.set("params", ctx.json_parse(serde_json::to_string(&params)?)?)?;
        globals.set("__version", version())?;
        globals.set(
            "__mcemBuild",
            platform::mcem().then_some(platform::MCEM_BUILD),
        )?;
        globals.set("__print", Func::from(|line: String| println!("{line}")))?;
        // Nashorn's exit is System.exit, even inside a try/catch or load().
        globals.set(
            "__exit",
            Func::from(|status: i32| -> () { std::process::exit(status) }),
        )?;
        globals.set("__gc", Func::from(|ctx: Ctx| ctx.run_gc()))?;
        globals.set("__loadScript", Func::from(load))?;
        let host = Rc::new(RefCell::new(host::Host::default()));
        inputs::install(&ctx, host.clone())?;
        host::project_io::install(&ctx, host.clone())?;
        volume::register(&globals, host.clone())?;
        inverted::install(&globals)?;
        let exports = host.clone();
        globals.set(
            "__observedExport",
            Func::from(move |request: String, receiver: rquickjs::Function| {
                host::Host::observed_export(&exports, request, receiver)
            }),
        )?;
        let mappings = host.clone();
        globals.set(
            "__runFilterMapping",
            Func::from(
                move |slot: usize,
                      filter: rquickjs::Function,
                      notify: rquickjs::Function,
                      sampler: Option<rquickjs::Function>| {
                    host::Host::run_filter_mapping(&mappings, slot, filter, notify, sampler)
                },
            ),
        )?;
        // Keep the per-pixel path out of the JSON dispatcher. Resolve the
        // anchor once, but look up the tile on every edit as tiles can change.
        let water = host.clone();
        globals.set(
            "__waterWriter",
            Func::from(move |world: usize, id: String| {
                let host = water.clone();
                let anchor = serde_json::from_str::<wp_slope::world_io::Anchor>(&id).ok();
                Func::from(move |ctx: Ctx, x: i32, y: i32, z: i32| {
                    let anchor = anchor.as_ref().ok_or_else(|| {
                        rquickjs::Exception::throw_message(&ctx, "invalid dimension")
                    })?;
                    host.borrow_mut()
                        .set_water(world, anchor, x, y, z)
                        .map_err(|e| rquickjs::Exception::throw_message(&ctx, &e.to_string()))
                })
            }),
        )?;
        globals.set(
            "__coverProfile",
            Func::from(|shape: String, thickness: i32, width: i32, smooth: bool| {
                let profile =
                    wp_slope::ground_cover::thickness_profile(&shape, thickness, width, smooth);
                Func::from(move |distance: f32, delta: f64| {
                    let (whole, partial) = profile(distance, delta);
                    vec![f64::from(whole), f64::from(partial)]
                })
            }),
        )?;
        geometry::install(&globals)?;
        subsurface::install(&globals)?;
        surface::install(&globals)?;
        bo2::install(&globals)?;
        plants::install(&globals)?;
        trees::install(&globals)?;
        caves::install(&globals)?;
        tunnel::install(&globals)?;
        terrain_column::install(&globals)?;
        border::install(&globals)?;
        dimension::install(&globals)?;
        filters::install(&globals)?;
        fixup::install(&globals)?;
        block_calculator::install(&globals)?;
        heights::install_readers(&globals, host.clone())?;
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
        type RasterRect = rquickjs::prelude::List<(usize, usize, usize, usize)>;
        let rgb = host.clone();
        globals.set(
            "__rgbTransfer",
            Func::from(
                move |canvas: bool,
                      index: usize,
                      rect: RasterRect,
                      offset: i32,
                      pitch: i32,
                      values: rquickjs::TypedArray<i32>,
                      write: bool| {
                    let (x, y, w, h) = rect.0;
                    rgb.borrow_mut()
                        .rgb_target(canvas, index)
                        .and_then(|image| {
                            image.transfer([x, y, w, h], offset, pitch, values, write)
                        })
                        .err()
                        .map(|e| e.to_string())
                },
            ),
        )?;
        let raster = host.clone();
        globals.set(
            "__rasterTransfer",
            Func::from(
                move |index: usize,
                      rect: RasterRect,
                      band: Option<usize>,
                      values: Value,
                      write: bool| {
                    let (x, y, w, h) = rect.0;
                    raster
                        .borrow_mut()
                        .transfer_samples(index, [x, y, w, h], band, values, write)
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
                let picker = wp_slope::objects::layer::ObjectPicker::new(weights);
                Func::from(MutFn::from(move |seed: rquickjs::function::Opt<String>| {
                    if let Some(seed) = seed.0 {
                        rng = wp_slope::random::Random::new(seed.parse().ok()?);
                        return Some(0usize);
                    }
                    picker.pick(&mut rng)
                }))
            }),
        )?;
        globals.set(
            "__realisePlant",
            Func::from(|index: usize, growth: i32, legacy: bool| {
                wp_slope::plants::RealisedPlant::new(index, growth, legacy).map(|plant| {
                    let height = plant.height();
                    rquickjs::prelude::List((height, Func::from(move |z: i32, growth: rquickjs::function::Opt<i32>| {
                        plant.state_at_growth(z, growth.0)
                    })))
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
                    Err(err) if err.is::<std::collections::TryReserveError>() => {
                        serde_json::json!({"error":format!("java.lang.OutOfMemoryError: {err}")})
                    }
                    Err(err) => serde_json::json!({"error":err.to_string()}),
                }
                .to_string()
            })),
        )?;
        let execute = || -> rquickjs::Result<()> {
            ctx.eval::<(), _>(include_str!("geometry.js"))?;
            ctx.eval::<(), _>(include_str!("heights.js"))?;
            ctx.eval::<(), _>(include_str!("platforms.js"))?;
            ctx.eval::<(), _>(include_str!("generators.js"))?;
            ctx.eval::<(), _>(include_str!("themes.js"))?;
            ctx.eval::<(), _>(include_str!("scaling.js"))?;
            ctx.eval::<(), _>(include_str!("flattening.js"))?;
            ctx.eval::<(), _>(include_str!("garden.js"))?;
            ctx.eval::<(), _>(include_str!("importer.js"))?;
            ctx.eval::<(), _>(include_str!("materials.js"))?;
            ctx.eval::<(), _>(include_str!("object_exporter.js"))?;
            ctx.eval::<(), _>(include_str!("border.js"))?;
            ctx.eval::<(), _>(include_str!("block_calculator.js"))?;
            ctx.eval::<(), _>(include_str!("post_processor.js"))?;
            ctx.eval::<(), _>(include_str!("layer_exporters.js"))?;
            ctx.eval::<(), _>(include_str!("chunks.js"))?;
            ctx.eval::<(), _>(include_str!("inverted.js"))?;
            ctx.eval::<(), _>(include_str!("volume.js"))?;
            ctx.eval::<(), _>(include_str!("progress.js"))?;
            ctx.eval::<(), _>(include_str!("exporter.js"))?;
            ctx.eval::<(), _>(include_str!("tunnels.js"))?;
            ctx.eval::<(), _>(include_str!("entities.js"))?;
            ctx.eval::<(), _>(include_str!("brushes.js"))?;
            ctx.eval::<(), _>(include_str!("events.js"))?;
            ctx.eval::<(), _>(include_str!("properties.js"))?;
            ctx.eval::<(), _>(include_str!("attributes.js"))?;
            ctx.eval::<(), _>(include_str!("undo.js"))?;
            ctx.eval::<(), _>(include_str!("paths.js"))?;
            ctx.eval::<(), _>(include_str!("color_models.js"))?;
            ctx.eval::<(), _>(include_str!("inputs.js"))?;
            ctx.eval::<(), _>(include_str!("project_io.js"))?;
            ctx.eval::<(), _>(include_str!("operations.js"))?;
            let finish: rquickjs::Function = ctx.eval(include_str!("bindings.js"))?;
            let name = Path::new(&script)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            evaluate(ctx.clone(), name, fs::read_to_string(script)?, None)?;
            finish.call::<_, ()>(())?;
            Ok(())
        };
        execute().catch(&ctx).map_err(|e| diagnostic(e).into())
    })
}
fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--mcem-capabilities")) {
        println!("MCEM_RASTER_V1 MCEM_COMPAT_V1");
        return;
    }
    let args = launcher::arguments();
    // Editable project runs also set MCEM_EXPORT_DIRECTORY, to an empty string.
    if launcher::backend()
        || std::env::var_os("MCEM_EXPORT_DIRECTORY").is_some()
        || std::env::var("WP_MCEM_ENGINE").as_deref() == Ok("1")
    {
        platform::select_mcem();
    }
    eprintln!(
        "WorldPainter scripting host version {}.
Copyright 2011-2026 pepsoft.org, The Netherlands.
This is free software distributed under the terms of the GPL, version 3, a copy
of which you can find in the installation directory.\n",
        version()
    );
    let args = args.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let dir = launch(&args).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let warmup = if std::env::var("MCEM_GPU_LIGHTING").as_deref() == Ok("1") {
        std::thread::Builder::new()
            .name("wp-lighting".into())
            .spawn(wp_slope::lighting::warm_up_gpu)
            .ok()
    } else {
        None
    };
    let result = run(args, dir);
    if let Some(thread) = warmup {
        let _ = thread.join();
    }
    if let Err(e) = result {
        eprintln!("ScriptException: {e}");
        std::process::exit(2)
    }
}
