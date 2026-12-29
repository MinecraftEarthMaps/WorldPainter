"""Create and export one Sogndal project with normal MC Earth Maps admission and validation."""

import argparse
import json
import os
import shutil
import time
from pathlib import Path

from mc_earth_maps.engine import EarthGenerator
from mc_earth_maps.models import MapBounds, MapProject


def generate(args):
    root = args.root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    if any(
        (root / name).exists()
        for name in ("inputs", "project.json", "projects", "saves")
    ):
        raise FileExistsError("Use a new project directory")
    project = MapProject(name="Sogndal", bounds=MapBounds(61.202, 7.038, 61.254, 7.169))
    project.world.resolution_m = 20
    project.world.vertical_exaggeration = 1.5
    project.world.city_details = args.custom
    project.world.waterways = False
    project.world.trees = True
    project.world.climate_snow = True
    project.world.tree_pack = "bundled"
    project.world.biome_mode = args.mode
    if args.custom:
        project.world.tree_pack = "flnb"
        project.world.avoid_steep_slope_trees = True
        project.world.surface_biome_profile = "expanded"
        project.world.forest_floor = "natural"
    project.output.project_folder = str(root / "projects")
    project.output.minecraft_folder = str(root / "saves")
    project.output.keep_datasets = True
    (root / "project.json").write_text(json.dumps(project.to_dict(), indent=2))
    engine = EarthGenerator(
        args.cache or root / "cache", batch_regions=1, offline=args.offline
    )
    backend = engine.worldpainter
    backend.export_worker_limit = 1
    if args.native:
        os.environ["MCEM_JAVA"] = str(backend.java)
        backend.java = Path(__file__).resolve().with_name("native-java")
    original = backend._run

    def capture(arguments, **kwargs):
        folder = root / "inputs"
        if not folder.exists():
            shutil.copytree(arguments[1], folder)
            (root / "recipe.json").write_text(
                json.dumps(
                    {
                        "args": arguments,
                        "env": kwargs["extra_env"],
                        "cwd": str(kwargs["cwd"]),
                    },
                    indent=2,
                )
            )
        return original(arguments, **kwargs)

    backend._run = capture
    start = time.perf_counter()
    engine.generate(project, log=print)
    report = {
        "seconds": time.perf_counter() - start,
        "native": args.native,
        "timings": backend.last_timings,
    }
    (root / "timings.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument(
        "--mode", choices=("vanilla", "terralith", "biomesoplenty"), default="vanilla"
    )
    parser.add_argument("--custom", action="store_true")
    parser.add_argument("--native", action="store_true")
    parser.add_argument("--offline", action="store_true")
    generate(parser.parse_args())
