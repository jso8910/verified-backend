//! The targets that the `vb` command knows.
pub mod unseen;

use std::time::Duration;

use anyhow::{Result, anyhow, bail, ensure};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::{QUESTION_LIMIT, TargetModel};

/// ELF machine number of the first target. `llvm/README.md` reserves 16.
const FIRST_MACHINE_NUMBER: u16 = 0x7660;
const MACHINE_NUMBERS: usize = 16;

/// Every known target. The machine's name selects it, and its position gives
/// its ELF machine number.
pub fn targets() -> Vec<(Machine, Abi)> {
    let mut targets = vec![
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ];
    targets.extend(toy_isas::all());
    targets
}

/// Calls `action` with the target's model and its ELF machine number.
pub fn with_model<T>(isa: &str, action: impl FnOnce(&TargetModel, u16) -> Result<T>) -> Result<T> {
    with_model_within(isa, QUESTION_LIMIT, action)
}

/// With another limit for each question to the solver.
pub fn with_model_within<T>(
    isa: &str,
    question_limit: Duration,
    action: impl FnOnce(&TargetModel, u16) -> Result<T>,
) -> Result<T> {
    let (index, machine, abi) = find_public(isa)?;
    use_model(isa, index, machine, abi, question_limit, action)
}

/// A public target and its position. The error for another name lists the public ones.
pub fn find_public(isa: &str) -> Result<(usize, Machine, Abi)> {
    unseen::require_public(isa)?;
    let mut targets = targets();
    let mut names = targets.iter().map(|(machine, _)| machine.name.as_str());
    let Some(index) = names.position(|known| known == isa) else {
        let names: Vec<_> = targets.iter().map(|(m, _)| m.name.as_str()).collect();
        bail!("unknown ISA {isa}, expected one of: {}", names.join(", "));
    };
    let (machine, abi) = targets.swap_remove(index);
    Ok((index, machine, abi))
}

fn use_model<T>(
    isa: &str,
    index: usize,
    machine: Machine,
    abi: Abi,
    question_limit: Duration,
    action: impl FnOnce(&TargetModel, u16) -> Result<T>,
) -> Result<T> {
    ensure!(
        index < MACHINE_NUMBERS,
        "no machine number is left for {isa}"
    );
    let number = FIRST_MACHINE_NUMBER + u16::try_from(index)?;
    let model = TargetModel::derive_within(&machine, &abi, question_limit);
    action(&model.map_err(|error| anyhow!("{isa}: {error}"))?, number)
}
