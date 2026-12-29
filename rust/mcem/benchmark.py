"""Run both backends in alternating order and measure decoded output differences."""

import argparse
import json
import tempfile
from hashlib import sha256
from pathlib import Path
from statistics import median

from diff import compare_worlds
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
        for mode in ("java", "rust")[:: 1 if i % 2 == 0 else -1]:
            seconds = export(root, dest / mode, mode == "rust")
            sample[mode] = {
                "seconds": seconds,
                "rss_kib": int((dest / mode / "rss").read_text()),
            }
        sample["differences"] = compare_worlds(dest / "java", dest / "rust")
        print(sample, flush=True)
        samples.append(sample)
    report = {
        "tiff_sha256": fingerprint.hexdigest(),
        "chunks_per_pair": 1024,
        "runs": samples,
    }
    for mode in ("java", "rust"):
        report[mode] = {
            k: median(s[mode][k] for s in samples) for k in ("seconds", "rss_kib")
        }
    report["speedup"] = report["java"]["seconds"] / report["rust"]["seconds"]
    (base / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(report["speedup"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("roots", nargs="+", type=Path)
    parser.add_argument("--runs", type=int, default=4)
    args = parser.parse_args()
    for capture in args.roots:
        benchmark(capture.resolve(), args.runs)
