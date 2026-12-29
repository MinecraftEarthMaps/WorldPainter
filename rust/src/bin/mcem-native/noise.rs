// SPDX-License-Identifier: GPL-3.0-or-later
//! WorldPainter FastPerlin 3D sampling, including Java float rounding.
use wp_slope::perlin::PerlinNoise;
pub const SEED: i64 = 326;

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
#[test]
fn reference_samples() {
    let n = Noise::new(180728193);
    assert_eq!(
        [1, -58, 109, 221].map(|x| n.sample(x, 80, 61)),
        [0.19989407, -0.03648191, -0.116715305, 0.06620395]
    );
}

impl Noise {
    pub fn tiny(&self, x: i32, z: i32, y: i32) -> f32 {
        self.scaled(x, z, y, 4.099, 4.099)
    }
}
