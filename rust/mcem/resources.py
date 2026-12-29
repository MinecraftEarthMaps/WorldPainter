"""Correctness-only replay of the random fields in a WorldPainter ore export."""

import argparse
import json
import shutil
from pathlib import Path

import rasterio

from diff import compare_metadata, compare_worlds
from run import export

# Observe per-material seeds after all settings (including lava policy) are applied.
# Long.toString prevents rounding through a JavaScript floating-point number.
PROBE = """
var __ores = world.getDimension(0).getLayerSettings(
    Java.type('org.pepsoft.worldpainter.layers.Resources').INSTANCE);
print('RESOURCE_LEVEL ' + __ores.getMinimumLevel());
var __materials = __ores.getMaterials().iterator();
while (__materials.hasNext()) {
    var __material = __materials.next();
    print('RESOURCE_OFFSET ' + __material.name + ' ' +
        Java.type('java.lang.Long').toString(__ores.getSeedOffset(__material)));
}
"""


def check(source, root, lava):
    recipe = json.loads((source / "recipe.json").read_text())
    args = recipe["args"]
    root.mkdir(parents=True)
    inputs = root / "inputs"
    shutil.copytree(source / "inputs", inputs)
    config = Path(args[13]).parent / "configs/config_populate_nocaves_withores"
    shutil.copyfile(config, inputs / "worldpainter.config")
    script = Path(args[0]).read_text()
    marker = "var __directExport ="
    if script.count(marker) != 1:
        raise ValueError("Unrecognized WorldPainter script")
    instrumented = root / "read-resources.js"
    instrumented.write_text(script.replace(marker, PROBE + marker))
    args[0] = str(instrumented)
    recipe["env"]["MCEM_REMOVE_LAVA"] = "0" if lava else "1"
    recipe["underground"] = "ores_stone"
    (root / "recipe.json").write_text(json.dumps(recipe))
    java, native = root / "java", root / "rust"
    export(root, java, False, measure=False)
    offsets = {}
    lines = (java / "export.log").read_text().splitlines()
    if "RESOURCE_LEVEL 8" not in lines:
        raise ValueError("Unexpected resource intensity")
    for line in lines:
        if line.startswith("RESOURCE_OFFSET "):
            _, name, offset = line.split()
            offsets[name.removeprefix("minecraft:")] = int(offset)
    recipe["resource_offsets"] = "offsets.json"
    (root / "offsets.json").write_text(json.dumps(offsets, indent=2))
    (root / "recipe.json").write_text(json.dumps(recipe))
    export(root, native, True, measure=False)
    x, z = int(args[2]), int(args[3])
    with rasterio.open(inputs / "dem_modified.tif") as dem:
        bounds = x, z, x + dem.width, z + dem.height
    results = compare_worlds(java, native, bounds)
    results.update(compare_metadata(java, native))
    print(results, flush=True)
    if any(v for k, v in results.items() if k.endswith("_different")):
        raise SystemExit(1)


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("source", type=Path)
    cli.add_argument("root", type=Path)
    cli.add_argument("--lava", action="store_true")
    opts = cli.parse_args()
    check(opts.source.resolve(), opts.root.resolve(), opts.lava)
