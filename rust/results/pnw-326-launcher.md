# PNW 1:326 with the external launcher and optimized Rust exporter

The [launcher](../tools/launch-mcem) and Rust exporter saved **0.57 seconds
per world** across four alternating pairs. The script and export stage
accounted for 0.38 seconds of that reduction. Each pair used the same
MC Earth Maps snapshot, prepared geography, script, assets and 12,288 chunks.

| Mean of four fresh saves | Checkpoint `e97999c` | Local `5512b81` | Change |
| --- | ---: | ---: | ---: |
| Full generation | 11.091 s | 10.524 s | −5.1% |
| Script and export | 4.317 s | 3.932 s | −8.9% |
| Outside wpscript | 6.775 s | 6.592 s | −2.7% |
| Engine CPU time | 22.15 s | 18.17 s | −18.0% |
| Mean peak engine RSS | 4.24 GiB | 4.27 GiB | +0.6% |

The [original Java runs](pnw-326.md) averaged 51.18 seconds overall and
44.07 seconds for the engine. Relative to those earlier measurements, the
updated pipeline ran **4.86× as fast overall** and **11.21× as fast in the
engine**. Java was not retimed in this experiment.

## What changed

* The launcher sets process-local defaults for GDAL (4 threads), OpenBLAS
  (1) and OpenMP (1) before the application imports its libraries. Nonempty
  overrides take precedence. The private Java adapter still runs the same
  Rust scripting command. See the [settings experiment](pnw-326-outside-wpscript.md)
  for a separate comparison with the engine held constant.
* The [Anvil writer](../src/mc118.rs) moves completed section tags directly
  into the chunk, reuses the resolved biome indices and detects uniform
  sections using contiguous vertical runs. It retains expanded all-air
  sections' data arrays and the first-use palette order of mixed sections.
* The [regional lighting pass](../src/lighting.rs) skips the opaque base and
  fully sunlit levels outside the reach of emitters and leaf updates.
  At most 14 steps from a level-15 source can receive nonzero block light.
  The [object pass](../src/lighting/dirty.rs) looks up one light section
  for all four sides of an interior column. Border columns still read each
  neighbour separately. Both passes preserve Java's traversal order.

## Timing and output checks

| Pair | Order | Prior full | Local full | Prior engine | Local engine |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | Prior first | 11.120 s | 10.520 s | 4.337 s | 3.928 s |
| 2 | Local first | 11.141 s | 10.527 s | 4.338 s | 3.917 s |
| 3 | Prior first | 11.060 s | 10.547 s | 4.305 s | 3.965 s |
| 4 | Local first | 11.045 s | 10.503 s | 4.286 s | 3.919 s |

Each run used a fresh Python process and output directory. The prior group
used the private `JAVA_HOME` with no thread overrides. The local group
used `tools/launch-mcem` with the headless Python entry point. The runs
measure both changes together on a shared Ryzen 9 9900X workstation.
Full time covers `EarthGenerator.generate` through installation, excluding
dataset preparation and application startup. The engine interval includes
the benchmark's input capture. GNU time recorded CPU time and peak RSS.

All eight runs used 12 export workers, four mask writers and three validation
workers. They reused zero output regions. The 105 TIFFs, seven JSON files
and configuration matched by SHA-256. Minecraft 26.2 validation retained
the grass rename. The isolated builds exclude unrelated working tree edits.

All four installed pairs, two comparisons with saved Java worlds and two
raw Rust comparisons (including four-worker disk staging) matched on block
types and positions, biomes, heightmaps, sky light and block light. Only
the known random leaf-litter facing, fluid tick delay and `LastPlayed`
differences remained. The comparison covers decoded world data for this
project. File compression, palette order and region timestamps can differ.

The existing sparse lighting replay also matched the earlier implementation
across four platform versions and eleven flag combinations. Both the
checkpoint and local build passed 13 of 14 repository tests. The separate
`mcem-native` executable's `light::sky_and_lateral_spread` test returned 12
with an expected value of 14 in both builds. The launcher uses `wpscript`.

[Individual measurements and comparison counts](pnw-326-launcher.json) ·
[MC Earth Maps follow-up task](mc-earth-maps-performance-task.md)
