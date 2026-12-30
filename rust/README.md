# Rust headless WorldPainter

## Native wpscript

The native executable runs MC Earth Maps' combined WorldPainter script with
its original JavaScript and assets. The [PNW 1:326 comparison](results/pnw-326.md)
covers a complete Minecraft 26.2 export, including global trees, regional
vegetation and forest-floor objects. The latest [launcher and Rust export
measurements](results/pnw-326-launcher.md) cover the thread settings,
Anvil writer and lighting changes. The [lighting and leaf-distance
benchmarks](results/pnw-326-lighting.md) compare the native engine with the
[terrain and post-processing build](results/pnw-326-terrain.md). The earlier
[region storage measurements](results/pnw-326-optimized.md) cover the first
round of lighting optimizations. The [generation time breakdown](results/pnw-326-outside-wpscript.md)
covers preparation and validation outside wpscript, including measurements
with different thread settings and repeated exports.

Script support is limited to registered
classes and methods. Arbitrary Java plugins require a different runtime.

Build the scripting executable from this directory.

```sh
cargo build --release --locked --bin wpscript
```

MC Earth Maps can set `MCEM_GPU_LIGHTING=1` to enable optional OpenCL
propagation of skylight, emitted light and leaf distance. The OpenCL
runtime loads dynamically. A single region can use the device at a time.
Other workers continue on CPU, as do unsupported volumes or failed device
operations. The host uses up to two 96 MiB staging planes plus neighbour
offsets and the GPU uses three such planes plus offsets. Set
`MCEM_EXPORT_PROFILE=1` for per-region timing. Ordinary standalone runs
use the CPU by default.

The scripting host also accepts `dimension.applyOceanMask(map, x, y, level)`.
This consumes a one-channel byte mask in tile-aligned spans. Callers retain
the normal per-column operation when the method returns false, including
tracked edits.

Run the binary directly as `target/release/wpscript SCRIPT.js [arguments ...]`.
Use trusted scripts only. Scripts can read files and replace saved worlds.

### Pointing an unchanged MC Earth Maps checkout at Rust

The Python WorldPainter backend invokes the Java ScriptingTool main class
directly. For a checkout without a bundled Java executable, start the installed
desktop app from this directory with the [POSIX launcher](tools/launch-mcem).

```sh
./tools/launch-mcem
```

The launcher sets a private `JAVA_HOME` and defaults `GDAL_NUM_THREADS` to 4,
`OPENBLAS_NUM_THREADS` to 1 and `OMP_NUM_THREADS` to 1 before Python starts.
It honours existing nonempty thread settings, forwards arguments unchanged
and leaves the calling shell untouched. Set `MCEM_EXECUTABLE` to a different
executable path to launch an existing headless entry point. To keep the
original library defaults, use the adapter alone.

```sh
JAVA_HOME="$PWD/tools/wpscript-home" mc-earth-maps
```

The private `bin/java` entry forwards the command to the native binary. It
accepts the headless ScriptingTool commands used by the backend and review tools. The binary also recognises
that command directly, so a private `bin/java` symlink to the release binary
works even if the backend resolves it before launching.

For a Windows build, place a copy of `wpscript.exe` in a private directory
as `bin\java.exe`. The following PowerShell example restores
the previous setting when the app exits. Run it from this directory after building.

```powershell
$homeDir = Join-Path $PWD 'target\wpscript-home'
New-Item -ItemType Directory -Force (Join-Path $homeDir 'bin') | Out-Null
Copy-Item target\release\wpscript.exe (Join-Path $homeDir 'bin\java.exe')
$previous = $env:JAVA_HOME
try {
    $env:JAVA_HOME = $homeDir
    & mc-earth-maps
} finally {
    $env:JAVA_HOME = $previous
}
```

