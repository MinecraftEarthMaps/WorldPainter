"""Prepare a fresh real-world project. Run with the MC Earth Maps Python environment."""
import json
from pathlib import Path
import shutil
import sys
from mc_earth_maps.engine import EarthGenerator
from mc_earth_maps.models import MapBounds, MapProject

root = Path(sys.argv[1]).resolve()
root.mkdir(parents=True, exist_ok=True)
project = MapProject(name="Sogndal", bounds=MapBounds(61.202, 7.038, 61.254, 7.169))
project.world.resolution_m = 20
project.world.vertical_exaggeration = 1.5
project.world.city_details = False
project.world.waterways = False
project.world.trees = True
project.world.climate_snow = True
project.world.tree_pack = "bundled"
if "--custom" in sys.argv:
    project.world.tree_pack = "flnb"
    project.world.avoid_steep_slope_trees = True
    project.world.surface_biome_profile = "expanded"
    project.world.forest_floor = "natural"
    project.world.city_details = True
project.output.project_folder = str(root / "projects")
project.output.minecraft_folder = str(root / "saves")
project.output.keep_datasets = True
(root / "project.json").write_text(json.dumps(project.to_dict(), indent=2))
engine = EarthGenerator(root.parent / "earth" / "cache", batch_regions=1)
backend = engine.worldpainter
original = backend._run

def capture(arguments, **kwargs):
    folder = root / "inputs"
    shutil.copytree(arguments[1], folder)
    (root / "recipe.json").write_text(json.dumps(dict(args=arguments, env=kwargs["extra_env"],
        cwd=str(kwargs["cwd"])), indent=2))
    return original(arguments, **kwargs)

backend._run = capture
if __name__ == "__main__":
    engine.generate(project, log=print)
