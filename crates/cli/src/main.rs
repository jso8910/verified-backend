//! `vb model <isa>` prints what the generators know about a target.
use std::io::Write;

use anyhow::{Result, anyhow, bail};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;

type Build = fn() -> (Machine, Abi);

/// Every known ISA with its ABI.
const TARGETS: &[(&str, Build)] = &[
    ("or1k", || (isa_or1k::machine(), isa_or1k::abi::abi())),
    ("rv32im", || (isa_riscv::machine(), isa_riscv::abi::ilp32())),
];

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
    let Some((_, build)) = TARGETS.iter().find(|(known, _)| *known == name) else {
        let known: Vec<_> = TARGETS.iter().map(|(known, _)| *known).collect();
        bail!("unknown ISA {name}, expected one of: {}", known.join(", "));
    };
    Ok(build())
}