Keep these entries separate from a real Java installation. MC Earth Maps
checks for its bundled JAR files and prioritises a bundled Java executable
over `JAVA_HOME`. Neither launch method overrides an existing bundled runtime.
The native binary does not execute JARs or load a JVM. It exposes the supplied
classpath as `java.class.path` and uses the backend worker count for the Rust
thread pool and the WorldPainter threads property. When the command omits
the worker count, Rust uses `WP_THREADS` if set, then the default pool size.
Scripts can read supplied `-Dorg.pepsoft.worldpainter.*` properties through
`System.getProperty`. The adapter accepts both `-Xmx384m` and `-Xmx384M`.
The backend's `-Xmx` value
limits each decoded TIFF raster. Total native process memory can exceed that
value when multiple rasters and world tiles are in memory. The launcher
reports raster budget failures as `OutOfMemoryError` and preserves nested
`Caused by` lines for the backend's retry and diagnostic handling.
The script receives the original arguments, working directory and environment.

The backend command selects the WPCore 2.26.1-SNAPSHOT defaults bundled with
MC Earth Maps. The script API and project history use that version and build.
The platform list ends at Minecraft 1.20.5 or later. Exports use the matching
spawn tags and custom build height data pack. Imports use terrain seed 326.
Deferred object placements wait for all regions in the dimension, then run
in ascending region Z and X order. The launch mode itself is process-local.

The bundled exporter keeps tapered ground cover at full thickness along
missing neighboring tiles when paint reaches that edge. Layers with equal
export indices retain the regional exporter map's traversal order. Custom
layer IDs come from a shared, unseeded random generator in WPCore, so
creating a fresh project can change that order even with a fixed terrain seed.

Launchers that support a direct executable override can point straight at
`target/release/wpscript` without the adapter. The backend's
`MCEM_EXPORT_DIRECTORY` variable also selects the bundled behavior, including
when its value is empty. For manual MC Earth Maps calls outside the backend,
set `WP_MCEM_ENGINE=1` on the command. Ordinary WorldPainter scripts use
random import seeds and process pending objects as neighboring regions finish.

The same worker count controls height map imports through `wp.createWorld()`.
For simple themes without chunk layers or a separate initial painting pass,
Rust builds batches of tiles in parallel. It applies fractional bit layer
choices and inserts the tiles in WorldPainter's original order. Other themes
use sequential imports. WorldPainter draws fractional choices from a shared
random stream, so matching the terrain seed alone cannot guarantee identical
snow placement across runs.

Scripts using `Java.type("org.pepsoft.worldpainter.importing.HeightMapImporter")`
can supply a finite height map, a tile factory and a theme to
`importToNewWorld` or `importToDimension`. The latter can skip missing tiles
and raise existing terrain without changing water or Void masks. Both paths
share elevation and edge calculations with `wp.createWorld()`. Existing tile
edits use the script setters for undo and events. The graphical preview
provider is still unavailable.

Both `wp.exportWorld(world)` and the script bindings for `JavaWorldExporter`
and `PlatformManager.getExporter` use the native region writer. A direct
exporter accepts a separate dimension, tile and step selection without
changing the project's saved selection. It returns per-dimension area totals,
elapsed milliseconds and stage or layer timings in nanoseconds. The Java
`Stats.size` field stays at its default zero. The Rust export report tracks
region file bytes separately.

A direct export with a progress receiver takes a snapshot so callbacks can
access the live project. Tile buffers remain shared until edited. The
receiver gets nested `SubProgressReceiver` instances for each region and its
terrain, ceiling, layer, post-processing, block property and object fixup
passes. Region fractions are averaged across the dimension. Empty positions
in the 34 by 34 chunk scan contribute to progress without generating chunks.

Only the script thread runs callbacks. Workers wait for callback completion
and stop on a thrown exception. Exports without a receiver skip the channel
and snapshot. The native writer stages a replacement before moving an existing
world to its backup path. Callback interleaving between concurrent regions
depends on worker scheduling. Runtime cancellation and parity with Java's
callback sequence remain unverified.

The runtime properties `org.pepsoft.worldpainter.enforceBlockRules=false`
and `org.pepsoft.worldpainter.supportSand=false` disable block-rule processing
and leave unsupported sand floating, respectively.

