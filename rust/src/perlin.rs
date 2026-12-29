// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter FastPerlin 3D noise with Java float rounding.
use crate::random::Random;
const SCALE: f32 = 16.411;
pub struct PerlinNoise([u8; 256]);
fn fade(t: f32) -> f32 {
    t * t * t * t.mul_add(t.mul_add(6., -15.), 10.)
}
fn mix(t: f32, a: f32, b: f32) -> f32 {
    (b - a).mul_add(t, a)
}
fn grad(hash: u8, x: f32, y: f32, z: f32) -> f32 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}
impl PerlinNoise {
    pub fn new(seed: i64) -> Self {
        let mut rng = Random::new(seed);
        let mut p = std::array::from_fn(|i| i as u8);
        for i in (0..256).rev() {
            p.swap(i, rng.bounded(i as i32 + 1) as usize)
        }
        Self(p)
    }
    pub fn sample(&self, x: i32, z: i32, y: i32) -> f32 {
        self.scaled(x, z, y, SCALE, SCALE)
    }
    pub fn scaled(&self, x: i32, z: i32, y: i32, horizontal: f32, vertical: f32) -> f32 {
        let [a, b, c] = [
            x as f32 / horizontal,
            z as f32 / horizontal,
            y as f32 / vertical,
        ];
        self.at(a, b, c)
    }
    pub fn at(&self, a: f32, b: f32, c: f32) -> f32 {
        let [i, j, k] = [a, b, c].map(|v| v.floor() as i32);
        let [x, y, z] = [a, b, c].map(|v| v - v.floor());
        let perm = |i: i32| self.0[(i & 255) as usize] as i32;
        let plane = |dx| {
            let row = |dy| {
                let h = perm(perm(i + dx) + j + dy) + k;
                let corner = |dz| {
                    grad(
                        perm(h + dz) as u8,
                        x - dx as f32,
                        y - dy as f32,
                        z - dz as f32,
                    )
                };
                mix(fade(z), corner(0), corner(1))
            };
            mix(fade(y), row(0), row(1))
        };
        (f64::from(mix(fade(x), plane(0), plane(1))) * 0.4824607142760952) as f32
    }
}

impl PerlinNoise {
    /// FastPerlin.sampleResult(double, double) uses a third permutation lookup
    /// and the XY projection of the same 16 gradients as its 3D overload.
    pub fn at_2d(&self, x: f32, y: f32) -> f32 {
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (x, y) = (x - x.floor(), y - y.floor());
        let perm = |n: i32| self.0[(n & 255) as usize] as i32;
        let column = |dx| {
            let row = |dy| {
                let hash = perm(perm(perm(i + dx) + j + dy));
                grad(hash as u8, x - dx as f32, y - dy as f32, 0.)
            };
            mix(fade(y), row(0), row(1))
        };
        mix(fade(x), column(0), column(1)) * 0.5
    }
}
