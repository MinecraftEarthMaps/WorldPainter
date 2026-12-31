# Rust WorldPainter

`wpscript` runs WorldPainter JavaScript with QuickJS and native Rust bindings.
`wp-world` exports a saved `.world` project to a Minecraft Java Edition world.
Both commands run without a JVM.

## Build

Use a current stable Rust toolchain and a C compiler for QuickJS. Build from
the repository root so the WorldPainter resources are available.

```sh
cd rust
cargo build --release --locked --bins
```

## Run a script

Save this example as `import.js` alongside a grayscale heightmap named
`hills.png`. Run the command from the directory containing both files.

```js
var map = wp.getHeightMap().fromFile("hills.png").go();
var world = wp.createWorld().fromHeightMap(map).go();
wp.saveWorld(world).toFile("hills.world").go();
```

```sh
target/release/wpscript import.js
```

Use trusted scripts only. Scripts can read local files and replace saves.
Only registered WorldPainter and Java classes are available through
`Java.type`. The runtime cannot load arbitrary Java plugins.

## Export a project

```sh
target/release/wp-world hills.world Hills
target/release/wp-world --help
```

The second argument names the world directory. To replace an existing world,
close it first and pass `--backup` or `--backup-to PATH`. Check the export
messages for unsupported layers or other incomplete features.

Region exports use the available CPUs and memory by default. Set
`WP_THREADS` for `wpscript` or use `wp-world --threads N` to override the
worker count. Both commands support these optional settings.

- `WP_GPU_LIGHTING=1` enables OpenCL lighting and leaf distances with CPU
  fallback. `WP_LIGHTING_QUEUES=2` requests a second device queue.
- `WP_GLOBAL_FIXUPS=1` defers cross-region object placement until all
  regions have been written. This changes placement order.

The files in `tools/` regenerate the embedded WorldPainter catalogs and
serialization schemas when the Java definitions change.
