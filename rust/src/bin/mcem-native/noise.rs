// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter FastPerlin 3D sampling, including Java float rounding.
use wp_slope::random::Random;
pub const SEED: i64 = 326;
const SCALE: f32 = 16.411;
pub struct Noise([u8; 256]);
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
impl Noise {
    pub fn new(offset: i64) -> Self {
        let mut rng = Random::new(SEED + offset);
        let mut p = std::array::from_fn(|i| i as u8);
        for i in (0..256).rev() {
            p.swap(i, rng.bounded(i as i32 + 1) as usize)
        }
        Self(p)
    }
    pub fn sample(&self, x: i32, z: i32, y: i32) -> f32 {
        let [a, b, c] = [x, z, y].map(|v| v as f32 / SCALE);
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
#[test]
fn reference_samples() {
    let n = Noise::new(180728193);
    assert_eq!(
        [1, -58, 109, 221].map(|x| n.sample(x, 80, 61)),
        [0.19989407, -0.03648191, -0.116715305, 0.06620395]
    );
}
