//! Writes the target of [`test_rules::ISA`] with the rules of [`test_rules`] into a
//! directory, for `scripts/e2e.sh ISA mc`.
#[path = "random_number.rs"]
mod random_number;
#[path = "test_rules.rs"]
mod test_rules;

use std::path::Path;

use anyhow::{Context, Error};

fn main() -> anyhow::Result<()> {
    let directory = std::env::args().nth(1).context("expected a directory")?;
    cli::with_model(test_rules::ISA, |model, machine_number| {
        let (set, _) = test_rules::all_rules(model);
        let files = emit::emit(model, machine_number, Some(&set)).map_err(Error::msg)?;
        emit::write(&Path::new(&directory).join(&model.names.id), &files)?;
        Ok(())
    })
}
