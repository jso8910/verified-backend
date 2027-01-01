//! Writes the names of the visible half of the benchmark to `tests/visible-half.txt`:
//!
//!     cargo run --package cli --example visible-half once
//!
//! docs/testing.md explains it. Only the designer runs this, once, because it opens the secret
//! file. All others give it a folder with invented groups: `--test-folder FOLDER`.
use std::{fs, path::Path};

use anyhow::{Result, bail};
use cli::benchmark::LIST;

#[path = "../hidden-half/choose.rs"]
#[allow(
    dead_code,
    reason = "this only reads what the example `hidden-half` wrote"
)]
mod choose;
mod write;
use write::Files;

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["once"] => {
            let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
            let files = Files {
                secret: choose::secret_path()?,
                hash: choose::HASH.into(),
                visible: tests.join(write::NAME),
            };
            write::run(LIST, &files)
        }
        ["--test-folder", folder] => {
            let folder = Path::new(folder);
            let list = fs::read_to_string(folder.join("benchmark.txt"))?;
            write::run(&list, &Files::in_test_folder(folder))
        }
        _ => bail!("only the designer runs this. Read docs/testing.md first"),
    }
}
