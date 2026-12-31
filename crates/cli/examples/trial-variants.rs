//! Writes what `scripts/compare-trial.sh` compares: compilers with and without built-in
//! rules, for sets that differ from the hand-written one in one way.
//!
//!     trial-variants choose NAMES ISA...            which rules the sets leave out
//!     trial-variants final NAMES SET TARGETS ISA... targets with these rules
//!     trial-variants trial NAMES SET TARGETS ISA... targets for trials
//!     trial-variants library NAMES SET TARGETS BUILD OUT ISA...
//!                                                   libraries for these, as OUT/ID.so
//!     trial-variants again NAMES SET TARGETS BUILD OUT ISA...
//!                                                   LLVM must be built again for them
//!
//! `choose` takes long, so it writes its answer to the folder NAMES once. `again` prints
//! the ISAs whose set has a new pseudo-instruction, and checks that exactly these are
//! refused.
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
///   rules of another pseudo-instruction, as far as programs still compile.
/// - `turned`: the same in the opposite order.
/// - `required`: only what the work list requires of `few`.
/// - `known`: `few`, and the rule whose pseudo-instruction others have.
/// - `all`: all hand-written rules.
fn variant(model: &TargetModel, names: &Path, name: &str) -> Result<RuleSet> {
    let all = all_rules(model)?;
    let text = fs::read_to_string(names.join(&model.names.id))?;
    let [shared, whole]: [Vec<String>; 2] = serde_json::from_str(&text)?;
    let few = without(&all, &[&shared[..], &whole].concat());
    Ok(match name {
        "all" => all,
        "few" => few,
        "turned" => RuleSet {
            rules: few.rules.into_iter().rev().collect(),
        },
        "required" => few.only_required(model).map_err(Error::msg)?,
        "known" => without(&all, &whole),
        _ => bail!("no set is named {name}"),
    })
}

fn all_rules(model: &TargetModel) -> Result<RuleSet> {
    let file = hand_written::rule_file(&model.machine.name);
    let source = RuleSource::for_tests(file.parent().unwrap(), false);
    Ok(source.read(&PUBLIC, model)?.0)
}

fn without(set: &RuleSet, names: &[String]) -> RuleSet {
    let rules = set.rules.iter().filter(|rule| !names.contains(&rule.name));
    RuleSet {
        rules: rules.cloned().collect(),
    }
}

/// The rule that `known` has and `few` does not, and those that only `all` has. A list is
/// empty if every choice would leave a required entry of the work list open.
fn choose(model: &TargetModel) -> Result<[Vec<String>; 2]> {
    let all = all_rules(model)?;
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
    let can_miss = |names: &[String]| {
        let list = WorkList::new(model, &without(&all, names));
        list.is_ok_and(|list| missing(&list).is_empty())
    };
    let mut shared = groups.iter().filter(|group| group.len() > 1).flatten();
    let shared = shared.find(|rule| can_miss(std::slice::from_ref(rule)));
    let shared: Vec<_> = shared.into_iter().cloned().collect();
    let mut others = groups
        .into_iter()
        .filter(|group| shared.iter().all(|rule| !group.contains(rule)));
    let whole = others.find(|group| can_miss(&[&shared[..], group].concat()));
    Ok([shared, whole.unwrap_or_default()])
}

fn choose_all(names: &Path, isas: &[&str]) -> Result<()> {
    fs::create_dir_all(names)?;
    for isa in isas {
        with_model(isa, |model, _| {
            let [shared, whole] = choose(model)?;
            println!("{isa}: only `known` and `all` have {shared:?}, only `all` has {whole:?}");
            let text = serde_json::to_string(&[shared, whole])?;
            Ok(fs::write(names.join(&model.names.id), text)?)
        })?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let (command, names, set, directory, places, isas) = match &arguments[..] {
        ["choose", names, isas @ ..] => return choose_all(Path::new(names), isas),
        [
            command @ ("final" | "trial"),
            names,
            set,
            directory,
            isas @ ..,
        ] => (*command, names, set, directory, None, isas),
        [
            command @ ("library" | "again"),
            names,
            set,
            directory,
            build,
            out,
            isas @ ..,
        ] => {
            fs::create_dir_all(out)?;
            let places = Some((build, Path::new(out)));
            (*command, names, set, directory, places, isas)
        }
        _ => bail!("expected a command, a set, folders and ISAs"),
    };
    for isa in isas {
        with_model(isa, |model, number| {
            let id = &model.names.id;
            let rules = variant(model, Path::new(names), set)?;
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
                    let old = variant(model, Path::new(names), "few")?;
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
