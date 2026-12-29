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
    assert len(words) == (size + per - 1) // per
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
        assert pos not in seen
        seen.add(pos)
        sections = sorted(c["sections"], key=lambda s: s["Y"])
        assert [s["Y"] for s in sections] == list(range(-4, 20))
        for s in sections:
            yield pos, s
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
        assert p == q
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


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("left")
    parser.add_argument("right")
    parser.add_argument("--bounds", nargs=4, type=int, default=(0, 0, 512, 512))
    parser.add_argument("--require-match", action="store_true")
    args = parser.parse_args()
    differences = compare_worlds(args.left, args.right, args.bounds)
    print(differences)
    if args.require_match and (
        differences["states_different"] or differences["biomes_different"]
    ):
        raise SystemExit(1)
