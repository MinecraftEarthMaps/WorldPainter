# Where the PNW generation time goes outside wpscript

On the [1:326 lighting benchmark](pnw-326-lighting.md), MC Earth Maps spent
**6.95 of 11.32 seconds (61.4%)** outside the script and export stage.
The four runs used the same prepared geographic data and a fresh destination
each time. The Rust engine accounted for 4.37 seconds. The study kept
MC Earth Maps, its scripts, the project settings and the Rust binary unchanged.

| Stage | Mean elapsed | Share outside wpscript |
| --- | ---: | ---: |
| Minecraft compatibility validation and rewriting | 2.000 s | 28.8% |
| Surface masks and TIFF preparation | 1.416 s | 20.4% |
| Terrain preview and automatic height fitting | 1.173 s | 16.9% |
| Tree placement inputs and root clearance | 1.072 s | 15.4% |
| Assets, project and output setup | 0.609 s | 8.8% |
| Batch planning, terrain conversion and geographic masks | 0.487 s | 7.0% |
| Terrain profile and river overlay | 0.147 s | 2.1% |
| Remaining orchestration and save installation | 0.045 s | 0.6% |

The four largest stages account for 81.5% of the time outside wpscript.
MC Earth Maps prepares the preview, masks and tree inputs before launching
the engine and validates the regions after it exits.

The first, second and fourth rows use the MC Earth Maps manifest timers.
The other major intervals use the original elapsed log markers for overview
sampling, terrain auto-fit, writing regions and starting the batch.
The last row is the remaining time. The engine interval includes the
benchmark launcher's input capture. All times start at `EarthGenerator.generate`.
Application startup and initial dataset preparation are outside that interval.

## What can be improved with the application unchanged

**Repeated exports.** For a headless caller, keeping the Python process alive
lets the application's own caches reuse tree crown and footprint calculations.
In six first-to-second generation pairs, setup and tree inputs together saved
0.60 seconds on average. Time outside the engine fell from 6.57 to 6.00
seconds. Full generation fell from 10.94 to 10.51 seconds as the engine
averaged 0.14 seconds longer on the second run. Each export created a new
generator, ran the ordinary access and validation checks, and wrote all 12
regions again. This benefit
depends on using the same assets in one process. Separate desktop jobs may
launch fresh processes.

**Worker startup.** In the original benchmark, module-level imports made
spawned validators import the full generator. Moving those imports inside
the external benchmark's generation function reduced observed validation
time from 2.00 to 1.79 seconds. This concerns the measurement
launcher. The desktop app already has a lightweight worker entry point,
so these measurements provide no evidence of an additional desktop saving.

**Thread settings.** The paired settings experiment used the same original
launcher and set `GDAL_NUM_THREADS=4`, `OPENBLAS_NUM_THREADS=1` and
`OMP_NUM_THREADS=1` for the process running MC Earth Maps and its children.
Full generation was 0.16–0.20 seconds faster in the three pairs, averaging
0.17 seconds (1.5%). Time outside the engine accounted for 0.16 seconds
of that difference. For one-off exports, these are the settings worth
trying per launch. From the Rust directory on Linux, with the private
[wpscript launcher](../README.md#pointing-an-unchanged-mc-earth-maps-checkout-at-rust)
and the desktop command on the path, use

```sh
GDAL_NUM_THREADS=4 OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 \
  JAVA_HOME="$PWD/tools/wpscript-home" mc-earth-maps
```

These variables must be set before starting Python. A wpscript launcher
starts too late to change the parent process. The experiment measures the
three settings together on one machine.

| Configuration | End to end | Engine | Outside | Validation |
| --- | ---: | ---: | ---: | ---: |
| Original launcher, control | 11.107 s | 4.267 s | 6.840 s | 1.982 s |
| Original launcher, thread settings | 10.936 s | 4.259 s | 6.677 s | 1.908 s |
| Lightweight launcher, first export | 10.977 s | 4.358 s | 6.619 s | 1.794 s |
| Lightweight launcher, second export | 10.718 s | 4.570 s | 6.148 s | 1.807 s |
| Lightweight launcher with thread settings, first | 10.900 s | 4.387 s | 6.513 s | 1.715 s |
| Lightweight launcher with thread settings, second | 10.304 s | 4.445 s | 5.858 s | 1.729 s |

Each row averages three headless runs. The control and settings pairs alternated
order. The other four rows are grouped by process and export order.
Background load varied, so the separate experiments should not be added
together as a predicted speedup.

## Where the larger opportunities are limited

**Compatibility checks.** The original validator replaced only
`minecraft:grass` with `minecraft:short_grass` for Minecraft 26.2. Comparing
raw and validated records showed 11,630 changed palette entries across
8,818 of 12,288 chunks. The validator rewrote 11 of 12 region files. Every
changed decompressed chunk matched after this name replacement alone.
A single-worker profile on two regions showed the validator spending most
of its time walking the chunk data and recompressing changed records.

For each worker count I timed the unmodified `validate_export` function
three times on separate copies of the same raw regions. Copies and hashing
were outside the timer. All 12 region files matched byte for byte across
worker counts after validation.

| Validation workers | Mean validation time |
| ---: | ---: |
| 3 | 1.821 s |
| 4 | 1.497 s |
| 6 | 1.120 s |
| 8 | 1.026 s |

The normal exporter chooses three workers for this 12-region batch. Its
automatic rule targets four regions per worker and caps the total at eight.
The backend exposes no worker override for this stage. The table measures
isolated validator calls with a lightweight parent launcher. Increasing Rust
export threads cannot select the eight-worker result.

Rechecking already converted regions with three workers took
1.050 seconds on average. The 0.77-second gap estimates
the cost associated with rewriting these chunks in the isolated experiment.
Writing the final grass name in Rust would make its raw output differ from
Java's. The unchanged script command also supplies a shared Anvil platform
ID for multiple target versions. The Rust output and all validation checks
were left intact.

**Preparation.** The prepared batch was already a cache hit in every run.
The manifest's load timer averaged 1.0 ms in the four reference runs.
That timer excludes lookup and verification. The normal generation path
still samples the overview to set terrain heights. In a separate Python
profile, 20 calls to `_sample_scale_window` accounted for 1.08 of the
1.21 seconds in the preview. Surface finishing took 0.72 of the 1.38 seconds
preparing mask inputs. The tree calculations read schematics 294 times
for crowns and root footprints. Profiling adds overhead, so the table above
uses unprofiled runs. Mask writing already used the four-writer limit. The
project fits in one batch, leaving no next batch to overlap with export.

## Checks and measurements

All 26 complete generations used 12 export workers, full content validation
and zero reused output regions. All 105 TIFFs, seven JSON inputs and the configuration
matched the original input manifest. Five full-height save comparisons,
covering both launcher variants, process reuse and the thread settings,
found only the known leaf litter directions, fluid delays and save timestamps.
The [measurements](pnw-326-outside-wpscript.json) include individual runs,
paired process groups, input hashes and isolated validation timings.