The native bindings for `WorldPainterSupport.finish()` and `ForestFloor.apply()`
read the original TIFF masks in row order. Without listeners or undo tracking,
Rust writes the tiles directly and reports the number of edits, including any
writes before an error. When scripts observe tile changes, inhibit events or
track undo, the bindings use dimension setters so callbacks can affect later
pixels. `ForestFloor.objects()` returns six fresh rock and shrub models.
Water profiles use WorldPainter's layered material constructor rules. A
nonzero profile with no sediment fails because it has only one material row.

QuickJS runs the JavaScript. Rust implements the WorldPainter operations,
project I/O and export. Neither the build nor generation starts a JVM.
The Java utilities in `tools/WorldSchemas.java`, `tools/ScriptCatalog.java` and
`tools/PreviewCatalog.java` refresh embedded serialization descriptors, script
constants and preview palettes during maintenance.

The injected `wp` is a command-line `ScriptingContext`. Scripts can create
additional contexts through `Java.type`. Each context checks for a missing
`go()` independently. Public operation constructors such as `MappingOp`
also accept an explicit context. Source file checks run before decoding,
and script exceptions expose `getMessage()` and `getCause()`.

The static loaders on `Bo2Object`, `Bo3Object`, `Schematic`, `Schem` and
`Structure` select their own decoder. `CustomObjectManager` selects by file
extension. Its file filter supports both file and directory/name calls.
Scripts can also query `DefaultCustomObjectProvider` for supported class
names and extensions or load a file through the provider directly.
For streams, use `load(name, stream)` on `Bo2Object`, `Schematic`
and `Structure`, or `Schem.load(stream, fallbackName)`. Supported inputs
include `FileInputStream`, `ByteArrayInputStream` and buffered wrappers
around those streams. BO3 requires a file to resolve relative NBT paths.
The `Schematic` and `Schem` constructors also accept JNBT compounds.

`Bo2Layer` preserves a direct `Bo2Object`, `Bo3Object`, `Schematic` or
`Structure` provider. A `Bo2ObjectTube` stays a tube even with one member.
Its selector captures the object references and frequencies at construction.
Editing the original list changes the read-only view from `getAllObjects()`,
clones and saved projects. The running picker keeps its original choices
until a new tube is built or the saved project is reloaded. The bundled
`Bo2LayerExporter.addFeatures` clones the provider, rebuilding the selector
from its current members and weights. Incidental placements use the original
selector. Both use the same cumulative weight lookup. Repeated references
to one model keep their individual selection entries and share decoded
blocks during export. A list created with `Arrays.asList(array)` also
reflects replacements made through the original array.
Legacy density and grid defaults are restored when a layer is read.
Later script edits use Java integer arithmetic and the same random draws
for scripted and native object placement.

Scripts can construct `GenericObject` from a name, dimensions and a material
array, optionally passing entities, tile entities and an attribute map.
The material index is `x + width * (y + length * z)`. A null entry skips
placement and an explicit air material participates in placement. The copy
constructor follows WPCore's allocation of `width * length * length` slots.
Copying a model with a masked block at `z >= length` therefore throws.
Use the material-array constructor to specify all three sizes directly.

Scripts can query block definitions with `Material.hasProperty` and read typed
state values with `getProperty`. For example, a block can support waterlogging
without having an explicit waterlogged value. Scripts supplying a
`MinecraftWorld` callback object can call `WPObjectUtils.placeBlock` and
`WPObjectExporter` directly, including room checks and inverted placement.
Ordinary region exports use the Rust renderer and its per-palette block
state cache.

Scripts can also render into a `MinecraftWorldObject` bounded by a
`org.pepsoft.util.Box`. Its `VirtualChunk` views use Minecraft X/Y/Z
coordinates. The object uses WorldPainter X/Y/height coordinates. Unedited
columns share their initial blocks in Rust. As in WPCore, null cells are
unmasked and explicit air cells participate in placement and height queries.
Providers and transformations use the live volume during generation.
The SDK's `org.pepsoft.util.Box` does not implement `Serializable`. Saving
a project that references a live volume raises `NotSerializableException`
through `WorldIO` or a `ScriptException` with that cause through
`wp.saveWorld`. An explicit `GenericObject` copy is independently saveable.

