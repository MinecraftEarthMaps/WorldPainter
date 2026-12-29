// SPDX-License-Identifier: GPL-3.0-or-later
use std::{env, fs, hint::black_box, time::Instant};
fn main() -> std::io::Result<()> {
    let args: Vec<_> = env::args().collect();
    let n: usize = args[1].parse().unwrap();
    let bytes = fs::read(&args[2])?;
    assert_eq!(bytes.len(), n * n * 4);
    let h: Vec<_> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let mut out = vec![0.; n * n];
    for r in -10..15 {
        let start = Instant::now();
        wp_slope::slopes(black_box(&h), n, &mut out);
        let elapsed = start.elapsed();
        if r >= 0 {
            println!("ns {}", elapsed.as_nanos());
        }
        black_box(
            out.iter()
                .fold(1u32, |v, f| v.wrapping_mul(31).wrapping_add(f.to_bits())),
        );
    }
    fs::write(
        &args[3],
        out.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>(),
    )
}
