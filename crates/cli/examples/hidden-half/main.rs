//! Chooses the hidden half of the benchmark, once for all ISAs and runs:
//!
//!     cargo run --package cli --example hidden-half once
//!
//! docs/testing.md explains it. Nobody runs this again, also not to try it.
use std::{fs::File, io::Read, path::Path};

use anyhow::{Result, ensure};
use cli::benchmark::LIST;

#[allow(
    dead_code,
    reason = "the example `visible-half` reads what this writes"
)]
mod choose;

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        arguments == ["once"],
        "this chooses the hidden half for good. Read docs/testing.md first"
    );
    let mut random = [0; choose::RANDOM_BYTES];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    choose::once(
        LIST,
        &choose::secret_path()?,
        Path::new(choose::HASH),
        &random,
    )
}
