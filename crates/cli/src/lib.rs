//! The targets that the `vb` command knows, and their rule files.
pub mod benchmark;
pub mod generate;
pub mod rule_files;
pub mod unseen;

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::{QUESTION_LIMIT, TargetModel};
use proofs::Versions;

/// ELF machine number of the first target. `llvm/README.md` reserves 16.
const FIRST_MACHINE_NUMBER: u16 = 0x7660;
const MACHINE_NUMBERS: usize = 16;

/// Every known target. The machine's name selects it, and its position gives
/// its ELF machine number.
pub fn targets() -> Vec<(Machine, Abi)> {
    let targets = targets_with_crates().into_iter();
    targets.map(|(_, machine, abi)| (machine, abi)).collect()
}

/// Every known target, after the name of the crate that describes it.
fn targets_with_crates() -> Vec<(&'static str, Machine, Abi)> {
    let mut targets = vec![
        ("isa-arm", isa_arm::machine(), isa_arm::abi::aapcs32()),
        ("isa-lanai", isa_lanai::machine(), isa_lanai::abi::abi()),
        ("isa-or1k", isa_or1k::machine(), isa_or1k::abi::abi()),
        ("isa-riscv", isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ];
    let toys = toy_isas::all().into_iter();
    targets.extend(toys.map(|(machine, abi)| ("toy-isas", machine, abi)));
    targets
}

/// What stored proofs about a target depend on.
pub fn versions(model: &TargetModel) -> Result<Versions> {
    let name = &model.machine.name;
    let targets = targets_with_crates().into_iter();
    let public = targets.map(|(source, machine, _)| (machine.name, source));
    let unseen = unseen::CRATES.iter();
    let mut all = public.chain(unseen.map(|(isa, source)| (isa.to_string(), *source)));
    let target = all.find(|(isa, _)| isa == name);
    let (_, source) = target.with_context(|| format!("unknown ISA {name}"))?;
    Versions::new(model, source).map_err(|error| anyhow!("{name}: {error}"))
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

#[cfg(test)]
mod tests {
    use std::any::type_name;

    use super::*;

    /// With the wrong crate, a change of an ISA's own crate would leave its proofs valid.
    #[test]
    fn every_target_names_its_own_crate() {
        // The compiler says which crate a function is from.
        fn crate_of<F>(_: &F) -> String {
            let name = type_name::<F>().split("::").next().unwrap();
            name.replace('_', "-")
        }
        fn one<F: Fn() -> Machine>(machine: F) -> (String, String) {
            (crate_of(&machine), machine().name)
        }
        let mut expected = vec![
            one(isa_arm::machine),
            one(isa_lanai::machine),
            one(isa_or1k::machine),
            one(isa_riscv::machine),
        ];
        let toys = toy_isas::all().into_iter();
        expected.extend(toys.map(|(machine, _)| (crate_of(&toy_isas::all), machine.name)));
        let targets = targets_with_crates().into_iter();
        let targets: Vec<_> = targets.map(|(name, m, _)| (name.into(), m.name)).collect();
        assert_eq!(targets, expected);
    }
}
