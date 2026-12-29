"""Bridge MC Earth Maps' geography and content validation to the Rust executable."""

import json
import os
import subprocess
from pathlib import Path

from mc_earth_maps.compatibility import catalogue_digest, validate_asset
from mc_earth_maps.content_export import validate_export
from mc_earth_maps.generation_control import active_time
from mc_earth_maps.lava_policy import protect_worldpainter_export
from mc_earth_maps.prepared_data import checkpoint
from mc_earth_maps.worldpainter_backend import (
    WorldPainterBackend,
    WorldPainterStatus,
    resource_root,
)

BINARY = (
    Path(
        os.environ.get(
            "CARGO_TARGET_DIR", Path(__file__).resolve().parents[1] / "target"
        )
    ).resolve()
    / "release/mcem-native"
)


class NativeBackend(WorldPainterBackend):
    """Reuse the installed mask and asset preparation API without Java discovery."""

    def __init__(self):
        self.root = resource_root().resolve()
        self.regional_props = None

    def inspect(self):
        return WorldPainterStatus(BINARY.is_file(), None, f"Rust exporter at {BINARY}")

    def export_tile(
        self,
        work_dir,
        project,
        heights,
        elevation,
        slope,
        biomes,
        masks,
        *,
        shift_x,
        shift_z,
        water_level,
        build_min_y,
        build_max_y,
        cancel=None,
        notice=None,
    ):
        if (
            heights.shape != (512, 512)
            or (shift_x, shift_z, water_level, build_min_y, build_max_y)
            != (0, 0, 62, -64, 319)
            or project.world.biome_mode != "vanilla"
            or project.minecraft.save_worldpainter
            or project.minecraft.underground != "solid_stone"
        ):
            raise ValueError(
                "Rust currently requires one vanilla region at origin, sea 62, Y -64..319, solid underground and no editable .world"
            )
        start = active_time(cancel)
        self.last_timings = {}
        work_dir.mkdir(parents=True, exist_ok=True)
        self._prepare_inputs(
            work_dir,
            project,
            heights,
            elevation,
            slope,
            biomes,
            masks,
            build_min_y,
            build_max_y,
            cancel,
            shift_x=shift_x,
            shift_z=shift_z,
        )
        self.shift_x, self.shift_z = shift_x, shift_z
        custom = self._custom_tree_inputs(
            work_dir, project, biomes, slope, masks, elevation=elevation
        )
        trees = self.root.parent / "worldpainter_objects/vanilla_trees"
        specs = (
            [
                s
                for s in self._builtin_tree_specs(biomes, "vanilla")
                if int(s.split("|")[0]) not in custom
            ]
            if project.world.trees
            else []
        )
        for spec in specs:
            for path in (trees / spec.split("|")[1]).iterdir():
                if path.suffix.lower() in (".nbt", ".schem"):
                    validate_asset(path, project.minecraft.version, ())
        out = work_dir / "minecraft-export/dem_modified"
        out.mkdir(parents=True)
        cmd = [BINARY, work_dir, out, trees, ";".join(specs)]
        before = active_time(cancel)
        if notice:
            notice("Composing and exporting terrain in Rust")
        with subprocess.Popen(cmd) as proc:
            try:
                while proc.poll() is None:
                    checkpoint(cancel)
                    try:
                        proc.wait(timeout=0.1)
                    except subprocess.TimeoutExpired:
                        pass
            finally:
                if proc.poll() is None:
                    proc.kill()
            if proc.returncode:
                raise subprocess.CalledProcessError(proc.returncode, cmd)
        end = active_time(cancel)
        if getattr(self, "after_native_export", None):
            self.after_native_export()
        regions = [out / "region/r.0.0.mca"]
        gate = validate_export(
            regions,
            project.minecraft.version,
            (),
            cancel,
            notice,
            bounds=(0, 0, 512, 512),
        )
        if gate.chunks != 1024:
            raise RuntimeError("Incomplete Rust region")
        (work_dir / "content-compatibility.json").write_text(
            json.dumps(
                dict(
                    target=project.minecraft.version,
                    catalogue_sha256=catalogue_digest(),
                    chunks_checked=gate.chunks,
                    replacements=gate.changes,
                )
            )
        )
        if project.minecraft.remove_lava_lakes:
            protect_worldpainter_export(out, project.minecraft.version)
        self.last_timings.update(
            mask_and_tree_inputs_seconds=before - start,
            worldpainter_composition_export_seconds=end - before,
            worldpainter_seconds=active_time(cancel) - before,
            heap_mb=0,
            export_workers=1,
        )
        return work_dir / "output6.world", regions