Scripts can wrap loaded or script-created models with WorldPainter's `RotatedObject`,
`MirroredObject` and `SkewedObject`. The wrappers preserve the source object
in saved projects. Material rotation, mirroring and inversion use the native
exporter's orientation rules. As in WorldPainter, skewed objects do not expose
entity or tile entity lists. The wrappers accept models backed by the native
engine, including `GenericObject`.

The native `TileFactoryFactory` implements flat, noise and fancy terrain.
`FancyTheme` can also be selected as the height-map import default.
`FancyPostGenerationTheme` reads slopes from an existing dimension and
installs mountain snow and custom gravel mixtures there. These themes use
the same terrain and vegetation evaluator as native project export.

Scripts can use `CoordinateTransform` and `Translation` with points, rectangles,
height maps, tiles, dimensions and worlds. As in WorldPainter, scaling applies
to dimensions and worlds, while individual tiles support quarter turns and
translations. Dimension scaling currently requires a height map tile factory
with a supported theme. Progress callbacks report completion per dimension.
They cannot interrupt a native transformation partway through a dimension.

`ScalingHelper` accepts a map of tiles and a `HeightMapTileFactory`.
It samples individual coordinates and creates detached tiles, including
fully absent tiles that a full dimension transform discards. Its bulk
method reports progress per tile. `ScaledDimension` uses the source
dimension directly for samples and caches generated tiles on demand.
Both APIs use the same native bicubic interpolation as dimension scaling.
The script helper runs bulk callbacks sequentially.

Scripts can construct `org.pepsoft.worldpainter.exporting.FlatteningDimension`
from multiple dimensions. Each tile caches the source selected per chunk
and continues reading its live values. The final tile supplies fallback
chunks. Earlier read-only chunks take precedence over ordinary paint.
The master export and script view both preserve WPCore's local-coordinate
queries for bit counts, flood counts and edge distances inside a tile.
Queries crossing tile boundaries use world coordinates.

Scripts can construct `World2` and `Dimension` objects and add or remove
dimensions. Both `visitTiles()` and `visitTilesForEditing()` accept filters,
brush bounds and progress callbacks. They snapshot tile coordinates before
calling the visitor. As in Java, `forFilter()` can skip whole tiles, but the
visitor must still apply the filter to individual blocks. Block and chunk
selection masks persist in saved projects.

Scripts can register `Tile.Listener` and `Dimension.Listener` callbacks for
direct cell edits, layer clears, tile additions and removals, and transforms.
Nested tile inhibition delays notifications until the outermost release.
Mapping operations with active tile listeners run in WorldPainter's X-major
order so a callback can affect later cells. Deferred notifications are grouped
by tile. With native filters and no live listeners, Rust can process
greyscale and constant mappings in parallel even when filters read the
destination. Each worker reads current layer and terrain values in X-major order within its
tile. For single-level byte masks, Rust scans contiguous raster rows into
a 2 KiB bitset per active tile and visits only matching cells in that same
order. For multi-level byte masks with a required terrain or biome, Rust
builds the bitset from the destination tile and reads the mask only at
candidate cells. Constant `wp.applyLayer` and `wp.applyTerrain` operations
can use the same selector. The full filter still decides each write, including checks
for inferred biomes and slope. Slope filters read a one-block border of neighbouring elevations
captured before the mapping starts. Colour mappings stay ordered so errors
leave earlier writes in place.

`withFilter()` also accepts script functions and objects implementing
`modifyStrength(x, y, strength)`. A chain containing a script callback runs
in X-major order. Rust samples each mapped input before calling the filter,
including coordinates in gaps between tiles. It looks up the destination
again after the callback, so nested edits are visible to the current write.
The scan keeps its initial bounds. Edits to the source raster from a filter
or tile listener take effect when the next pixel is sampled.

Filters bound to scaled and flattened dimensions read through the view's
accessors. They share the native filter rules and short-circuit in Java order.
For automatic biomes the view selects the tile at the requested coordinates
and, on flattened terrain, the source tile that owns that chunk.

