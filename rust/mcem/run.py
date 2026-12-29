"""Replay the production compositor and export from an isolated project capture."""

import argparse
import json
import os
import subprocess
import time
from pathlib import Path

here = Path(__file__).resolve().parent.parent


def export(root, dest, native, *, measure=True):
    recipe = json.loads((root / "recipe.json").read_text())
    args = recipe["args"]
    args[1] = str(root / "inputs")
    wp = Path(args[13]).parent
    jars = sorted((wp / "lib").glob("*.jar"))
    if not native and not jars:
        raise FileNotFoundError(wp)
    dest.mkdir(parents=True)
    env = dict(os.environ, **recipe["env"])
    env.update(
        WP_CONFIG_FILE=str(root / "inputs/worldpainter.config"),
        MCEM_EXPORT_DIRECTORY=str(dest),
    )
    cmd = [
        "java",
        "-Xmx4G",
        "-XX:ActiveProcessorCount=1",
        "-Djava.awt.headless=true",
        "-Dorg.pepsoft.worldpainter.threads=1",
        f"-Duser.home={dest}/home",
        "-cp",
        os.pathsep.join(map(str, jars)),
        "org.pepsoft.worldpainter.tools.ScriptingTool",
        *args,
    ]
    if native:
        cmd = [
            here / "target/release/mcem-native",
            args[1],
            dest / "dem_modified",
            args[33],
            args[34],
            args[2],
            args[3],
            "--water-level",
            args[9],
            "--underground",
            recipe.get("underground", "solid_stone"),
        ]
        if env.get("MCEM_REMOVE_LAVA") != "1":
            cmd.append("--lava")
        if recipe.get("resource_offsets"):
            cmd.extend(["--resource-offsets", root / recipe["resource_offsets"]])
        if args[21] == "0":
            cmd.append("--no-climate")
        if args[22] == "1":
            cmd.append("--city")
    if measure:
        cmd = ["/usr/bin/time", "-f", "%M", "-o", str(dest / "rss"), *cmd]
    with (dest / "export.log").open("w") as log:
        if measure:
            start = time.perf_counter()
        subprocess.run(
            cmd,
            cwd=here if native else recipe["cwd"],
            env=env,
            stdout=log,
            stderr=subprocess.STDOUT,
            check=True,
        )
        if measure:
            seconds = time.perf_counter() - start
    if not list(dest.rglob("r.*.mca")):
        raise ValueError("No region files")
    if measure:
        print(dest, seconds, flush=True)
        return seconds


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("capture", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("--native", action="store_true")
    options = parser.parse_args()
    export(options.capture.resolve(), options.dest.resolve(), options.native)
