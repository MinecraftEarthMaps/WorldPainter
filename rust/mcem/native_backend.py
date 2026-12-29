"""Bridge MC Earth Maps' geography and content validation to the Rust executable."""

import json
import os
import subprocess
import secrets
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


UNDERGROUND = ("solid_stone", "underilla", "ores_dirt", "ores_stone")


class NativeBackend(WorldPainterBackend):
    """Reuse the installed mask and asset preparation API without Java discovery."""

    def __init__(self, resource_seed=None):
        # Reuse offsets across all batches including their overlapping margins.
        self.resource_seed = (
            secrets.randbits(63) if resource_seed is None else resource_seed
        )
        if not -(1 << 63) <= self.resource_seed < (1 << 63):
            raise ValueError("Resource seed must be a signed 64-bit integer")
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
            any(value % 16 for value in (*heights.shape, shift_x, shift_z))
            or (build_min_y, build_max_y) != (-64, 319)
            or not -62 <= water_level <= 318
            or project.world.biome_mode != "vanilla"
            or project.minecraft.save_worldpainter
            or project.minecraft.underground not in UNDERGROUND
        ):
            raise ValueError(
                "Rust currently requires chunk-aligned vanilla inputs, water level -62..318, Y -64..319, a supported underground mode and no editable .world"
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
        cmd = [
            BINARY,
            work_dir,
            out,
            trees,
            ";".join(specs),
            str(shift_x),
            str(shift_z),
            "--objects",
            self.root / "objects",
            "--water-level",
            str(water_level),
            "--underground",
            project.minecraft.underground,
            "--resource-seed",
            str(self.resource_seed),
        ]
        if not project.minecraft.remove_lava_lakes:
            cmd.append("--lava")
        if not project.world.climate_snow:
            cmd.append("--no-climate")
        if project.world.city_details:
            cmd.append("--city")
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
        bottom, right = shift_z + heights.shape[0], shift_x + heights.shape[1]
        regions = [
            out / "region" / f"r.{rx}.{rz}.mca"
            for rz in range(shift_z // 512, (bottom - 1) // 512 + 1)
            for rx in range(shift_x // 512, (right - 1) // 512 + 1)
        ]
        gate = validate_export(
            regions,
            project.minecraft.version,
            (),
            cancel,
            notice,
            bounds=(shift_x, shift_z, right, bottom),
        )
        if gate.chunks != heights.size // 256:
            raise RuntimeError("Incomplete Rust batch")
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