`wp.installCustomTerrain()` uses the world's mixed material slots. A positive
`inSlot(n)` selects slot `n - 1`. Omitting it selects the first free slot.
The world setter updates the change number and fires an indexed property
event when the material changes. As in WorldPainter, script biome lookups,
filters and `Terrain.getMaterial()` use a separate registry populated by
`Terrain.setCustomMaterial()`. Export loads that registry from the selected
world. `Terrain.getColour()` uses the configured colour when one is present.

`Terrain.getAllMaterials()` reports the declared surface and underlying
materials, including WorldPainter's defaults for procedural terrain.
`CustomTerrainHelper` resolves custom slots against the script registry.
Terrain samples distinguish flowing and stationary water and lava.
Scripts can use `MaterialUtils.gatherAllMaterials(world, platform)` for a
material inventory and `MaterialUtils.gatherBlocksWithoutIds(world, platform)`
to find where blocks without legacy IDs are used.

`Terrain.getSurfaceObject()` shares the exporter's Rust selection logic for
plants, snow and fire. `ScriptCatalog.java` collects terrain descriptions and
the original icon PNGs for embedding in the executable. Custom terrain icons
sample the configured mixed material. Scaled icons assume a headless UI scale
of one.

Automatic biome selection uses the caller's integer fallback. For a 4×4
biome cell, WorldPainter resolves each unpainted block with a fallback of
`-1` first, then substitutes the cell default for unresolved IDs before
counting. The first ID to reach eight votes wins, including an 8–8 tie.
Scaled and flattened views use the tile that owns the cell, with the
querying dimension's Nether or End rules. When a script supplies a snapshot
tile directly, the classifier reads its undo buffers only as needed.

World, dimension and overlay settings support JavaBeans property listeners.
World change numbers include attached dimensions and border settings. Scripts
can add and remove overlays, edit their file placement, and observe changes to
the live overlay list. The image buffer is transient, as in WorldPainter.
Theme application reports terrain and layer writes in setter order. Simple
themes skip unchanged cells and apply bit layers last. A tile listener can
inspect or edit a cell before the next setter runs.

`CombinedLayer.apply` batches terrain and layer notifications per tile. With
live listeners, a callback can edit the next tile or the combined layer before
processing continues. The changed-layer set is a read-only view that clears
after dispatch. If a child has no factor, preceding writes remain in place
and the source layer is retained.

Scripts can register an `org.pepsoft.util.undo.UndoManager` with dimensions,
create or arm savepoints, undo and redo edits, and read dimension snapshots.
Frames share unchanged tiles and retain managed attributes. Ordinary dimension
settings and tile additions or removals stay outside the undo history.
A dimension snapshot follows edits until the current undo frame ends.
Call `savePoint()` immediately after `getSnapshot()` to freeze its tile buffers.
As in WPCore, `getTile(Point)` looks up uncached tiles in the live dimension,
`getTileCoords()` stays live and `getTiles()` retains previously cached tiles.
The inherited `getTile(x, y)` reads the snapshot's empty internal tile map.
Snapshot reads track the original tile and each undo buffer separately.
After removal, a previously read buffer stays accessible. An unread buffer
cannot be fetched from a replacement tile at the same coordinates.
For build ranges over 256 blocks, WPCore's `TileSnapshot` leaves its tall
height and water arrays zeroed. The script bindings reproduce this behavior
for snapshot reads. Direct setters track writes
even when values are unchanged. Bulk operations still infer replay events
from differences in buffer contents.

Standalone tiles support `register` and `unregister`. Scripts can also use
`BufferKey`, `addBuffer`, `getBufferForEditing`, `getBuffer`, `removeBuffer`
and `getSnapshot` on the same timeline. The first edit after a savepoint
copies arrays, lists, maps, sets and values with a script-visible `clone`
method. A discarded frame invalidates its script buffer snapshots. JVM
object memory sizing and arbitrary Java plugin classes remain unsupported.

Scripts can use `AttributeKey` on worlds and dimensions. World reads return
a Java-style `Optional`, while dimension reads return the value or default.
The native serializer supports scalar values, points, files, UUIDs, arrays
and common Java collections. Arbitrary plugin classes cannot be exposed to
scripts. Editing other keys preserves their serialized values.

