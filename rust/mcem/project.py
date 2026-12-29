"""Create and export one Sogndal project with normal MC Earth Maps admission and validation."""

import argparse
import json
from native_backend import NativeBackend, UNDERGROUND
import time
from pathlib import Path

from mc_earth_maps.engine import EarthGenerator
from mc_earth_maps.models import MapBounds, MapProject


def generate(args, backend):
    root = args.root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    if any(
        (root / name).exists()
        for name in ("inputs", "project.json", "projects", "saves")
    ):
        raise FileExistsError("Use a new project directory")
    project = MapProject(name="Sogndal", bounds=MapBounds(61.202, 7.038, 61.254, 7.169))
    project.minecraft.water_level = args.water_level
    project.minecraft.underground = args.underground
    project.minecraft.remove_lava_lakes = not args.lava
    if isinstance(backend, NativeBackend) and args.underground in (
        "ores_dirt",
        "ores_stone",
    ):
        (root / "resource-seed.txt").write_text(f"{backend.resource_seed}\n")
    project.world.resolution_m = args.resolution
    project.world.vertical_exaggeration = 1.5
    project.world.city_details = args.custom
    project.world.waterways = False
    project.world.trees = True
    project.world.climate_snow = True
    project.world.tree_pack = "bundled"
    project.world.biome_mode = "vanilla"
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
        args.cache or root / "cache",
        batch_regions=args.batch_regions,
        offline=args.offline,
        use_worldpainter=False,
    )
    engine.worldpainter = backend
    backend.export_worker_limit = 1
    start = time.perf_counter()
    engine.generate(project, log=print)
    report = {
        "seconds": time.perf_counter() - start,
        "native": isinstance(backend, NativeBackend),
        "timings": backend.last_timings,
    }
    (root / "timings.json").write_text(json.dumps(report, indent=2))


def parser():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--cache", type=Path)
    parser.add_argument("--underground", choices=UNDERGROUND, default="solid_stone")
    parser.add_argument("--lava", action="store_true", help="Allow lava deposits")
    parser.add_argument("--water-level", type=int, default=62)
    parser.add_argument("--resolution", type=int, default=20, help="Metres per block")
    parser.add_argument(
        "--batch-regions",
        type=int,
        default=1,
        help="Regions per side of a generation batch",
    )
    parser.add_argument("--custom", action="store_true")
    parser.add_argument("--offline", action="store_true")
    return parser


if __name__ == "__main__":
    cli = parser()
    cli.add_argument("--resource-seed", type=int)
    args = cli.parse_args()
    generate(args, NativeBackend(args.resource_seed))
