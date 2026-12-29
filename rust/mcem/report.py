"""Summarize finished, paired full MCEM runs without disclosing project paths."""

import json
import sys
from pathlib import Path
from statistics import median

from check import verify


def summarize(base, profile):
    runs = []
    for i in range(2):
        roots = {mode: base / f"{profile}-{i}-{mode}" for mode in ("java", "hybrid")}
        record = {}
        for mode, root in roots.items():
            sample = json.loads((root / "timings.json").read_text())
            if sample["native"] != (mode == "hybrid"):
                raise RuntimeError(f"Wrong launcher for {root}")
            record[mode] = sample["seconds"]
            record[mode + "_export"] = sample["timings"][
                "worldpainter_composition_export_seconds"
            ]
        record["different_fluid_delays"] = verify(roots["java"], roots["hybrid"])
        runs.append(record)
    summary = {
        k: median(run[k] for run in runs)
        for k in ("java", "hybrid", "java_export", "hybrid_export")
    }
    summary["speedup"] = summary["java"] / summary["hybrid"]
    return {"runs": runs, "median_seconds": summary}


if __name__ == "__main__":
    print(
        json.dumps(
            {key: summarize(Path(sys.argv[1]), key) for key in ("bundled", "custom")},
            indent=2,
        )
    )