System properties are local to the script. Configuration directory lookup
uses the classifier and home properties. Export uses the WorldPainter
threads property (initially set from `WP_THREADS` when present), then the
configuration's maximum thread count, then automatic selection.

Scripts can create and edit `TunnelLayer` objects, including their ordered
floor and roof decoration lists. The floor update methods operate on an
existing cave or floating floor dimension. They use WorldPainter's separate
per-block `NotPresentBlock` mask and preserve the chunk-level `NotPresent`
flags. The helper follows WPCore's unsupported-operation behavior for the
`SMOOTH` floating bottom shape.

For direct chunk generation, scripts can call either overload of
`WorldPainterChunkFactory.createChunk`, `BorderChunkFactory.create` or
`WallChunk.create`. Each generated chunk comes with area statistics and
stage timings. The terrain factory returns `null` for missing tiles and
chunks marked read-only or not present. The platform determines the
chunk format and whether biome writes use 2D IDs, 3D IDs or names.

`PlatformManager.getInstance().getPostProcessor(platform)` selects the
legacy or modern Java format rules. Its `postProcess` method accepts an
area rectangle or a volume box. The script bridge reads one block ahead and
applies writes immediately. Custom world callbacks can affect subsequent
reads within the same column, including gravity and fire support checks.

Scripts can call `org.pepsoft.worldpainter.exporting.BlockPropertiesCalculator`
directly. Use `firstPass(chunk)` to initialise a generated chunk and obtain
its vertical bounds. For edits, supply a Minecraft-coordinate `Box` to
`setDirtyArea` and call `firstPass()`. Repeat `secondPass()` until it returns
false, then call `finalise()` to finish the original area.

Scripts can wrap a chunk or world in `InvertedChunk` or `InvertedWorld`.
Both constructors take the source, the ceiling offset in blocks and the
platform. The wrappers keep the source build limits and reflect writes
into the source. Closing an inverted world leaves the source open.
Tunnel roof features use the same world wrapper with a zero offset.

`BiomeUtils` exposes the platform biome list, custom names and column or
volume writes. Static biome names, colour sources and pattern masks are
embedded in the executable from `src/bin/wpscript/biome_info.tsv`.
`tools/BiomeCatalog.java` regenerates this file offline from WPCore.
The static schemes only supply metadata and do not generate biome maps.

Scripts can use `org.pepsoft.worldpainter.WorldIO` directly with file,
buffered and byte-array input and output streams. `load` and `save` use
the gzip Java object stream. `saveCompartmentalised` writes a ZIP with
`metadata.json`, separate world and dimension streams and one tile list
per region. The native `wp.getWorld()` loader also accepts this ZIP.
Direct stream saves close the output and bypass filename backup rotation.
Loaded gzip metadata is available through `world.getMetadata()`.
If the metadata map loads but the world is damaged, scripts can inspect
`UnloadableWorldException.getMetadata()` directly or via the cause of
the `ScriptException` thrown by `wp.getWorld().fromFile(...).go()`.
The gzip reader stops after the world object. Custom layer and terrain
readers likewise consume one serialized object per file.

Project saves stream terrain and layer bytes from the tiles. Height, water
and bit-set arrays reuse a conversion buffer for Java byte order. Following
`Tile.prepareForSaving()`, a successful script save drops empty bit sets and
layers containing only their default values, including automatic biome 255.
The cleanup leaves the custom layer palette and undo history intact. Reloading
tiles with matching build limits preserves raw elevation and water buffers.

The preview bindings support detail tiles, ARGB image buffers, bilinear and
bicubic scaling and PNG output. They implement a subset of Java2D. Pixel equivalence with
WorldPainter has not been verified.

Compatibility is incomplete. Only registered `Java.type` classes are available.
The reader migrates original pre-0.2 `World` projects into an editable
MCRegion `World2` with one Surface dimension. Subsequent saves use World2.
Legacy migration and Java reopening still need runtime verification.
Some custom layers lack exporters. The PNW run uses direct export from
memory. It does not exercise reopening editable projects or other presets.

## Standalone heightmap exporter

