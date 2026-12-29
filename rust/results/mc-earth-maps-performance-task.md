# Task for the MC Earth Maps agent

Reduce end-to-end generation time in MC Earth Maps while preserving the
world produced by the existing combined script and Rust WorldPainter.
Work in the MC Earth Maps repository only. Keep the existing script,
WorldPainter source, packaged assets and user projects intact. Preserve
unrelated local changes. Keep commits local and do not push.

## Establish the baseline

1. Inspect current local work before editing. This workspace already showed
   changes around `validation_workers`, dense batches, `MCEM_SHORT_GRASS`
   and a version-specific Java overlay. Determine what is active in the
   installed job worker and what remains unfinished. Avoid duplicating it.
2. Use the local WorldPainter checkout on `rust/headless-engine` at
   `5512b81` for the measured engine. The remote checkpoint `e97999c`
   predates the launcher and optimizations. The local binary hash is in the
   [run data](pnw-326-launcher.json). Keep this binary fixed for comparisons.
   A separate uncommitted Rust grass-name experiment was excluded.
3. From `WorldPainter/rust`, run `./tools/launch-mcem` for the desktop.
   The installed CLI on this host can be invoked with the following command.

   ```sh
   MCEM_EXECUTABLE="$HOME/.local/share/mcem-desktop/venv/bin/mcem" ./tools/launch-mcem --help
   ```

   Confirm the actual worker inherits the private `JAVA_HOME` and uses native
   wpscript. Bundled Java can take priority. Record the effective GDAL,
   OpenBLAS and OpenMP thread counts. The launcher defaults to 4, 1 and 1.
4. Use the [project settings](pnw-326.json) under `settings`, with fresh
   output directories. The local fixture is `rust/target/pnw-326/PNW-326.json`
   in the WorldPainter checkout. Use the PNW at 1:326 from
   (49.12965620184727, −124.59301675142866) to
   (46.643735604876724, −120.93292103809684), Minecraft 26.2, global
   trees, solid stone, 2,048 × 1,536 blocks and 12 regions. Reuse prepared
   geography in stream mode. Generate every output region afresh.

The [four-pair benchmark](pnw-326-launcher.md) averaged 10.52 seconds
overall, including 3.93 seconds in Rust and 6.59 seconds in MC Earth Maps.
Its frozen MC Earth Maps snapshot predates the in-progress changes. Measure
the current application before attributing a speedup to any new edit.

## Work in priority order

1. **Validation and rewriting.** Start in `worldpainter_backend.py`,
   `validation_workers.py` and `content_export.py`. Compare automatic,
   3, 6 and 8 workers on this dense batch. Retain limits for available RAM,
   CPUs, concurrent jobs and sparse batches. The [isolated validator
   measurements](pnw-326-outside-wpscript.md) were 1.82, 1.12 and 1.03
   seconds at 3, 6 and 8 workers. Measure the actual end-to-end effect.
   The frozen version rewrote 8,818 chunks in 11 regions solely for
   `minecraft:grass` → `minecraft:short_grass`. Check whether current
   version handling avoids this work. Keep the full validator, correct older
   version names, mod namespace checks and fallback for unknown engines.
   Never infer support for an override from a shared Anvil platform ID.
2. **Surface masks and terrain preview.** Profile `_prepare_inputs`,
   `finishing_maps`, `_make_preview` and `_sample_scale_window`.
   The updated runs spent 1.32 seconds on masks and 1.13 on preview.
   Identify identical repeated sampling or conversions. Reuse results only
   when source data, bounds, scale, sampling parameters and relevant project
   settings match. Preserve automatic height fitting and interpolation.
3. **Tree inputs.** Trace `read_schematic`, `crown_area` and
   `_asset_root_footprint`. A profiled run read schematics 294 times.
   Check for duplicate decoding across crown and root calculations. Bound
   caches by memory and invalidate by asset content and placement parameters.
   Keep object order, random draws and placement rules unchanged.

## Completion criteria

Report at least four alternating before/after pairs with means, individual
times, peak memory, worker counts and stage timings. Separate fresh processes
from repeat exports. Track time from `EarthGenerator.generate` through save
installation. Keep cache creation and comparisons outside the timer.

Verify all 12,288 chunks and compare the script inputs and decoded saves
with the current baseline. Investigate every new difference in block states,
biomes, lighting, heights, entities, tick positions or metadata. Document
existing unseeded leaf-litter directions, fluid delays and timestamps
separately. Check cancellation, resume, low-memory fallback and the regular
desktop job path. Report what improved, what remained unchanged and any
regression. Do not add isolated timing gains together.
