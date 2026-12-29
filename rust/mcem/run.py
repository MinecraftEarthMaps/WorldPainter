"""Replay the production compositor and export from an isolated project capture."""

import argparse
import json
import os
import subprocess
import time
from pathlib import Path

here = Path(__file__).resolve().parent.parent


def export(root, dest, native):
    recipe = json.loads((root / "recipe.json").read_text())
    args = recipe["args"]
    args[1] = str(root / "inputs")
    wp = Path(args[13]).parent
    jars = sorted((wp / "lib").glob("*.jar"))
    if not jars:
        raise FileNotFoundError(wp)
    dest.mkdir(parents=True)
    env = dict(os.environ, **recipe["env"])
    env.update(
        WP_CONFIG_FILE=str(root / "inputs/worldpainter.config"),
        MCEM_EXPORT_DIRECTORY=str(dest),
    )
    classes = (
        [Path(os.getenv("MCEM_BUILD", here / "target/mcem")).resolve()]
        if native
        else []
    )
    if native:
        args[0] = str(classes[0] / "combined.js")
        env["MCEM_NATIVE_P6"] = str(classes[0] / (Path(recipe["cwd"]).name + ".js"))
    lib = Path(os.getenv("CARGO_TARGET_DIR", here / "target")).resolve() / "release"
    cmd = [
        "java",
        "-Xmx4G",
        "-XX:ActiveProcessorCount=1",
        "-Djava.awt.headless=true",
        "-Dorg.pepsoft.worldpainter.threads=1",
        f"-Djava.library.path={lib}",
        f"-Duser.home={dest}/home",
        "-cp",
        os.pathsep.join(map(str, classes + jars)),
        "org.pepsoft.worldpainter.tools.ScriptingTool",
        *args,
    ]
    if native:
        cmd.insert(1, "-Dmcem.native=true")
    cmd = ["/usr/bin/time", "-f", "%M", "-o", str(dest / "rss"), *cmd]
    with (dest / "export.log").open("w") as log:
        start = time.perf_counter()
        subprocess.run(
            cmd,
            cwd=recipe["cwd"],
            env=env,
            stdout=log,
            stderr=subprocess.STDOUT,
            check=True,
        )
        seconds = time.perf_counter() - start
    if not list(dest.rglob("r.*.mca")):
        raise ValueError("No region files")
    print(dest, seconds, flush=True)
    return seconds


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("capture", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("--native", action="store_true")
    options = parser.parse_args()
    export(options.capture.resolve(), options.dest.resolve(), options.native)
