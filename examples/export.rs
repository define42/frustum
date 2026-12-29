//! Run `cargo run --example export -- slope-4x3.stl` to write a Full Slope.

use frustum_brick::{Brick, Shape};
use std::fs::File;
use std::io::{self, BufWriter, Write};

fn main() -> io::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "slope-4x3.stl".into());
    let slope = Brick {
        shape: Shape::Slope,
        ..Brick::new(4, 3)
    };
    let mut out = BufWriter::new(File::create(path)?);
    slope.write_stl(&mut out)?;
    out.flush()
}
