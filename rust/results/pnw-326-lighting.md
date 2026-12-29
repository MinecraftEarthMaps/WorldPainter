# Lighting and leaf distances on the PNW 1:326 project

The optimized Rust wpscript took **4.37 seconds** on average for the
[Pacific Northwest export](pnw-326.md). That saved **2.44 seconds**
in the engine per world compared with the [previous Rust build](pnw-326-terrain.md).
MC Earth Maps generated and installed a complete world in **11.32 seconds**.

| Mean of four runs per build | Previous Rust | Updated Rust | Reduction |
| --- | ---: | ---: | ---: |
| Full generation | 13.76 s | 11.32 s | 17.8% |
| Script and export | 6.81 s | 4.37 s | 35.8% |
| Engine CPU time | 37.24 s | 22.46 s | 39.7% |
| Peak engine RSS | 4.30 GiB | 4.24 GiB | 1.4% |

The [original Java runs](pnw-326.json) averaged 51.18 seconds overall
and 44.07 seconds in the engine. Relative to those earlier averages, the
new Rust build ran **4.52× as fast overall** and **10.09× as fast in the
engine**. The paired timings in this report cover the two Rust releases.

## How the work changed

WorldPainter propagates skylight, block light and leaf distances together.
After a full sweep, a cell needs another calculation only if its inputs
could have changed. The [column scan](../src/lighting/sweep.rs) tracks
affected heights in each column. A write can affect the block below it
immediately, later columns in the same sweep and earlier columns on the next
sweep. The scan preserves this order and checks every newly entered level
when the vertical bounds grow.

The [regional pass](../src/lighting.rs) resolves adjacent chunks once, fills
opaque ground that cannot emit light or support leaves, and indexes leaf
variants by material ID and distance. The final pass visits the relevant
heights for removing unsupported leaves and adjusting skylight.
[Object fixups](../src/lighting/dirty.rs) use the same scan order and reuse
light values already read from the chunk. When a new skylight section changes
the implicit light in gaps below it, the scan revisits the affected area.

## Propagation counts

One instrumented replay of the recorded inputs per build showed the same
148 regional sweeps and 3,322 local sweeps across 401 cross-region
object placements. Every regional sweep had matching vertical bounds.
Leaf-distance updates matched in count per region and per object.

| Work in propagation sweeps | Previous Rust | Updated Rust | Reduction |
| --- | ---: | ---: | ---: |
| Regional cells visited | 1,589,720,576 | 261,037,734 | 83.6% |
| Regional leaf-distance evaluations | 69,672,769 | 11,880,218 | 82.9% |
| Local cells visited | 72,409,088 | 20,414,507 | 71.8% |
| Local leaf-distance evaluations | 6,924,595 | 2,993,220 | 56.8% |

The builds made 8,713,014 leaf-distance updates each.
Combined leaf-distance evaluations fell by 80.6%.
Because lighting and leaf distances share a loop, the following times cover
both calculations.

| Diagnostic pass | Previous Rust | Updated Rust | Reduction |
| --- | ---: | ---: | ---: |
| Regional initialization | 3.83 s | 2.09 s | 45.5% |
| Regional propagation | 14.22 s | 2.97 s | 79.1% |
| Regional finalization | 0.96 s | 0.11 s | 88.1% |
| Regional total including writing light arrays | 19.44 s | 5.60 s | 71.2% |
| Local propagation | 1.47 s | 0.48 s | 67.1% |
| Local total including setup and finalization | 1.64 s | 0.65 s | 60.3% |

Regional timings sum elapsed work across parallel workers. Local fixups run
sequentially. The diagnostic counts and timers were removed for the release
measurements below.

## Release timings

| Execution order | Full generation | Script and export | Engine CPU time | Peak engine RSS |
| --- | ---: | ---: | ---: | ---: |
| prior-1 | 13.957 s | 6.915 s | 37.91 s | 4.32 GiB |
| updated-1 | 11.355 s | 4.458 s | 22.85 s | 4.25 GiB |
| updated-2 | 11.488 s | 4.422 s | 22.74 s | 4.23 GiB |
| prior-2 | 13.657 s | 6.697 s | 36.70 s | 4.29 GiB |
| prior-3 | 13.848 s | 6.917 s | 37.84 s | 4.29 GiB |
| updated-3 | 11.366 s | 4.324 s | 22.31 s | 4.24 GiB |
| updated-4 | 11.060 s | 4.273 s | 21.95 s | 4.24 GiB |
| prior-4 | 13.593 s | 6.701 s | 36.50 s | 4.29 GiB |

The prior runs used `a847a78` and the updated runs used `cb95618`.
Median engine times were 6.808 and 4.373 seconds respectively.
The baseline is a fresh measurement of the same executable that averaged
7.01 seconds in the previous round. All four pairs are included.

Runs used the same frozen MC Earth Maps source, unmodified combined script,
warm geographic cache, 12 export workers and a new save directory each time.
All 105 TIFFs, seven JSON files and the WorldPainter configuration matched
byte for byte. Each run generated all 12 regions with zero output reuse.

Full generation measures `EarthGenerator.generate`. Engine time comes from
the manifest field `worldpainter_composition_export_seconds`. GNU time
measured CPU time and peak resident memory. These results cover one project
on a shared workstation. See the [measurements and hashes](pnw-326-lighting.json).

## Output checks

All eight saves passed MC Earth Maps validation. Each full-height comparison
covered 12,288 chunks, 1,194,237,952 block states and 18,659,968 biome cells.
Block types and positions, leaf distances, skylight, block light, biome cells
and scheduled fluid updates matched. That includes all 31,058 skylight
arrays and 4,600 block light arrays. Both builds wrote empty heightmap
compounds. The only decoded differences were leaf litter direction, fluid
tick delays and the save timestamp. The [Java controls](pnw-326.md) describe
the two unseeded random choices.

| Compared outputs | Leaf litter direction changes | Fluid delay changes |
| --- | ---: | ---: |
| prior-1 vs updated-1 | 29,183 | 26,802 |
| prior-2 vs updated-2 | 29,272 | 26,904 |
| prior-3 vs updated-3 | 29,226 | 26,816 |
| prior-4 vs updated-4 | 29,135 | 26,803 |
| java-A vs updated-1 | 29,182 | 26,888 |
| java-B vs updated-2 | 29,347 | 26,905 |
| lprof0 vs disk-light | 29,201 | 26,877 |

The Java saves came from the earlier benchmark. The last row compares raw
output from the earlier Rust replay and a four-worker export using temporary
disk staging. The other rows compare installed worlds. Comparisons exclude
file compression, palette order, region timestamps and application logs.
