# WorldPainter Rust feasibility study

Start with a headless terrain engine. Keep Java available for compatibility and as a reference during migration. The first experiment ports the dense slope calculation used by terrain filters. It does not establish that slope dominates generation time.

## Single-core slope sweep

| Implementation | Cached elevation | Synthetic |
|---|---:|---:|
| Fork Java Dimension.getSlope | 25.255 ms | 25.227 ms |
| Bundled Java Dimension.getSlope | 25.222 ms | 25.226 ms |
| Flat Java float array | 1.980 ms | 1.982 ms |
| Flat Rust f32 slice | 0.474 ms | 0.473 ms |

On cached elevation the dense Java loop was 12.8× faster than the fork. Rust was 4.2× faster than that Java loop and 53.3× faster than the fork. These ratios describe this implementation and workload only.

Each pass computes 1,044,484 slopes on a 1024 × 1024 grid, crossing all internal 128-block tile boundaries. All four implementations produced identical float bytes on both inputs. The untouched one-cell perimeter is zero in the harness. Missing tiles, world edges, arbitrary floating-point inputs, undo, concurrent edits and layer side effects are outside the test.

The Java control removes tile lookups, synchronized access, readability checks and fixed-point conversion from the timed loop. It quantifies their combined cost for a read-only bulk scan. Both dense implementations begin with decoded floats. A real backend has to produce or maintain that buffer. A full scan may lose to evaluating only a sparse mask. No timing here includes setup, startup, buffer conversion, checksumming, disk I/O, scripting or export.

The benchmark uses [WorldPainter 8e3329a](https://github.com/MinecraftEarthMaps/WorldPainter/tree/8e3329aa7e7014dcda08f7ad25b8cb8fa97b4d2b). The fork run compiles Dimension, Tile and their snapshot classes from that revision. Other classes come from MC Earth Maps' bundled Java libraries. The bundled run places those jars first, including WPCore.jar (SHA-256 bc8f0b4be81cd9a16ac98dad48b088d26835f70cb5e058a0f831f5ea43ad06ad). This is a focused source comparison, not a full Maven build.

Test system was a Ryzen 9 9900X on Linux, pinned to logical CPU 3, OpenJDK 17.0.21.1, javac 25.0.1 targeting 17, Rust 1.100.1 release defaults. Each mode ran in four fresh processes with rotating order, 10 warm-ups and 15 measured passes each. Times are medians of process medians. See [terrain](results/terrain.json) and [synthetic](results/synthetic.json) for raw nanoseconds and input/output hashes.

## Reproduce

Use Bash, Python 3, Rust 1.88+, Java 17 and javac supporting --release 17. The script fetches a checksum-pinned annotations jar from Maven Central. Set WP_SRC to the checkout root and WP_LIB to the directory containing the bundled WorldPainter jars if the sibling defaults differ. Set JAVAC if the compiler is outside PATH.

```sh
cargo test
taskset -c 3 ./run.sh
# Optional cached elevation example, requires Pillow
taskset -c 3 ./run.sh ../../.local-test/continuous/fresh/cache/terrarium
```

Omit taskset to run without pinning. Results go to target/. The default fixture includes ramps, fractional heights, cliffs and terrace changes. The second uses zoom 15 Terrarium tiles x=17029–17032 and y=9350–9353, scaled at 10 metres per block above level 62, quantized to 1/256 and bounded to [-64,319]. This is an experimental transform. The cache stays local.

## Migration plan

The fork has 721 main Java files and 155,142 lines including comments. WPCore accounts for 464 files, WPGUI for 243 and WPDynmapPreviewer for 14. Treat desktop replacement as its own project. MC Earth Maps already launches ScriptingTool as a subprocess in worldpainter_backend.py, giving a practical way to switch engines per job.

1. **Measure one complete job first.** Freeze the seed, input rasters, masks, object packs, script order, Java heap and worker count. Run a small coastal selection and a larger mountainous selection with trees enabled and disabled. Record cold wall time, peak process-tree RSS, CPU time and bytes written. Profile Java with JFR and time import, each script stage, object placement and export separately. If slope takes 5% of wall time, eliminating it entirely saves at most 5%.
2. **Port the slope-dependent part of stage five.** Add a Rust CLI accepting a versioned manifest and binary raster paths. Start with the vanilla worldpainter_p5.js masks. Compute slopes once per unchanged height field, apply thresholds in original order, and preserve terrain predicates. Include conversion and return costs. Compare against both existing scripts and a batched Java implementation. Use 128 × 128 tile buffers with a one-cell halo, explicit missing-neighbor rules and dirty-neighbor invalidation. Keep Java fallback until layer arrays agree exactly.
3. **Replace the compositor incrementally.** Model raw heights, water, terrain IDs, bit/nibble/byte layers and biome defaults. Translate known scripts into ordered operations. Preserve coordinate rounding, negative tile coordinates, random number sequences and object placement order. Check intermediate snapshots after each stage. Run independent regions in parallel only after testing writes across borders and identical results across thread counts.
4. **Build a complete export path for one Minecraft version.** Use WorldPainterChunkFactory, FirstPassLayerExporter, SecondPassLayerExporter, Fixup, BlockPropertiesCalculator and JavaWorldExporter as the behavior reference. Validate decoded region contents including palettes, block states, biomes, entities, light and heightmaps. Ignore compression and timestamps only where semantically irrelevant. Test load and traversal in the target game. Expand platform coverage after this passes.
5. **Address desktop compatibility separately.** WorldIO writes Java object streams. Use a Java import/export bridge with round-trip fixtures for legacy .world projects. Inventory plugin APIs and custom scripts before replacing the JVM. Tackle brushes, undo, selection, rendering, preview and packaging against recorded editing sessions. The upstream build guide also lists commercial JIDE dependencies for the current GUI.

Proceed to broader replacement only if full jobs show a meaningful time or memory advantage over batched Java with equivalent output. Preserve Java as an oracle for every supported version.

The Rust calculation adapts WorldPainter Dimension.doGetSlope and Tile.doGetSlope. See [LICENSE](../LICENSE) and the [upstream source](https://github.com/MinecraftEarthMaps/WorldPainter/tree/8e3329aa7e7014dcda08f7ad25b8cb8fa97b4d2b/WorldPainter/WPCore/src/main/java/org/pepsoft/worldpainter).
