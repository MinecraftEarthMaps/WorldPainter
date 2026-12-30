// SPDX-License-Identifier: GPL-3.0-or-later
// Input = material kind and attenuation, initial sky and emitted light.
// State = skylight, block light and leaf distance, in ascending nibbles.
__kernel void seed(__global const ushort *material, __global ushort *out) {
    uint i = get_global_id(0);
    uint m = material[i], light = m >> 8, kind = (m >> 4) & 15;
    if (kind == 10 && ((material[i+1] >> 8) & 15) == 15) light |= 15;
    out[i] = ((kind == 9 ? 0 : 7) << 8) | light;
}

__kernel void spread(__global const ushort *material, __global const uint4 *adjacent,
                     __global const ushort *a, __global ushort *b, uint stride, uint emitters) {
    uint i = get_global_id(0);
    int m = material[i], v = a[i], loss = max(m & 15, 1);
    bool leaf = ((m >> 4) & 15) == 8;
    // Includes the absent column and the sentinel levels at each end.
    if (!leaf && (loss == 15 || (!emitters && (v & 15) == 15))) {
        b[i] = v;
        return;
    }
    uint col = i / stride;
    uint4 n = adjacent[col] + (uint4)(i - col * stride);
    int l = a[n.x], r = a[n.y], f = a[n.z], k = a[n.w];
    int u = a[i+1], d = a[i-1];
    int sky = max(max(l & 15, r & 15), max(f & 15, k & 15));
    sky = max(sky, max(u & 15, d & 15));
    int block = max(max(l & 240, r & 240), max(f & 240, k & 240));
    block = max(block, max(u & 240, d & 240));
    int steps = v >> 8;
    if (leaf) {
        int nearest = min(min(l >> 8, r >> 8), min(f >> 8, k >> 8));
        steps = min(7, 1 + min(nearest, min(u >> 8, d >> 8)));
    }
    b[i] = (steps << 8) | max(v & 240, block - loss * 16) | max(v & 15, sky - loss);
}
