"""Deterministic unsigned byte heights, west to east then north to south."""
from math import exp, sin, cos
from pathlib import Path
import sys


def height(x, z):
    ridge = 32 * exp(-((x - .18)**2 + (z + .2)**2) * 5)
    lake = 32 * exp(-((x + .5)**2 + (z - .3)**2) * 16)
    noise = 5 * sin(13 * x) * cos(10 * z) + 2 * sin(27 * z + 9 * x)
    return round(73 + ridge - lake + noise)


def raster(n):
    return bytes(height(2*x/n - 1, 2*z/n - 1) for z in range(n) for x in range(n))


if __name__ == "__main__":
    Path(sys.argv[1]).write_bytes(raster(int(sys.argv[2])))
