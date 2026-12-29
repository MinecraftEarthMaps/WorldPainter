"""Check split vs whole-region results using crops of a single prepared capture."""

import argparse
import shutil
import subprocess
from pathlib import Path

import rasterio
from rasterio.windows import Window

from diff import compare_worlds


def check(inputs, root, trees, specs, *, city=False, origin=(-512, -512)):
    binary = Path(__file__).resolve().parents[1] / "target/release/mcem-native"
    with rasterio.open(inputs / "dem_modified.tif") as f:
        width, depth = f.width, f.height
    ox, oz = origin
    if any(v % 512 for v in (ox, oz, width, depth)) or width * depth <= 512**2:
        raise ValueError("Supply multiple complete regions at a region-aligned origin")
    root.mkdir(parents=True)
    split = root / "split/dem_modified/region"
    split.mkdir(parents=True)

    def export(src, dest, x, z):
        subprocess.run(
            [
                binary,
                src,
                dest,
                trees,
                specs,
                str(x),
                str(z),
                *(["--city"] if city else []),
            ],
            check=True,
        )

    export(inputs, root / "whole/dem_modified", ox, oz)
    for z in range(0, depth, 512):
        for x in range(0, width, 512):
            work = root / "window"
            work.mkdir()
            left, top = max(0, x - 128), max(0, z - 128)
            crop = Window(
                left, top, min(width, x + 640) - left, min(depth, z + 640) - top
            )
            for path in inputs.rglob("*.tif"):
                dst = work / path.relative_to(inputs)
                dst.parent.mkdir(parents=True, exist_ok=True)
                with rasterio.open(path) as f:
                    pixels = f.read(1, window=crop)
                with rasterio.open(
                    dst,
                    "w",
                    driver="GTiff",
                    count=1,
                    width=crop.width,
                    height=crop.height,
                    dtype=pixels.dtype,
                ) as f:
                    f.write(pixels, 1)
            for path in inputs.glob("*.json"):
                shutil.copyfile(path, work / path.name)
            export(work, work / "out", ox + left, oz + top)
            name = f"r.{(ox+x)//512}.{(oz+z)//512}.mca"
            (work / "out/region" / name).rename(split / name)
            shutil.rmtree(work)
    diff = compare_worlds(
        root / "whole", root / "split", (ox, oz, ox + width, oz + depth)
    )
    print(diff)
    if diff["states_different"] or diff["biomes_different"]:
        raise SystemExit(1)


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    for name in ("inputs", "root", "trees"):
        cli.add_argument(name, type=Path)
    cli.add_argument("specs")
    cli.add_argument("--city", action="store_true")
    cli.add_argument("--origin", type=int, nargs=2, default=(-512, -512))
    check(**vars(cli.parse_args()))
