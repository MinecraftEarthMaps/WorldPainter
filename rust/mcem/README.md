# MC Earth Maps terrain and object port

Use this path for real MC Earth Maps projects. It is an opt-in hybrid. Rust runs inside the Java scripting process via JNI. The standalone `wp-export` binary still targets the older, simpler 1.18 test profile.

## What runs where

- MC Earth Maps prepares the DEM, geography, climate, land cover, classification and masks. WorldPainter loads its configuration, runs the existing stage scripts and maintains the dimension. Script order matters because later stages filter on earlier results.
- [The Rust compositor](../src/compositor.rs) converts DEM levels, applies discrete mask tables, terrain, biome, layer, altitude and slope predicates, and processes ocean levels, exposed rock, water profiles and forest-floor routing. Java passes rectangular rasters, creates the corresponding layer objects and commits writes. A process handles one MCEM batch. Cached heights and biome selectors assume that lifecycle.
- [Rust object placement](../src/objects.rs) handles the seeded random sequence, grid and density tests, jitter, weighted model choice, vertical variation, flooding and foundations, rotations, mirrors, collision decisions and voxel replacement. The provider uses inclusive cumulative weights to preserve Java's boundary behavior. Rust calls back into the mutable world synchronously, so an earlier placement can block a later one.
- Java still loads NBT and schematic assets, supplies transformed model blocks and neighborhood information, applies actual material writes, handles cross-region fixups and entities, runs the remaining layer exporters, lighting, and Anvil serialization. MCEM validates and installs the save. A JVM is required.

The build stages adapter classes and script variants under target/. It uses the fork's source and the MCEM checkout's support classes. It does not replace installed jars or change the desktop application's default. The adapters depend on these source layouts and on MCEM's single-batch scripting contract. Arbitrary WorldPainter scripts, partial or scaled masks, custom plugin object providers and independent asset decoding are outside this path. Multi-region tree seams and other custom packs still need independent testing.

## Sogndal project

The generator makes a fresh 512 × 512 block project covering a selection around Sogndal, Norway (61.202–61.254°N, 7.038–7.169°E). It uses 20 m per block, 1.5× vertical exaggeration, January snow, seed 326 and Minecraft Java 26.2. MCEM downloaded real elevation, coastline, hydrography, GLC FCS, WorldClim, seasonal and OpenStreetMap inputs. No project locations, account files, datasets or assets are uploaded by the runner.

The bundled profile selected eight forest biome profiles. Custom uses the MCEM original tree collection (FLNB), expanded surface biomes, tree slope exclusion, natural forest floors and city details. Each save contains 1,024 overworld chunks.

### Finished project timings

| Profile | Java | Hybrid | Time saved |
|---|---:|---:|---:|
| Bundled | 15.76 s | 15.13 s | 4.0% |
| Custom | 14.06 s | 13.47 s | 4.2% |

[Two complete pairs per profile](../results/sogndal-complete.json) used the final DEM conversion, alternating which backend ran first. These are medians of EarthGenerator.generate wall time with a populated local geographic cache. This includes project admission, geographic processing, classification, capturing masks, the compositor, export, content validation and save finalization. JVM startup is included. Download time and Python interpreter startup are excluded. Both processes used CPUs 6–8, one export worker and a 1,816 MiB JVM heap limit. With two pairs and one location, these are indicative measurements only. These timings and the single-core timings below use different CPU allowances and heap sizes.

### Controlled compositor and export timings

| Profile | Java | Hybrid | Time saved | Java peak RSS | Hybrid peak RSS |
|---|---:|---:|---:|---:|---:|
| [Bundled](../results/sogndal-bundled.json) | 16.91 s | 15.32 s | 9.4% | 733.6 MiB | 634.1 MiB |
| [Custom](../results/sogndal-custom.json) | 18.08 s | 16.21 s | 10.4% | 731.0 MiB | 631.4 MiB |

Four pairs per profile ran in alternating order. Each process was pinned to logical CPU 3, with one Java export worker, one active JVM processor and a 4 GiB heap limit. Times and GNU time peak RSS are medians. The clock includes startup, reading the same captured TIFFs, scripts, composition, placement, lighting, compression and writing the intermediate save. It excludes data preparation and MCEM finalization. These measurements used the placement and compositor revision 13d4110, before DEM conversion moved to Rust. The full runs above include that conversion. The machine was shared during these tests. Small differences should be treated cautiously.

The hybrid processed 103 raster passes and 1,436,198 mapped writes on bundled trees, and 137 passes and 1,480,479 writes on custom. The sampler recorded 4,965 immediate placements and 132 deferred checks on bundled, and 1,398 immediate placements and 59 deferred checks on custom. These counts include object layers other than trees. Deferred checks can fail.

### Validation

[The checker](check.py) compares the entire expected chunk set, block palettes and packed arrays, light, biomes, block entities, tick lists, and level settings. Finished saves also include checks of data and datapacks. It ignores compression, file timestamps, LastPlayed and fluid tick delay values. Two independent Java exports differed in 635 fluid delays across 44 chunks. Tick positions, types, priorities and ordering must still match. MCEM run metadata has distinct output locations and job identifiers and is outside the game comparison.

Finished 26.2 saves passed these checks for both vanilla profiles and the bundled Terralith and Biomes O' Plenty variants. The two vanilla custom saves loaded on an isolated 26.2 server. Both confirmed minecraft:oak_log at (168,109,323) and minecraft:grove at that location. An attempted upgrade of both 26.2 saves to server 26.4.1 failed registry loading on the version-specific no-lava datapack. Use the matching server version. The modded profiles were checked offline only.

## Reproduction

Run from rust/ on Linux with Rust, Python 3.12, Java 17, javac with --release 17 support, and GNU time. The reference environment used a Ryzen 9 9900X, Rust 1.100.1, OpenJDK 17.0.21.1 and javac 25.0.1. The Java baseline is the production MCEM 2.26.1-SNAPSHOT WorldPainter bundle. The local MC Earth Maps checkout was based on 097fd98 with existing working-tree edits including 26.x handling. Keep the MCEM dependency environment, assets and normal project generation access available. All captures reference local absolute paths.

```bash
export MCEM="$(realpath ../../MCEarthMaps)"
export PYTHONPATH="$MCEM/src"
# Set PYTHON to the Python executable in the MCEM environment.
export PYTHON="${PYTHON:-python3}"
python3 -m venv target/verify
export VERIFY="$PWD/target/verify/bin/python"
"$VERIFY" -m pip install nbtlib==2.0.4 numpy
python3 mcem/build.py
"$PYTHON" mcem/project.py target/reference --cache target/cache
"$PYTHON" mcem/project.py target/original --cache target/cache --custom
taskset -c 3 "$VERIFY" mcem/benchmark.py target/reference target/original
taskset -c 6-8 mcem/complete.sh target/cache
# Substitute the directory printed by complete.sh.
"$VERIFY" mcem/report.py target/complete-XXXXXXXX
```

Choose CPU indices supported on the host. The initial captures need network access. Repeated complete runs use cached geography and the normal MCEM account check. To run one hybrid export, add `--native` to project.py with a fresh output directory. Use `--mode terralith` or `--mode biomesoplenty` for the modded bundled profiles. The verifier accepts two finished project roots or two replay directories. Raw saves, logs and per-run timings remain under target/.
