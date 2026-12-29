// SPDX-License-Identifier: GPL-3.0-or-later
use std::{env, fs::File, io::BufReader, path::Path};
use wp_slope::{anvil::Result, world_io::World2};
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [input, output] = args.as_slice() else {
        return Err("usage: wp-world PROJECT.world NEW_WORLD_DIRECTORY".into());
    };
    eprintln!(
        "Partial WorldPainter port. Layer export, lighting and post-processing are incomplete."
    );
    let world = World2::load(BufReader::new(File::open(input)?))?;
    let report = world.export(Path::new(output))?;
    for item in report.pending {
        eprintln!("Incomplete export: {item}");
    }
    for (dim, stats) in report.dimensions {
        println!("Dimension {dim}: {} chunks", stats.chunks);
    }
    Ok(())
}
