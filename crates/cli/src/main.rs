//! `vb model <isa>` prints what the generators know about a target.
//! `vb check-rules <isa> <file>` tests hand-written rules on random inputs.
//! `vb generate <directory> <isa>...` writes LLVM targets.
use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result, anyhow, bail};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;
use rules::RuleSet;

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
        ["check-rules", isa, file] => with_model(isa, |model| {
            let text = fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
            check_rules(model, &text).map_err(|error| anyhow!("{file}: {error}"))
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
        _ => bail!(
            "usage: vb model <isa>\n       \
             vb check-rules <isa> <file>\n       \
             vb generate <directory> <isa>..."
        ),
    }
}

/// Tests every rule on random inputs, and lists what the rules do not cover.
fn check_rules(model: &TargetModel, text: &str) -> Result<(), String> {
    let set = RuleSet::parse(model, text)?;
    let mut problems = vec![];
    for rule in &set.rules {
        let result = rules::test::test(model, rule, 1000);
        problems.extend(result.err().map(|error| format!("{}: {error}", rule.name)));
    }
    let missing = set.missing(model)?;
    problems.extend(missing.iter().map(|need| format!("no rule covers {need}")));
    match problems.is_empty() {
        true => println!(
            "{} rules passed random tests. None is proved.",
            set.rules.len()
        ),
        false => return Err(problems.join("\n")),
    }
    Ok(())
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
