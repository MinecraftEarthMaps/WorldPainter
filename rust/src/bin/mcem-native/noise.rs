// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter FastPerlin 3D sampling, including Java float rounding.
use wp_slope::perlin::PerlinNoise;
pub const SEED: i64 = 326;
const SCALE: f32 = 16.411;
pub struct Noise(PerlinNoise);
impl Noise {
    pub fn new(offset: i64) -> Self {
        Self(PerlinNoise::new(SEED.wrapping_add(offset)))
    }
}
impl std::ops::Deref for Noise {
    type Target = PerlinNoise;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Noise {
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
