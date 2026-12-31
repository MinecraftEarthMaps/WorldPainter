// SPDX-License-Identifier: GPL-3.0-or-later
//! Native WorldPainter project I/O, terrain generation and export.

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
mod goodies;
pub mod ground_cover;
pub mod jnbt;
pub mod layer_order;
pub mod lighting;
mod master;
pub mod river_nodes;
pub use master::heights::{HeightRaster, Heights};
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
