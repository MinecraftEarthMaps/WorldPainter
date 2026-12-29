# SPDX-License-Identifier: GPL-3.0-or-later
import array
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys

N = 1024
target = Path("target")
source = target / "input.f32"


def fixture(cache):
    if cache:
        from PIL import Image
        for ty in range(9350, 9354):
            tiles = [Image.open(cache / "15" / str(tx) / f"{ty}.png").convert("RGB")
                     for tx in range(17029, 17033)]
            for y in range(256):
                for tile in tiles:
                    for x in range(256):
                        r, g, b = tile.getpixel((x, y))
                        raw = ((r * 256 + g - 32768) * 256 + b) // 10
                        yield max(-64, min(319, 62 + raw / 256))
    else:
        # Fixed-point ramps, terraces and abrupt changes on tile boundaries.
        for y in range(N):
            for x in range(N):
                yield ((x*256 + y*37 + (x//128)*9876 + (x*y)%511) % 98048)/256 - 64


def run(mode):
    out = target / (mode + ".f32")
    cp = os.environ["CLASSPATH"]
    if mode == "bundled":
        cp = os.pathsep.join(cp.split(os.pathsep)[1:] + ["target/classes"])
    command = (["target/release/wp-slope"] if mode == "rust" else
               ["java", "-Djava.awt.headless=true", "-cp", cp, "Bench",
                "flat" if mode == "flat" else "wp"])
    log = subprocess.check_output(command + [str(N), source, out], text=True)
    samples = [int(s.split()[1]) for s in log.splitlines() if s.startswith("ns ")]
    if len(samples) != 15:
        raise RuntimeError(log)
    return samples


cache = Path(sys.argv[1]) if len(sys.argv) > 1 else None
data = array.array("f", fixture(cache))
if sys.byteorder != "little":
    data.byteswap()
source.write_bytes(data.tobytes())
modes = ["fork", "bundled", "flat", "rust"]
results = {mode: [] for mode in modes}
for offset in range(len(modes)):
    for mode in modes[offset:] + modes[:offset]:
        results[mode].append(run(mode))
        actual = (target / (mode + ".f32")).read_bytes()
        if offset == 0 and mode == "fork":
            reference = actual
        if actual != reference or len(actual) != N*N*4:
            raise RuntimeError(f"{mode} differs from fork")
for mode, runs in results.items():
    times = [statistics.median(r)/1e6 for r in runs]
    print(mode, statistics.median(times), times)
report = dict(input_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
              output_sha256=hashlib.sha256(reference).hexdigest(), samples_ns=results)
(target / ("terrain.json" if cache else "synthetic.json")).write_text(json.dumps(report, indent=2))
