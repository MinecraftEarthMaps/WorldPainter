"""Compare canonical block states and biome cells across different palettes."""

import sys
from pathlib import Path
from collections import Counter
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from compare import chunks


def unpack(tag, size, minimum, ids):
    def key(value):
        if isinstance(value, dict):
            return str(value["Name"]), tuple(
                sorted(value.get("Properties", {}).items())
            )
        return str(value)

    palette = [key(v) for v in tag["palette"]]
    lut = np.array([ids.setdefault(v, len(ids)) for v in palette], dtype=np.uint16)
    if len(lut) == 1:
        return np.full(size, lut[0], dtype=np.uint16)
    bits = max(minimum, (len(lut) - 1).bit_length())
    per = 64 // bits
    words = np.asarray(tag["data"], dtype=np.uint64)
    if len(words) != (size + per - 1) // per:
        raise ValueError("Bad palette data length")
    indices = (words[:, None] >> (np.arange(per, dtype=np.uint64) * bits)).ravel()[
        :size
    ]
    return lut[indices & ((1 << bits) - 1)]


def world(root, bounds=(0, 0, 512, 512)):
    if (root / "saves").exists():
        root = root / "saves/Sogndal/dimensions/minecraft/overworld"
    else:
        root = root / "dem_modified"
    seen = set()
    for pos, c in chunks(root):
        if pos in seen:
            raise ValueError(f"Duplicate chunk {pos}")
        seen.add(pos)
        sections = sorted(c["sections"], key=lambda s: s["Y"])
        if not 1 <= len(sections) <= 24 or [s["Y"] for s in sections] != list(
            range(-4, len(sections) - 4)
        ):
            raise ValueError(f"Unexpected sections at {pos}")
        if len(sections) < 24 and any(
            list(s["biomes"]["palette"]) != ["minecraft:plains"] for s in sections
        ):
            raise ValueError(f"Missing sections in non-plains chunk {pos}")
        for s in sections:
            yield pos, s
        # WorldPainter omits trailing all-air sections in plains chunks.
        for y in range(len(sections) - 4, 20):
            yield pos, {
                "Y": y,
                "block_states": {"palette": [{"Name": "minecraft:air"}]},
                "biomes": {"palette": ["minecraft:plains"]},
            }
    left, top, right, bottom = bounds
    expected = {
        (x, z)
        for x in range(left // 16, right // 16)
        for z in range(top // 16, bottom // 16)
    }
    if not expected or seen != expected:
        raise ValueError(
            f"Missing {len(expected-seen)} or unexpected {len(seen-expected)} chunks"
        )


def compare_worlds(left, right, bounds=(0, 0, 512, 512)):
    blocks = {("minecraft:air", ()): 0}
    biomes = {}
    counts = Counter()
    tree = []
    for (p, a), (q, b) in zip(
        *(world(Path(r), bounds) for r in (left, right)), strict=True
    ):
        if p != q:
            raise ValueError(f"Unaligned chunks {p}, {q}")
        x, y = [unpack(s["block_states"], 4096, 4, blocks) for s in (a, b)]
        u, v = [unpack(s["biomes"], 64, 1, biomes) for s in (a, b)]
        if len(tree) != len(blocks):
            tree = np.array(
                [name.endswith(("_log", "_wood", "_leaves")) for name, _ in blocks]
            )
        # Report canopy/trunk overlap separately so deep dirt cannot hide differences.
        java_tree, rust_tree = tree[x], tree[y]
        counts.update(
            java_tree_blocks=int(java_tree.sum()),
            rust_tree_blocks=int(rust_tree.sum()),
            tree_positions_shared=int(np.count_nonzero(java_tree & rust_tree)),
            differences_involving_trees=int(
                np.count_nonzero((x != y) & (java_tree | rust_tree))
            ),
            states_different=int(np.count_nonzero(x != y)),
            non_air_union=int(np.count_nonzero(x | y)),
            biomes_different=int(np.count_nonzero(u != v)),
            biomes=u.size,
        )
    return dict(counts)


def metadata(root):
    """Compare intermediate saves, before MCEM upgrades the region data."""
    import nbtlib
    from compare import normalized

    base = Path(root) / "dem_modified"
    level = nbtlib.load(base / "level.dat")
    del level["Data"]["LastPlayed"]
    yield "level", normalized(level)
    for pos, chunk in chunks(base):
        sections = chunk.pop("sections")
        ticks = chunk.pop("fluid_ticks")
        # MC118AnvilChunk uses an unseeded java.util.Random per process.
        # Preserve order, priority, identifier and coordinates. Validate each delay.
        for tick in ticks:
            if not 1 <= tick.pop("t") <= 30:
                raise ValueError(f"Invalid fluid tick delay at {pos}")
        yield "chunk", (pos, normalized(chunk), normalized(ticks), len(ticks))
        highest = max((s["Y"] for s in sections if "SkyLight" in s), default=-5)
        for section in sorted(sections, key=lambda s: s["Y"]):
            del section["block_states"], section["biomes"]
            for key in ("SkyLight", "BlockLight"):
                values = section.pop(key, None)
                if values is None:
                    fill = 255 if key == "SkyLight" and section["Y"] > highest else 0
                    values = np.full(2048, fill, dtype=np.uint8)
                if values.shape != (2048,) or values.itemsize != 1:
                    raise ValueError(f"Invalid {key} array at {pos}")
                yield key, np.asarray(values).view(np.uint8)
            yield "section", normalized(section)


def compare_metadata(left, right):
    counts = Counter()
    for (kind, a), (other, b) in zip(metadata(left), metadata(right), strict=True):
        if kind != other:
            raise ValueError("Unaligned metadata")
        if kind in ("SkyLight", "BlockLight"):
            delta = a ^ b
            counts[kind + "_different"] += int(
                np.count_nonzero(delta & 15) + np.count_nonzero(delta >> 4)
            )
        elif kind == "chunk":
            if a[0] != b[0]:
                raise ValueError("Unaligned chunks")
            counts["chunks"] += 1
            counts["fluid_ticks"] += a[3]
            counts["tick_lists_different"] += a[2] != b[2]
            counts["chunk_metadata_different"] += a[1] != b[1]
        else:
            counts[kind + "_metadata_different"] += a != b
    return dict(counts)


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("left")
    parser.add_argument("right")
    parser.add_argument("--bounds", nargs=4, type=int, default=(0, 0, 512, 512))
    parser.add_argument("--require-match", action="store_true")
    parser.add_argument(
        "--metadata",
        action="store_true",
        help="Also check intermediate save metadata, lights and fluid ticks",
    )
    args = parser.parse_args()
    differences = compare_worlds(args.left, args.right, args.bounds)
    if args.metadata:
        differences.update(compare_metadata(args.left, args.right))
    print(differences)
    if args.require_match and any(
        count for key, count in differences.items() if key.endswith("_different")
    ):
        raise SystemExit(1)
