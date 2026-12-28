//! `vb model <isa>` prints what the generators know about a target.
//! `vb generate <directory> <isa>...` writes LLVM targets.
use std::{io::Write, path::Path};

use anyhow::{Context, Result, anyhow, bail};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;

/// Every known target. The machine's name selects it.
fn targets() -> Vec<(Machine, Abi)> {
    let mut targets = vec![
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ];
    targets.extend(toy_isas::all());
    targets
}

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["model", isa] => with_model(isa, |model| {
            write!(std::io::stdout(), "{model}")?;
            Ok(())
        }),
        ["generate", directory, ref isas @ ..] if !isas.is_empty() => {
            for isa in isas {
                with_model(isa, |model| {
                    let files = emit::emit(model).map_err(|error| anyhow!("{isa}: {error}"))?;
                    let directory = Path::new(directory).join(&model.names.id);
                    emit::write(&directory, &files)
                        .with_context(|| format!("cannot write {}", directory.display()))
                })?;
            }
            Ok(())
        }
        _ => bail!("usage: vb model <isa>\n       vb generate <directory> <isa>..."),
    }
}

fn with_model(isa: &str, action: impl FnOnce(&TargetModel) -> Result<()>) -> Result<()> {
    let (machine, abi) = target(isa)?;
    let model = TargetModel::derive(&machine, &abi);
    action(&model.map_err(|error| anyhow!("{isa}: {error}"))?)
}

fn target(name: &str) -> Result<(Machine, Abi)> {
    let mut targets = targets();
    let names: Vec<_> = targets.iter().map(|(m, _)| m.name.clone()).collect();
    match names.iter().position(|known| known == name) {
        Some(index) => Ok(targets.swap_remove(index)),
        None => bail!("unknown ISA {name}, expected one of: {}", names.join(", ")),
    }
}
