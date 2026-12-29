"""Strict decoded comparison of paired MCEM intermediate exports."""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from compare import chunks, nbt, normalized


def verify(left, right):
    worlds = [Path(p) for p in (left, right)]
    if (worlds[0] / "saves/Sogndal").exists():
        worlds = [p / "saves/Sogndal" for p in worlds]
        regions = [p / "dimensions/minecraft/overworld" for p in worlds]

        def extras(root):
            return {
                str(p.relative_to(root)): (
                    normalized(nbt.load(p)) if p.suffix == ".dat" else p.read_bytes()
                )
                for d in ("data", "datapacks")
                for p in (root / d).rglob("*")
                if p.is_file()
            }

        if extras(worlds[0]) != extras(worlds[1]):
            raise ValueError("World data or datapacks differ")
    else:
        worlds = [p / "dem_modified" for p in worlds]
        regions = worlds
    levels = [nbt.load(p / "level.dat") for p in worlds]
    for level in levels:
        del level["Data"]["LastPlayed"]
    if normalized(levels[0]) != normalized(levels[1]):
        raise ValueError("World settings differ")
    expected = {(x, z) for x in range(32) for z in range(32)}
    delays = 0
    for (pos, a), (other, b) in zip(*(chunks(w) for w in regions), strict=True):
        expected.remove(pos)
        if pos != other:
            raise ValueError((pos, other))
        for tick, copy in zip(
            a.get("fluid_ticks", []), b.get("fluid_ticks", []), strict=True
        ):
            # WorldPainter schedules the same fluid with a random initial delay.
            delays += int(tick.pop("t") != copy.pop("t"))
        if normalized(a) != normalized(b):
            raise ValueError((pos, "decoded NBT mismatch"))
    if expected:
        raise ValueError(f"Missing {len(expected)} chunks")
    return delays


if __name__ == "__main__":
    print("Verified 1024 chunks. Different fluid delays:", verify(*sys.argv[1:]))
