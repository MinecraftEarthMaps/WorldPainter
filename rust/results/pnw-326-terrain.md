# Terrain generation and regional post-processing at 1:326

The [lighting and leaf-distance benchmarks](pnw-326-lighting.md) use this
build as their baseline.

For the [Pacific Northwest project](pnw-326.md), the new Rust build cut
average script and export time by **14.8%**. Complete MC Earth Maps
generation took **14.03 s** on average, saving **1.09 s** per world
compared with the [previous optimized build](pnw-326-optimized.md).

| Mean of four runs per build | Previous Rust | Updated Rust | Reduction |
| --- | ---: | ---: | ---: |
| Full generation | 15.12 s | 14.03 s | 7.2% |
| Script and export | 8.22 s | 7.01 s | 14.8% |
| Engine CPU time | 51.44 s | 37.94 s | 26.3% |
| Peak engine RSS | 4.41 GiB | 4.30 GiB | 2.6% |

The earlier [Java runs](pnw-326.json) averaged 51.18 s overall
and 44.07 s in the engine. Relative to those historical averages, this
Rust build ran 3.65× as fast overall and 6.29× as fast in the
engine. Only the two Rust builds were timed together in this round.

## What changed

- [Chunk generation](../src/chunk_factory.rs) stores the 256 vertical columns
  in one buffer and reads neighbouring heights directly within a tile.
  Fixed subsurface spans use a single fill with the platform's stored block ID.
  Procedural terrain and custom materials keep their original sampling order.
- [Named palettes](../src/materials.rs) scan the empty sky 16 blocks at a
  time and still distinguish air from cave air and void air.
- [Regional post-processing](../src/post_process.rs) starts at the first
  block above known dry, inert ground. It records the columns that contain
  flowing or stationary fluids after repairs. Neighbour checks and fluid
  scheduling still run in the second pass in the original order.
  Numbered platforms keep their legacy rules. Script-provided worlds keep
  their individual read and write callbacks.

The Rust library field `Chunk.columns` now uses `Columns`. Code that constructs
a chunk directly can use `Columns::filled(height, id)`. Indexing remains
`columns[x + 16 * z][y - min]`. The wpscript interface is unchanged.

## Diagnostic replay

| Stage | Previous worker time | Updated worker time | Reduction |
| --- | ---: | ---: | ---: |
| Terrain | 6.56 s | 1.64 s | 75.0% |
| Regional post-processing | 10.02 s | 2.78 s | 72.3% |

These times sum elapsed work across parallel workers in one instrumented
replay per build using the same recorded script inputs. Workers overlap,
so the totals can exceed wall time. Fluid candidate collection moved into
the first pass. Both passes are included in regional post-processing.
The updated replay spent 19.46 worker seconds calculating block properties,
including light and leaf distances. That was the largest remaining regional stage.
The release builds below had all temporary timing probes removed.

## Full generation runs

| Execution order | Full generation | Script and export | Engine CPU time | Peak engine RSS |
| --- | ---: | ---: | ---: | ---: |
| oldt1 | 14.631 s | 7.866 s | 49.07 s | 4.41 GiB |
| newt1 | 13.470 s | 6.676 s | 36.05 s | 4.31 GiB |
| newt2 | 13.499 s | 6.676 s | 36.47 s | 4.29 GiB |
| oldt2 | 14.748 s | 7.903 s | 50.39 s | 4.41 GiB |
| oldt3 | 15.644 s | 8.753 s | 54.42 s | 4.41 GiB |
| newt3 | 14.851 s | 7.582 s | 40.63 s | 4.29 GiB |
| newt4 | 14.319 s | 7.092 s | 38.59 s | 4.29 GiB |
| oldt4 | 15.469 s | 8.363 s | 51.87 s | 4.41 GiB |

The `oldt` runs used the previous release from `a0e4954` and the `newt`
runs used `a847a78`. Median script and export times were 8.133 s and
6.884 s respectively. The shared workstation and small sample
count limit how far these results can be generalized. Other jobs were active
during the run. All four pairs are included.

Every run used the same frozen MC Earth Maps source, original script,
12 workers, warm geographic cache and a fresh save directory. No region
outputs were reused. All 105 TIFFs, seven JSON files and the configuration
matched byte for byte across the timed runs. Full generation measures
`EarthGenerator.generate`. Script and export time comes from the manifest
field `worldpainter_composition_export_seconds`. GNU time recorded engine
CPU and memory usage. The [raw measurements](pnw-326-terrain.json) include
the input and binary hashes.

## Output checks

All eight saves passed MC Earth Maps validation. The full-height comparisons
covered 12 regions, 12,288 chunks, 1,194,237,952 block states and 18,659,968
biome cells per pair. Block types and positions, biome cells, lighting
and scheduled fluid updates matched. Each save had empty heightmap
compounds. The only decoded differences were leaf litter direction,
fluid tick delays and the save timestamp
(`LastPlayed`). The [Java controls](pnw-326.md) document the unseeded values.

| Pair | Leaf litter direction changes | Fluid delay changes |
| --- | ---: | ---: |
| oldt1 vs newt1 | 29,224 | 26,796 |
| oldt2 vs newt2 | 29,177 | 26,847 |
| oldt3 vs newt3 | 29,346 | 26,820 |
| oldt4 vs newt4 | 29,141 | 26,829 |
| java-A vs newt1 | 29,065 | 26,859 |
| java-B vs newt2 | 29,109 | 26,923 |
| baseline-profile vs disk-terrain | 29,198 | 26,852 |

The Java saves came from the earlier comparison. The final row checks
disk staging with four workers and compares raw engine output
before MC Earth Maps validation. The other rows compare installed worlds.
The comparison excludes file compression, palette order, region timestamps
and application logs.
