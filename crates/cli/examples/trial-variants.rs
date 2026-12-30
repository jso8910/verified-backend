//! Writes what `scripts/compare-trial.sh` compares: compilers with and without built-in
//! rules, for sets that differ from the hand-written one in one way.
//!
//!     trial-variants final SET DIRECTORY ISA...             targets with these rules
//!     trial-variants trial SET DIRECTORY ISA...             targets for trials
//!     trial-variants library SET DIRECTORY BUILD OUT ISA... libraries for these, as OUT/ID.so
//!     trial-variants again SET DIRECTORY BUILD OUT ISA...   LLVM must be built again for them
//!
//! `again` prints the ISAs whose set has a new pseudo-instruction, and checks that exactly
//! these are refused.
use std::{collections::BTreeSet, fs, path::Path};

use anyhow::{Error, Result, bail, ensure};
use cli::{rule_files::RuleSource, unseen::PUBLIC, with_model};
use emit::trial::{Outcome, Target, build};
use harness::missing;
use model::TargetModel;
use rules::{RuleSet, work_list::WorkList};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

const NOTE: &str = "UNPROVED: nothing has proved these rules. Use them only in tests.";

/// The set with this name:
///
/// - `few`: without one rule whose pseudo-instruction others have too, and without all
///   rules of another pseudo-instruction, if there are such.
/// - `turned`: the same in the opposite order.
/// - `required`: only what the work list requires of `few`.
/// - `known`: `few`, and the rule whose pseudo-instruction others have.
/// - `all`: all hand-written rules.
fn variant(model: &TargetModel, name: &str) -> Result<RuleSet> {
    let file = hand_written::rule_file(&model.machine.name);
    let source = RuleSource::for_tests(file.parent().unwrap(), false);
    let (all, _) = source.read(&PUBLIC, model)?;
    if name == "all" {
        return Ok(all);
    }
    let without = |names: &[String]| {
        let rules = all.rules.iter().filter(|rule| !names.contains(&rule.name));
        RuleSet {
            rules: rules.cloned().collect(),
        }
    };
    let pseudos =
        emit::pseudos(model, &all).map_err(|refusal| Error::msg(String::from(refusal)))?;
    let opcodes: BTreeSet<_> = pseudos.values().map(|pseudo| &pseudo.opcode).collect();
    let groups = opcodes.into_iter().map(|opcode| {
        let rules = pseudos
            .iter()
            .filter(|(_, pseudo)| pseudo.opcode == *opcode);
        rules.map(|(rule, _)| rule.clone()).collect::<Vec<_>>()
    });
    let groups: Vec<_> = groups.collect();
    // Without it, the compiler should still be able to compile programs.
    let can_miss = |names: &[String]| {
        let list = WorkList::new(model, &without(names));
        list.is_ok_and(|list| missing(&list).is_empty())
    };
    let one = |group: &Vec<String>| {
        let mut rules = group.iter().map(std::slice::from_ref);
        rules
            .find(|rule| can_miss(rule))
            .or(Some(&group[..1]))
            .map(<[_]>::to_vec)
    };
    let shared = groups.iter().find(|group| group.len() > 1).and_then(one);
    let others = || {
        let shared = shared.iter().flatten().next();
        groups
            .iter()
            .filter(move |group| shared.is_none_or(|rule| !group.contains(rule)))
    };
    let whole = others().find(|group| can_miss(group)).or(others().next());
    let whole = whole.cloned().unwrap_or_default();
    let few = without(&[shared.clone().unwrap_or_default(), whole.clone()].concat());
    Ok(match name {
        "few" => few,
        "turned" => RuleSet {
            rules: few.rules.into_iter().rev().collect(),
        },
        "required" => few.only_required(model).map_err(Error::msg)?,
        "known" => without(&whole),
        _ => bail!("no set is named {name}"),
    })
}

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let (command, set, directory, places, isas) = match &arguments[..] {
        [command @ ("final" | "trial"), set, directory, isas @ ..] => {
            (*command, set, directory, None, isas)
        }
        [
            command @ ("library" | "again"),
            set,
            directory,
            build,
            out,
            isas @ ..,
        ] => {
            fs::create_dir_all(out)?;
            (
                *command,
                set,
                directory,
                Some((build, Path::new(out))),
                isas,
            )
        }
        _ => bail!("expected a command, a set, folders and ISAs"),
    };
    for isa in isas {
        with_model(isa, |model, number| {
            let id = &model.names.id;
            let rules = variant(model, set)?;
            let directory = Path::new(directory).join(id);
            if command == "final" {
                let files = emit::emit(model, number, Some(&rules), NOTE).map_err(Error::msg)?;
                return Ok(emit::write(&directory, &files)?);
            }
            let target = Target::new(model, number, &rules, NOTE, &directory);
            let target = target.map_err(Error::msg)?;
            let Some((llvm, out)) = places else {
                return Ok(emit::write(&directory, &target.files)?);
            };
            let library = out.join(id).with_extension("so");
            let outcome = build(&target, &directory, Path::new(llvm), &library);
            match (command, outcome.map_err(Error::msg)?) {
                ("library", Outcome::BuildAgain(why)) => bail!("{isa}, {set}: {why}"),
                ("library", Outcome::Library(_)) => {}
                (_, outcome) => {
                    let old = variant(model, "few")?;
                    let count = |set| {
                        let pseudos = emit::pseudos(model, set);
                        let pseudos = pseudos.map_err(|refusal| Error::msg(String::from(refusal)));
                        let opcodes = pseudos?.into_values().map(|pseudo| pseudo.opcode);
                        Ok::<_, Error>(opcodes.collect::<BTreeSet<_>>().len())
                    };
                    let has_new = count(&rules)? > count(&old)?;
                    let is_refused = matches!(outcome, Outcome::BuildAgain(_));
                    ensure!(has_new == is_refused, "{isa}, {set}: {outcome:?}");
                    if has_new {
                        println!("{isa}: {outcome:?}");
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
