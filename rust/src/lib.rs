// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from WorldPainter Tile.doGetSlope and Dimension.doGetSlope.
/// Dense finite block heights in row-major order. The outer ring is left untouched.
/// Supply a one-cell halo to compute an entire tile, including its seams.
pub fn slopes(h: &[f32], width: usize, out: &mut [f32]) {
    assert!(width >= 3 && h.len() / width >= 3 && h.len().is_multiple_of(width));
    assert_eq!(h.len(), out.len());
    let root = 8f32.sqrt();
    for y in 1..h.len() / width - 1 {
        let row = |j: usize| &h[j * width..(j + 1) * width];
        let (a, b, c) = (row(y - 1), row(y), row(y + 1));
        let dst = &mut out[y * width..(y + 1) * width];
        for x in 1..width - 1 {
            let horizontal = (b[x + 1] - b[x - 1]).abs() / 2.;
            let vertical = (c[x] - a[x]).abs() / 2.;
            let diagonal = (c[x + 1] - a[x - 1]).abs() / root;
            let other = (c[x - 1] - a[x + 1]).abs() / root;
            dst[x] = horizontal.max(diagonal).max(vertical.max(other));
        }
    }
}

#[test]
fn ramp_and_halo() {
    let mut out = [-1.; 12];
    slopes(&[0., 2., 4., 6.].repeat(3), 4, &mut out);
    assert_eq!(
        out,
        [-1., -1., -1., -1., -1., 2., 2., -1., -1., -1., -1., -1.]
    );
}

#[test]
fn diagonal() {
    let mut h = [0.; 9];
    h[6] = -4.;
    let mut out = [0.; 9];
    slopes(&h, 3, &mut out);
    assert_eq!(out[4], 4. / 8f32.sqrt());
}

pub mod anvil;
pub mod random;

mod block_entities;
pub mod block_properties;
pub mod border;
pub mod caves;
pub mod ceiling;
pub mod chunk_factory;
pub mod combined;
mod data_pack;
pub mod dimension;
pub mod export;
pub mod export_settings;
pub mod frost;
pub mod geometry;
pub mod river_nodes;
mod goodies;
pub mod ground_cover;
pub mod jnbt;
pub mod layer_order;
pub mod lighting;
mod master;
pub use master::heights::{HeightRaster,Heights};
pub mod materials;
mod mc115;
pub mod mc118;
pub mod mixed_material;
mod numbered;
pub mod object_stream;
pub mod objects;
pub mod perlin;
pub mod plants;
pub mod pockets;
pub mod post_process;
pub mod resources;
pub mod river;
pub mod script_filter;
mod superflat;
pub mod surface_layers;
pub mod terrain;
pub mod tile;
pub mod trees;
mod tunnel;
pub use tunnel::shape::Column as TunnelColumn;
pub mod world_export;
pub mod world_io;

/// Version.isSnapshot reads the Maven-filtered project version.
pub(crate) fn is_snapshot() -> bool {
    include_str!("../../WorldPainter/pom.xml")
        .split_once("<version>")
        .and_then(|(_, rest)| rest.split_once("</version>"))
        .is_some_and(|(version, _)| version.contains("SNAPSHOT"))
}
