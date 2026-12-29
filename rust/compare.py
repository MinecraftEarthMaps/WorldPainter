"""Compare decoded Minecraft 1.18 saves, including palette order and packed arrays."""
import io
from pathlib import Path
import sys
import zlib

import nbtlib as nbt
import numpy as np


def normalized(tag):
    if isinstance(tag, dict):
        return {k: normalized(v) for k,v in tag.items()}
    if isinstance(tag, list):
        return [normalized(v) for v in tag]
    if isinstance(tag, np.ndarray):
        return tag.tag_id, tag.tobytes()
    return tag.tag_id, tag


def chunks(world):
    for path in sorted((world / 'region').glob('*.mca')):
        _, rx, rz, _ = path.name.split('.')
        region = path.read_bytes()
        end = 8192
        for i in range(1024):
            loc = int.from_bytes(region[4*i:4*i+4], 'big')
            if not loc:
                continue
            start = (loc >> 8)*4096
            limit = start + (loc & 255)*4096
            size = int.from_bytes(region[start:start+4], 'big')
            if not (end <= start < start+4+size <= limit <= len(region)) or region[start+4] != 2:
                raise ValueError(f'Bad region entry {path} {i}')
            data = zlib.decompress(region[start+5:start+4+size])
            chunk = nbt.File.parse(io.BytesIO(data))
            key = int(rx)*32+i%32, int(rz)*32+i//32
            if (chunk['xPos'], chunk['zPos']) != key or chunk['Status'] != 'full':
                raise ValueError(f'Bad chunk {key}')
            yield key, chunk


def compare(a, b, side):
    levels = [nbt.load(w / 'level.dat') for w in (a,b)]
    for level in levels:
        del level['Data']['LastPlayed']
    if normalized(levels[0]) != normalized(levels[1]):
        raise ValueError('level.dat differs')
    expected = {(x,z) for x in range(side//16) for z in range(side//16)}
    for (key, left), (other, right) in zip(chunks(a), chunks(b), strict=True):
        if key != other:
            raise ValueError((key,other))
        expected.remove(key)
        if normalized(left) != normalized(right):
            for l, r in zip(left['sections'], right['sections'], strict=True):
                if normalized(l) != normalized(r):
                    raise ValueError((key,l['Y'],[k for k in set(l)|set(r) if k not in l or k not in r or normalized(l[k])!=normalized(r[k])]))
            raise ValueError((key,'chunk metadata'))
    if expected:
        raise ValueError(f'Missing {len(expected)} chunks')


if __name__ == '__main__':
    compare(Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]))