The rest of this page covers the independent Rust exporter for one Minecraft Java 1.18 terrain profile, a Java reference driver, and a comparison harness. The Rust executable takes a raw heightmap and writes a complete save. It runs without a JVM or a WorldPainter installation.

## Export a world

From this directory with Rust and Python 3 installed, run the following commands.

```sh
cargo test
cargo build --release --locked --bin wp-export
python3 island.py target/island.u8 512
target/release/wp-export target/island.u8 target/example
```

Open the resulting `target/example/Island` save. Use a new destination each time. The exporter refuses to replace an existing Island directory.

The input is a square, headerless grid of unsigned byte heights in block units. X increases first, then Z, from (0,0). The width must be a multiple of 128. Water must be enclosed, with edge elevations of at least 62. The test profile uses seed 42, creative mode, a central spawn, plains biome, bedrock at −64, stone subsurface, three layers of sand through height 64, grass over dirt through 87, stone above, and water to 62. The exporter writes section palettes, packed block states, biomes, skylight, zlib-compressed chunks, region headers and gzip-compressed level.dat. It streams chunks into each region. The whole input raster stays in memory.

The Java test turns off caves, resources, leaf processing, population and the starter chest. Lighting stays enabled. The parity claim covers the two generated fixtures. Neither benchmark exercises arbitrary project files, plugins, scripted masks, ore placement, custom biomes, vegetation, structures, or other Minecraft versions. The exporter does not yet replace the MC Earth Maps production pipeline.

## Verified whole-save benchmark

| Side | Chunks | Java time | Rust time | Speedup | Java peak RSS | Rust peak RSS |
|---|---:|---:|---:|---:|---:|---:|
| 512 | 1,024 | 4.767 s | 0.232 s | 20.5× | 363.2 MiB | 3.09 MiB |
| 1024 | 4,096 | 10.820 s | 0.894 s | 12.1× | 646.0 MiB | 3.83 MiB |

Each figure is the median of four fresh processes on a Ryzen 9 9900X running Linux, pinned to logical CPU 3. The order alternates between runs. The timer includes startup, reading the same raster, generation, compression, writing the save and shutdown. It excludes fixture creation, compilation, verification and game loading. GNU time measures peak resident memory for each process including the JVM. These are cold-process tests with normal OS caching. The 512 run predates the skylight fix, and its output was rechecked after the fix.

Java uses the fork's WPCore sources at 8e3329a, compiled with javac 25.0.1 targeting OpenJDK 17, a 4 GiB maximum heap and one export thread. Rust 1.100.1 uses release defaults and one thread. The specialized Rust writer avoids the general-purpose editor model and skips voxel traversal for buried uniform sections. This measures the two implementations on this profile. It cannot isolate a language effect or predict the speedup for a fully featured world.

For each pair, compare.py checks the complete expected chunk set, coordinates, status, and decoded NBT, including palette order, packed arrays, biomes, light, ticks, block entities and level settings. LastPlayed, region timestamps, compression, compound key order and session locks do not contribute to equality. An initial 1024 run exposed 15 flat chunk tops requiring explicit zero skylight. The corrected runs passed without excluding lighting. Separate copies of both 512 saves loaded, passed spawn surface and biome checks, saved and shut down on a local Minecraft 26.4.1 server. That smoke test includes a game upgrade from the 1.18 format.

## Repeat the benchmark

Use Linux with Bash, GNU time, curl, Python 3.12, Rust, Java 17 and a JDK compiler. Point WP_LIB at the MC Earth Maps WorldPainter lib directory if it is outside the default sibling location. The test compiles WPCore from this checkout and excludes the bundled WPCore jar. It downloads three checksum-pinned build dependencies from Maven Central. Set JAVAC if the compiler is outside PATH.

```sh
python3 -m venv target/venv
target/venv/bin/pip install nbtlib==2.0.4 numpy
export PYTHON=target/venv/bin/python
taskset -c 3 ./worlds.sh 512 --runs 4
taskset -c 3 ./worlds.sh 1024 --runs 4
```

Choose an available CPU index on your host. Each invocation prints a new target/worlds-* directory with the raster, individual saves, time files and results.json. Generated saves stay out of Git. See [512 measurements](results/world-512.json) and [1024 measurements](results/world-1024.json).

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

