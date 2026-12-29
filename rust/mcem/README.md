# JVM-free Sogndal generation

Run from `rust/`. The native entry point is `mcem/project.py`. It uses MC Earth Maps 1.0.10 for access checks, geographic data, mask and asset preparation, content validation, datapacks and final save assembly. Its Python adapter launches a single Rust executable. No JVM, JNI, Java plugins or Java fallback are used. MCEM still reads its bundled script text for mask names. The upstream Java reference lives in a separate benchmark entry point. The earlier hybrid experiment is archived at commit `c3739ff`.

## Generate

Use the installed MC Earth Maps Python environment and assets with normal project access. Set PYTHON to the environment's interpreter and CACHE to the populated geographic cache. Omit `--offline` to populate a new cache. Use a fresh output directory per run.

```sh
cargo build --release --locked --bin mcem-native
"$PYTHON" mcem/project.py target/sogndal --cache "$CACHE" --offline
"$PYTHON" mcem/project.py target/sogndal-custom --cache "$CACHE" --offline --custom
"$PYTHON" mcem/project.py target/sogndal-large --cache "$CACHE" --offline --custom --resolution 10 --batch-regions 2
cargo test --release --locked
# Linux, with strace. Also run without --custom for bundled trees.
PYTHON="$PYTHON" bash mcem/no-jvm.sh "$CACHE" --custom
```

Open the completed world under `saves/Sogndal`. The executable can also run directly on trusted MCEM inputs with `target/release/mcem-native INPUTS INTERMEDIATE_WORLD TREE_ROOT SPECS [ORIGIN_X ORIGIN_Z] [--city] [--water-level Y] [--no-climate]`. SPECS is a semicolon-separated list of `biome|folder|density` entries. The optional custom_trees.json points to installed model directories. Intermediate chunks use DataVersion 2860 and level.dat uses 3837, matching the WorldPainter 1.20.5 platform. Use the project driver for the finished Minecraft 26.2 world.

## Scope

This ports the Sogndal vanilla export path. It covers rectangular batches of Anvil regions, Y −64 through 319, configurable sea level, surface and water profiles, biome voting, climate conversions, roads, building materials, bundled NBT and Sponge v2 trees, custom anchors and coverage, leaf distances, skylight and exposed water ticks. The default is `solid_stone`. See the underground options below.

Use `--water-level Y` on the project driver to prepare inputs and set sea level together (default 62). For direct replay use the effective water level from the capture. Water is restored over the bathymetry mask. Additional 20 m captures at Y=80 (bundled) and Y=42 (custom) passed the same [metadata checks](../results/sogndal-water-levels.json).

The origin and raster dimensions must be multiples of 16 blocks. Coordinates may be negative. Edge regions contain only the supplied chunks. MCEM retains the core regions and supplies surrounding context for features crossing borders. The current batch including its margins must fit in memory. The default is one region per side at 20 m per block. At 10 m per block Sogndal spans four regions, which fit in one batch with `--batch-regions 2`.

Modded palettes, editable .world projects, detailed caves, entity-bearing models and arbitrary WorldPainter layers remain outside this profile. Extra masks may be ignored. No changes to the separate MCEM checkout are required.

## Underground options

The MCEM 1.0.10 Java bundle selects Dirt for both `solid_stone` and `underilla`. It selects the same Dirt configuration with intensity 8 resources for both `ores_stone` and `ores_dirt`. Rust follows those actual settings, including world-coordinate resource fields, overlap precedence, protected bedrock, and riverbeds above deposits. Lava deposits are disabled by default. Pass `--lava` to allow them.

```sh
"$PYTHON" mcem/project.py target/mines --cache "$CACHE" --offline --underground ores_stone --resource-seed 8844 --lava
```

The project driver chooses a random signed 64-bit resource seed when omitted and records it in resource-seed.txt for ore worlds. Every batch uses that seed, so adjacent windows share deposits. The standalone Rust CLI accepts the same underground, seed and lava options.

Java draws fresh resource offsets when it creates a dimension. To compare the same fields, the following test copies a local reference capture, selects the ore configuration and reads the random offsets from Java before export. Only the test uses Java. Rust receives the offsets via `--resource-offsets`, without reading any Java world data. Use a fresh output directory. The test checks intermediate Anvil data with the same exclusions as the other metadata checks.

```sh
"$VERIFY" mcem/resources.py target/vanilla target/ore-check --lava
```

[Ore comparison results](../results/sogndal-resources.json) cover three bundled layouts and one custom layout. Both lava settings passed. The JVM-free trace also passed on a custom ore project with lava enabled and resource seed 8844.

## Intermediate save checks at 5947d98

[Detailed counts](../results/sogndal-parity.json) compare intermediate Anvil saves from Java WorldPainter and Rust using identical prepared rasters and tree assets. Each row includes both the bundled and custom FLNB profiles. Counts are per profile.

| Resolution | Regions | X and Z range | Chunks | Block states checked | Biome cells checked | Differences |
|---|---:|---|---:|---:|---:|---:|
| 20 m | 1 | 0 through 511 | 1,024 | 100,663,296 | 1,572,864 | 0 |
| 10 m | 4 | −512 through 511 | 4,096 | 402,653,184 | 6,291,456 | 0 |

The checker decodes block names and properties and every 3D biome cell. With `--metadata` it checks both light channels at every block, all section and chunk metadata, the ordered fluid tick lists (2,979 ticks across these cases), and level.dat except LastPlayed. WorldPainter randomizes delays. Each delay must be 1–30 ticks. Region timestamps, compression and palette order are outside the comparison. All four cases passed.

