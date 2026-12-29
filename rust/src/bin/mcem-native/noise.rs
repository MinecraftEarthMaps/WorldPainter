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
        let mut rng = Random::new(SEED.wrapping_add(offset));
        let mut p = std::array::from_fn(|i| i as u8);
        for i in (0..256).rev() {
            p.swap(i, rng.bounded(i as i32 + 1) as usize)
        }
        Self(p)
    }
    pub fn sample(&self, x: i32, z: i32, y: i32) -> f32 {
        self.scaled(x, z, y, SCALE, SCALE)
    }
    fn scaled(&self, x: i32, z: i32, y: i32, horizontal: f32, vertical: f32) -> f32 {
        let [a, b, c] = [
            x as f32 / horizontal,
            z as f32 / horizontal,
            y as f32 / vertical,
        ];
        self.at(a, b, c)
    }
    // Layered mixed_desert_dirt_grass terrain. The four octaves use double
    // coordinates, but MixedMaterial narrows each slope adjustment to float.
    pub fn bare(&self, x: i32, z: i32, y: i32) -> u16 {
        let mut noise = 0.;
        for factor in [1., 2., 4., 8.] {
            let coord =
                |v: i32| (v as f64 / f64::from(65.537f32) / f64::from(1.4f32) * factor) as f32;
            noise += f64::from(self.at(coord(x), coord(z), coord(y)));
        }
        let layer = (y as f64 + noise * 17.5) as f32;
        let layer = (layer as f64 - 0.052407779283041196 * x as f64) as f32;
        let layer = (layer as f64 - 0.1227845609029046 * z as f64) as f32;
        match ((layer + 0.5).floor() as i32).rem_euclid(17) {
            2..=5 => super::GRASS,
            9..=11 => super::SANDSTONE,
            12..=14 => super::SAND,
            _ => super::DIRT,
        }
    }
    fn at(&self, a: f32, b: f32, c: f32) -> f32 {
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

pub struct Beaches {
    sand: Noise,
    clay: Noise,
}
impl Beaches {
    pub fn new() -> Self {
        Self {
            sand: Noise::new(26796036),
            clay: Noise::new(161603308),
        }
    }
    pub fn material(&self, x: i32, z: i32, y: i32) -> u16 {
        if self.clay.sample(x, z, y) >= 0.23568356 {
            return super::CLAY;
        }
        let n = self.sand.scaled(x, z, y, 131.101, SCALE) + self.sand.sample(x, z, y) / 2.;
        if n >= 0.036789298 * 1.5 {
            super::SAND
        } else if -n >= 0.12137771 * 1.5 {
            super::GRAVEL
        } else {
            super::GRASS
        }
    }
}
impl Noise {
    pub fn tiny(&self, x: i32, z: i32, y: i32) -> f32 {
        self.scaled(x, z, y, 4.099, 4.099)
    }
    pub fn cane(&self, x: i32, z: i32) -> bool {
        // WorldPainter samples the chunk-local Z index as its third noise coordinate.
        self.scaled(x, z, z & 15, 4.099, 4.099) * self.sample(x, z, z & 15) > 0.06643391
    }
}
