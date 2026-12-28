//! `vb model <isa>` prints what the generators know about a target.
use std::io::Write;

use anyhow::{Result, anyhow, bail};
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
        ["model", isa] => {
            let (machine, abi) = target(isa)?;
            let model = TargetModel::derive(&machine, &abi);
            let model = model.map_err(|error| anyhow!("{isa}: {error}"))?;
            write!(std::io::stdout(), "{model}")?;
            Ok(())
        }
        _ => bail!("usage: vb model <isa>"),
    }
}

fn target(name: &str) -> Result<(Machine, Abi)> {
    let mut targets = targets();
    let names: Vec<_> = targets.iter().map(|(m, _)| m.name.clone()).collect();
    match names.iter().position(|known| known == name) {
        Some(index) => Ok(targets.swap_remove(index)),
        None => bail!("unknown ISA {name}, expected one of: {}", names.join(", ")),
    }
}