At f20f898 both 10 m profiles also matched on block states and biomes when exported in four windows with 128 blocks of context cropped from one prepared input. Preparing geography independently with different MCEM batch sizes changed some biome, surface and tree masks before Rust ran. Use shared inputs to isolate exporter behavior.

The four-region custom project passed the JVM-free trace. A local Minecraft 26.2 server opened a copy, verified birch wood in snowy taiga at (−32, 82, 69), and saved successfully.

To check existing exports, point JAVA_ROOT and RUST_ROOT at directories containing dem_modified/region. For the split check use the prepared 10 m custom TIFF directory and corresponding tree root and specifications. VERIFY needs NumPy, nbtlib and rasterio. Use a fresh output directory.

```sh
"$VERIFY" mcem/diff.py "$JAVA_ROOT" "$RUST_ROOT" --bounds -512 -512 512 512 --metadata --require-match
"$VERIFY" mcem/windows.py "$INPUTS" target/window-check "$TREE_ROOT" "$SPECS" --city
PYTHON="$PYTHON" bash mcem/no-jvm.sh "$CACHE" --custom --resolution 10 --batch-regions 2
```

Omit `--city` for bundled windows. For the 20 m comparison omit `--bounds`.

## Vanilla climate and terrain regression

Use a 20 m bundled capture to exercise biome masks that are empty in Sogndal. The check copies the input directory, disables trees, then paints biome strips with a snow line and overlapping coral, ice, temperature and ocean depth masks. It runs the Java reference and Rust without timing, with climate conversion enabled and disabled. It also exercises layered bare terrain, desert cliffs, and the omitted air sections above uniform plains. Use a fresh destination.

```sh
"$PYTHON" mcem/reference.py target/vanilla --capture --cache "$CACHE" --offline
"$VERIFY" mcem/climate.py target/vanilla target/climate-regression
```

The synthetic masks test vanilla biome assignment. They do not exercise the entire project-specific object and terrain catalogue.

## Historical benchmark procedure

Performance testing is paused. The measurements below predate the multi-region and placement changes.

The benchmark additionally needs Java 17 and the MCEM WorldPainter bundle, GNU time for direct replay and a VERIFY Python environment with nbtlib and NumPy. Choose available CPU IDs. Captures contain local asset paths and are not portable.

```sh
PYTHON="$PYTHON" VERIFY="$VERIFY" taskset -c 6-8 bash mcem/complete.sh "$CACHE"
# Use the directory printed by complete.sh
"$VERIFY" mcem/report.py target/complete-XXXXXXXX
"$PYTHON" mcem/reference.py target/bundled --capture --cache "$CACHE" --offline
"$PYTHON" mcem/reference.py target/custom-capture --custom --capture --cache "$CACHE" --offline
taskset -c 3 "$VERIFY" mcem/benchmark.py target/bundled target/custom-capture --runs 2
```

The complete benchmark measures EarthGenerator.generate, including geography, validation and save assembly, without capture copies. The standalone benchmark times fresh exporter processes on the same TIFFs and local assets, including startup and intermediate output. Each pair runs sequentially and order reverses for the second pair. The two benchmark suites ran concurrently on separate CPU sets on a Ryzen 9 9900X. Other validation processes also ran on the host. These are small-sample measurements with cached inputs.

The comparison checks every section of 1,024 chunks, decoding palette indices and comparing block names with properties and all 3D biome cells. Non-air union counts positions occupied in either save. Shared tree positions count logs, wood or leaves in both, regardless of species and properties. Light arrays, tick queues and world metadata are outside this comparison. Full NBT equality is not claimed.

## Results at 4d9ae11

Each row shows the median of two runs per engine. Both input TIFF fingerprints match the earlier Sogndal captures. The project covers 61.202–61.254° N, 7.038–7.169° E at 20 m per block with 1.5× vertical exaggeration. Custom enables FLNB trees, slope filtering, expanded habitats, natural forest floor and city details.

| Profile | Work measured | Java | Rust | Ratio |
|---|---|---:|---:|---:|
| bundled | Complete project | 16.16 s | 6.33 s | 2.55× |
| bundled | Standalone export | 20.59 s | 1.10 s | 18.75× |
| custom | Complete project | 15.44 s | 6.13 s | 2.52× |
| custom | Standalone export | 18.36 s | 1.03 s | 17.83× |

Standalone median peak RSS fell from 704 to 327 MiB for bundled and from 738 to 308 MiB for custom. The Rust exporter processes a narrower set of features. These ratios describe the measured implementations and include Java startup and script loading.

Both profiles matched all 1,572,864 biome cells. Bundled differed at 136,299 of 41,014,832 occupied positions (91,665 involving trees). Custom differed at 47,332 of 40,613,781 (7,141 involving trees). All four comparisons per profile returned the same counts.

Both production runs passed the empty-PATH trace test. A separate local Minecraft 26.2 server opened copies, verified a spruce log in snowy plains at (236, 64, 260) and spruce wood in snowy taiga at (236, 72, 292) respectively, then flushed and saved both worlds. Server tests were outside the timings.

Raw results are available for [complete generation](../results/sogndal-native-complete.json), [bundled replay](../results/sogndal-native-bundled.json) and [custom replay](../results/sogndal-native-custom.json). Older files without native in the name describe the archived JNI experiment.
