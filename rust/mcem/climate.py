"""Exercise vanilla biome masks on a copy of a 20 m bundled Sogndal capture."""

import argparse
import json
import shutil
from pathlib import Path

import numpy as np
import rasterio

from diff import compare_metadata, compare_worlds
from run import export


def paint(source, root):
    recipe = json.loads((source / "recipe.json").read_text())
    root.mkdir(parents=True)
    dest = root / "inputs"
    shutil.copytree(source / "inputs", dest)
    with rasterio.open(dest / "dem_modified.tif") as dem:
        if (
            dem.shape != (512, 512)
            or recipe["args"][2:4] != ["0", "0"]
            or recipe["args"][22] != "0"
        ):
            raise ValueError("Use a 20 m bundled Sogndal reference capture")
    z, x = np.indices(dem.shape)
    # One chunk per biome, with a snow line bisecting each strip.
    for i, path in enumerate(sorted((dest / "biomes").glob("*_biome.tif"))):
        with rasterio.open(path, "r+") as f:
            f.write(((x // 16 == i) & (z < 256)).astype(f.dtypes[0]), 1)
    for name, values in dict(
        base_ocean_mask=z >= 256,
        snow_height=z < 128,
        coral_reefs=x < 64,
        seaice_extent=x < 128,
        sea_temperature_classes=x // 128,
        deep_ocean_mask=z >= 384,
    ).items():
        with rasterio.open(dest / (name + ".tif"), "r+") as f:
            f.write(values.astype(f.dtypes[0]), 1)
    (dest / "empty_biome_masks.json").write_text("[]")
    recipe["args"][32] = "0"
    recipe["args"][34] = ""
    return recipe


def check(source, root):
    recipe = paint(source, root)
    for climate in ("1", "0"):
        recipe["args"][21] = climate
        (root / "recipe.json").write_text(json.dumps(recipe))
        java, native = (root / climate / name for name in ("java", "rust"))
        export(root, java, False, measure=False)
        export(root, native, True, measure=False)
        results = compare_worlds(java, native)
        results.update(compare_metadata(java, native))
        print(climate, results, flush=True)
        if any(v for k, v in results.items() if k.endswith("_different")):
            raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    check(args.source.resolve(), args.root.resolve())
