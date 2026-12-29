# Faster native PNW export at 1:326

The [terrain and regional post-processing measurements](pnw-326-terrain.md)
use this optimized build as their baseline.

The optimized Rust engine reduced average full generation time from **34.39 s**
to **15.02 s** on the [same Pacific Northwest project](pnw-326.md).
The engine itself took **8.18 s**, including startup and the complete
WorldPainter script. Peak resident memory fell by 18.2%.

| Mean elapsed time | Earlier Rust | Optimized Rust | Speedup |
| --- | ---: | ---: | ---: |
| Full generation | 34.39 s | 15.02 s | 2.29× |
| Script and export | 27.41 s | 8.18 s | 3.35× |

For context, the [previous Java measurements](pnw-326.json) averaged
51.18 s for full generation and 44.07 s for the engine. Using those earlier timings
gives a 3.41× overall speedup and a 5.39× engine speedup.
The paired runs below measured the Rust changes on the same machine.

## Where the time went

A replay of the saved inputs measured 18.96 s in local lighting and leaf
distance calculations for 401 accepted cross-region objects. The optimized
replay spent 1.69 s there. Temporary region staging took 1.47 s before and
0.08 s after. These are diagnostic measurements from individual engine
replays. The final builds used for the table had the timing probes removed.

- [Local lighting](../src/lighting/dirty.rs) indexes the chunks, columns and
  packed light arrays once for each object. Neighbouring columns see updates
  immediately in the original sweep order.
- [Regional lighting](../src/lighting.rs) bounds temporary arrays by the
  highest occupied block plus the 15-block light propagation range. Named
  formats already omit the empty sunlit sections above it. The output writer
  packs adjacent light values together.
- [Object placement](../src/export/store.rs) keeps rendered owner chunks
  in memory when a parallel file export with global object fixups fits in a
  single worker batch. Other exports retain the temporary file store. Both
  paths use the same placement order and chunk cache.

## Measured runs

| Run | Full generation | Script and export | Engine CPU time | Peak engine RSS |
| --- | ---: | ---: | ---: | ---: |
| base1 | 34.16 s | 27.255 s | 83.38 s | 5.39 GiB |
| opt1 | 15.29 s | 8.451 s | 53.80 s | 4.41 GiB |
| opt2 | 14.74 s | 7.901 s | 49.28 s | 4.41 GiB |
| base2 | 34.62 s | 27.561 s | 82.79 s | 5.39 GiB |

The reference executable was the original release binary from `8f03776`.
The optimized release came from `a0e4954`. The table lists execution order.
Each run used 12 export workers, the same prepared geographic data and a new
save directory. There were zero reused output regions. All 105 TIFFs,
seven JSON files and the WorldPainter configuration matched byte for byte
between the four Rust runs. This includes 29 masks in the biomes subdirectory.
All four ran the unchanged combined script through the same MC Earth Maps
source snapshot and private `JAVA_HOME` launcher.

The full time measures `EarthGenerator.generate` with a warm geographic cache.
The engine time comes from `worldpainter_composition_export_seconds`. GNU time
recorded CPU time and peak RSS for the engine process. These are two samples
per build on a shared workstation, so results can vary with system load and
project settings. See [the measurements](pnw-326-optimized.json) for exact values.

## Output checks

All four saves passed MC Earth Maps validation for Minecraft 26.2. Full-height
comparisons of 12,288 chunks in 12 regions found identical block types,
positions, biome cells, sky light and block light. The same fluid updates
were scheduled in the same order. Only leaf litter directions, fluid delays
and the save timestamp varied across the decoded data. The original Java
comparison documents the two unseeded random sources.

| Comparison | Leaf litter direction changes | Fluid delay changes |
| --- | ---: | ---: |
| base1 vs opt1 | 29,127 | 26,832 |
| base2 vs opt2 | 29,193 | 26,873 |
| java-A vs opt1 | 29,049 | 26,851 |
| java-B vs opt2 | 28,996 | 26,917 |
| baseline-profile vs disk-final | 29,172 | 26,905 |

The two Java saves came from the earlier run. The last row checks the disk
path by replaying the captured script command with four workers. It compares
raw engine output before MC Earth Maps validation. All other rows compare
the installed saves. Compression, palette order, region timestamps and
application logs are outside these checks.
