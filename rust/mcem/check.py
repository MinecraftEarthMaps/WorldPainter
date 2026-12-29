"""Strict decoded comparison of paired MCEM intermediate exports."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from compare import chunks, normalized, nbt


def verify(left, right):
    worlds = [Path(p) / 'dem_modified' for p in (left, right)]
    levels = [nbt.load(p / 'level.dat') for p in worlds]
    for level in levels:
        del level['Data']['LastPlayed']
    if normalized(levels[0]) != normalized(levels[1]):
        raise ValueError('World settings differ')
    expected = {(x, z) for x in range(32) for z in range(32)}
    delays = 0
    for (pos, a), (other, b) in zip(*(chunks(w) for w in worlds), strict=True):
        expected.remove(pos)
        if pos != other:
            raise ValueError((pos, other))
        for tick, copy in zip(a.get('fluid_ticks', []), b.get('fluid_ticks', []), strict=True):
            # WorldPainter schedules the same fluid with a random initial delay.
            delays += int(tick.pop('t') != copy.pop('t'))
        if normalized(a) != normalized(b):
            raise ValueError((pos, 'decoded NBT mismatch'))
    if expected:
        raise ValueError(f'Missing {len(expected)} chunks')
    return delays


if __name__ == '__main__':
    print('Verified 1024 chunks. Different fluid delays:', verify(*sys.argv[1:]))