## Repeat the slope benchmark

Use Bash, Python 3, Rust 1.88+, Java 17 and javac supporting --release 17. The script fetches a checksum-pinned annotations jar from Maven Central. Set WP_SRC to the checkout root and WP_LIB to the directory containing the bundled WorldPainter jars if the sibling defaults differ. Set JAVAC if the compiler is outside PATH.

```sh
cargo test
taskset -c 3 ./run.sh
# Optional cached elevation example, requires Pillow
taskset -c 3 ./run.sh ../../.local-test/continuous/fresh/cache/terrarium
```

Omit taskset to run without pinning. Results go to target/. The default fixture includes ramps, fractional heights, cliffs and terrace changes. The second uses zoom 15 Terrarium tiles x=17029–17032 and y=9350–9353, scaled at 10 metres per block above level 62, quantized to 1/256 and bounded to [-64,319]. This is an experimental transform. The cache stays local.

## Historical migration proposal

The proposal below predates native scripting. The current target is a JVM-free
replacement for `wpscript` that accepts unchanged scripts. The proposed Java
fallback and script translation are outside that scope.

The fork has 721 main Java files and 155,142 lines including comments. WPCore accounts for 464 files, WPGUI for 243 and WPDynmapPreviewer for 14. Treat desktop replacement as its own project. MC Earth Maps already launches ScriptingTool as a subprocess in worldpainter_backend.py, giving a practical way to switch engines per job.

1. **Measure one complete job first.** Freeze the seed, input rasters, masks, object packs, script order, Java heap and worker count. Run a small coastal selection and a larger mountainous selection with trees enabled and disabled. Record cold wall time, peak process-tree RSS, CPU time and bytes written. Profile Java with JFR and time import, each script stage, object placement and export separately. If slope takes 5% of wall time, eliminating it entirely saves at most 5%.
2. **Port the slope-dependent part of stage five.** Add a Rust CLI accepting a versioned manifest and binary raster paths. Start with the vanilla worldpainter_p5.js masks. Compute slopes once per unchanged height field, apply thresholds in original order, and preserve terrain predicates. Include conversion and return costs. Compare against both existing scripts and a batched Java implementation. Use 128 × 128 tile buffers with a one-cell halo, explicit missing-neighbor rules and dirty-neighbor invalidation. Keep Java fallback until layer arrays agree exactly.
3. **Replace the compositor incrementally.** Model raw heights, water, terrain IDs, bit/nibble/byte layers and biome defaults. Translate known scripts into ordered operations. Preserve coordinate rounding, negative tile coordinates, random number sequences and object placement order. Check intermediate snapshots after each stage. Run independent regions in parallel only after testing writes across borders and identical results across thread counts.
4. **Build a complete export path for one Minecraft version.** Use WorldPainterChunkFactory, FirstPassLayerExporter, SecondPassLayerExporter, Fixup, BlockPropertiesCalculator and JavaWorldExporter as the behavior reference. Validate decoded region contents including palettes, block states, biomes, entities, light and heightmaps. Ignore compression and timestamps only where semantically irrelevant. Test load and traversal in the target game. Expand platform coverage after this passes.
5. **Address desktop compatibility separately.** WorldIO writes Java object streams. Use a Java import/export bridge with round-trip fixtures for legacy .world projects. Inventory plugin APIs and custom scripts before replacing the JVM. Tackle brushes, undo, selection, rendering, preview and packaging against recorded editing sessions. The upstream build guide also lists commercial JIDE dependencies for the current GUI.

Proceed to broader replacement only if full jobs show a meaningful time or memory advantage over batched Java with equivalent output. Preserve Java as an oracle for every supported version.

The Rust calculation adapts WorldPainter Dimension.doGetSlope and Tile.doGetSlope. See [LICENSE](../LICENSE) and the [upstream source](https://github.com/MinecraftEarthMaps/WorldPainter/tree/8e3329aa7e7014dcda08f7ad25b8cb8fa97b4d2b/WorldPainter/WPCore/src/main/java/org/pepsoft/worldpainter).
