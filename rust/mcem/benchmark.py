"""Run both backends in alternating order and reject any content regression."""

import argparse
import json
import re
import tempfile
from hashlib import sha256
from pathlib import Path
from statistics import median

from check import verify
from run import export


def benchmark(root, runs):
    base = Path(tempfile.mkdtemp(prefix="paired-", dir=root))
    print(base, flush=True)
    fingerprint = sha256()
    for path in sorted((root / "inputs").rglob("*.tif")):
        fingerprint.update(str(path.relative_to(root / "inputs")).encode() + b"\0")
        fingerprint.update(sha256(path.read_bytes()).digest())
    samples = []
    for i in range(runs):
        dest = base / str(i)
        sample = {}
        for mode in ("java", "hybrid")[:: 1 if i % 2 == 0 else -1]:
            seconds = export(root, dest / mode, mode == "hybrid")
            sample[mode] = {
                "seconds": seconds,
                "rss_kib": int((dest / mode / "rss").read_text()),
            }
        log = (dest / "hybrid/export.log").read_text()
        for key in ("passes", "writes", "rendered", "deferred"):
            sample[key] = int(re.search(rf"\b{key}=(\d+)", log).group(1))
        if not sample["passes"] or not sample["rendered"]:
            raise ValueError("Native code did not process mappings and objects")
        sample["fluid_delay_differences"] = verify(dest / "java", dest / "hybrid")
        print(sample, flush=True)
        samples.append(sample)
    report = {
        "tiff_sha256": fingerprint.hexdigest(),
        "chunks_per_pair": 1024,
        "runs": samples,
    }
    for mode in ("java", "hybrid"):
        report[mode] = {
            k: median(s[mode][k] for s in samples) for k in ("seconds", "rss_kib")
        }
    report["speedup"] = report["java"]["seconds"] / report["hybrid"]["seconds"]
    (base / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(report["speedup"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("roots", nargs="+", type=Path)
    parser.add_argument("--runs", type=int, default=4)
    args = parser.parse_args()
    for capture in args.roots:
        benchmark(capture.resolve(), args.runs)
