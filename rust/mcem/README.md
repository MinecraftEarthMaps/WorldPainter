# JVM-free Sogndal generation

Run from `rust/`. The native entry point is `mcem/project.py`. It uses MC Earth Maps 1.0.10 for access checks, geographic data, mask and asset preparation, content validation, datapacks and final save assembly. Its Python adapter launches a single Rust executable. No JVM, JNI, Java plugins or Java fallback are used. MCEM still reads its bundled script text for mask names. The upstream Java reference lives in a separate benchmark entry point. The earlier hybrid experiment is archived at commit `c3739ff`.

## Generate

Use the installed MC Earth Maps Python environment and assets with normal project access. Set PYTHON to the environment's interpreter and CACHE to the populated geographic cache. Omit `--offline` to populate a new cache. Use a fresh output directory per run.

```sh
cargo build --release --locked --bin mcem-native
"$PYTHON" mcem/project.py target/sogndal --cache "$CACHE" --offline
"$PYTHON" mcem/project.py target/sogndal-custom --cache "$CACHE" --offline --custom
cargo test --release --locked
# Linux, with strace. Also run without --custom for bundled trees.
PYTHON="$PYTHON" bash mcem/no-jvm.sh "$CACHE" --custom
```

Open the completed world under `saves/Sogndal`. The executable can also run directly on trusted MCEM inputs with `target/release/mcem-native INPUTS INTERMEDIATE_WORLD TREE_ROOT SPECS`. SPECS is a semicolon-separated list of `biome|folder|density` entries. The optional custom_trees.json points to installed model directories. The intermediate region and level.dat use DataVersion 2860. Use the project driver for the finished Minecraft 26.2 world.

## Scope

This ports the Sogndal vanilla export path. It covers one 512 × 512 region at (0,0), Y −64 through 319, sea level 62, surface and water profiles, biome voting, climate conversions, roads, building materials, bundled NBT and Sponge v2 trees, custom anchors and coverage, leaf distances, skylight and exposed water ticks. The project uses the solid_stone option. The Java bundle reports Dirt as its actual subsurface, which the Rust implementation follows.

Other regions, modded palettes, editable .world projects, other underground options, entity-bearing models and arbitrary WorldPainter layers are outside this profile. Extra masks may be ignored. Surface thickness, scrub and decorative plants, model placement and orientation, region-edge clipping, lighting and fluid scheduling can differ. The standalone Rust binary does not replace the MC Earth Maps desktop application. No changes to the separate MCEM checkout are required.

## Compare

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
