//! Asks the generated compiler what `crates/rules/tests/cheapest` asked the work list, with
//! the same rules and costs. `scripts/compare-costs.sh` runs it. Also compiles expressions
//! that reach a limit although each of their operations has a way, see [`LIMITS`].
//!
//!     compare-costs target CASES TARGET       writes a target for trials that knows the
//!                                             pseudo-instructions of all rules
//!     compare-costs run CASES TARGET BUILD OUT
//!
//! TARGET is the target's own folder, and BUILD the one of LLVM's build. Each line of CASES
//! has the costs of the instructions, the rules, a function and the expected answer.
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use anyhow::{Context, Error, Result, bail, ensure};
use emit::{
    names,
    trial::{Outcome, Target, build},
};
use model::TargetModel;
use programs::{limited, output_of};
use rules::{RuleSet, stack_pointer::StackPointer};

#[path = "../../../tests/expressions.rs"]
mod expressions;
#[path = "../../../tests/hand_written.rs"]
mod hand_written;

const NOTE: &str = "UNPROVED: nothing has proved these rules. Use them only in tests.";
const NUMBER: u16 = 0xbeef;
/// Compilers that run at the same time.
const THREADS: usize = 6;

/// Right rules to add to the hand-written ones of toymin, and an expression that reaches a
/// limit with them: 20 rewrites inside each other, and 1,000,000 steps. The compiler must
/// select its operations one by one then.
const LIMITS: [(&str, &str); 2] = [
    (
        // Up to seven for one operation.
        "
rewrite abs
  (abs $a)
  (maxs $a (sub 0 $a))

rewrite maxs
  (maxs $a $b)
  (xor (mins (xor $a -1) (xor $b -1)) -1)

rewrite mins
  (mins $a $b)
  (xor (minu (xor $a -0x80000000) (xor $b -0x80000000)) -0x80000000)

rewrite minu
  (minu $a $b)
  (xor (maxu (xor $a -1) (xor $b -1)) -1)

rewrite maxu
  (maxu $a $b)
  (add (subsatu $a $b) $b)

rewrite subsatu
  (subsatu $a $b)
  (sub (select (ltu $a $b) $b $a) $b)

rewrite select_ltu
  (select (ltu $a $b) $x $y)
  (xor $y (and (xor $x $y) (sub 0 (ltu $a $b))))
",
        "    %0:gpr(s32) = COPY $REGISTER
    %1:gpr(s32) = COPY $REGISTER
    %2:gpr(s32) = COPY $REGISTER
    %3:gpr(s32) = COPY $REGISTER
    %4:gpr(s32) = COPY $REGISTER
    %5:gpr(s32) = G_ABS %0
    %6:gpr(s32) = G_SMAX %5, %1
    %7:gpr(s32) = G_SMIN %6, %2
    %8:gpr(s32) = G_SMAX %7, %3
    %9:gpr(s32) = G_SMIN %8, %4
    $REGISTER = COPY %9(s32)
",
    ),
    (
        // These only change the constant, to about a million others.
        "
rewrite add_256
  (sext8 (xor $a #c))
  (sext8 (xor $a #(c + 256)))

rewrite times_257
  (sext8 (xor $a #c))
  (sext8 (xor $a #(c * 257)))
",
        "    %0:gpr(s32) = COPY $REGISTER
    %1:gpr(s32) = COPY $REGISTER
    %2:gpr(s32) = G_CONSTANT i32 1000
    %3:gpr(s32) = G_XOR %0, %2
    %4:gpr(s32) = G_SEXT_INREG %3, 8
    %5:gpr(s32) = G_SEXT_INREG %1, 8
    %6:gpr(s32) = G_ADD %4, %5
    $REGISTER = COPY %6(s32)
",
    ),
];

/// The rules and the expression of each of [`LIMITS`].
fn limits() -> Result<Vec<(Rules, String)>> {
    let usual = fs::read_to_string(hand_written::rule_file("toymin"))?;
    let all = LIMITS.iter();
    Ok(all
        .map(|(rules, function)| ((vec![], format!("{rules}\n{usual}")), (*function).into()))
        .collect())
}

/// The costs of the instructions and the rules.
type Rules = (expressions::InstructionCosts, String);

/// The functions and the expected answers for the same rules.
fn read(file: &str) -> Result<Vec<(Rules, Vec<(String, String)>)>> {
    let mut all = BTreeMap::<Rules, Vec<_>>::new();
    for line in fs::read_to_string(file)?.lines() {
        let (costs, rules, function, expected): expressions::Asked = serde_json::from_str(line)?;
        all.entry((costs, rules))
            .or_default()
            .push((function, expected));
    }
    Ok(all.into_iter().collect())
}

/// The target for these rules. The costs change only the table of the rules.
fn target(rules: &Rules, directory: &Path) -> Result<(Target, String, String)> {
    let (costs, text) = rules;
    let mut machine = toy_isas::toymin::machine();
    let abi = toy_isas::toymin::abi();
    let as_built = TargetModel::derive(&machine, &abi).map_err(Error::msg)?;
    let new = |model: &TargetModel| {
        let rules = RuleSet::parse(model, text);
        let mut rules = rules.map_err(|error| Error::msg(format!("{error}")))?;
        for rule in &mut rules.rules {
            // Nothing runs, so the answer of the prover does not matter.
            rule.moves_sp = Some(StackPointer::Unknown);
        }
        Target::new(model, NUMBER, &rules, NOTE, directory).map_err(Error::msg)
    };
    let built = new(&as_built)?;
    expressions::set_costs(&mut machine, costs);
    let model = TargetModel::derive(&machine, &abi).map_err(Error::msg)?;
    let mut registers = model.abi.registers.roles.iter();
    let register = registers.find(|role| model.is_allocatable(role.register));
    let register = names::register(register.context("no register")?);
    let target = new(&model)?.for_compiler_of(built);
    Ok((target, model.names.triple.clone(), register))
}

/// Selects the instructions of functions with these rules. Returns the file with the
/// functions, the result and the errors.
fn select(
    name: &str,
    rules: &Rules,
    functions: impl Iterator<Item = String>,
    [directory, llvm, out]: [&Path; 3],
) -> Result<(String, String, String)> {
    let (target, triple, register) = target(rules, directory)?;
    let out = out.join(name);
    fs::create_dir_all(&out)?;
    let library = out.join("rules.so");
    let library = match build(&target, directory, llvm, &library).map_err(Error::msg)? {
        Outcome::Library(library) => library,
        Outcome::BuildAgain(why) => bail!("{why}"),
    };
    let input = out.join("functions.mir");
    fs::write(&input, expressions::module(functions, &register))?;
    let mut command = limited(&llvm.join("bin/llc"), SECONDS);
    command.args(expressions::options(&triple));
    command.arg(format!("-mtriple={triple}"));
    command.arg(format!("-{triple}-rules={}", library.path().display()));
    command.args(["-o", "-"]).arg(&input);
    let run = output_of(&mut command, SECONDS).map_err(Error::msg)?;
    let errors = String::from_utf8(run.stderr)?;
    let input = input.display().to_string();
    ensure!(run.status.success(), "{input}: {errors}");
    Ok((input, String::from_utf8(run.stdout)?, errors))
}

/// Gives a text for each answer of the compiler that is not the expected one, and the most
/// steps.
fn compare(
    index: usize,
    (rules, functions): &(Rules, Vec<(String, String)>),
    places: [&Path; 3],
) -> Result<(Vec<String>, usize)> {
    let bodies = functions.iter().map(|(function, _)| function.clone());
    let (input, _, errors) = select(&index.to_string(), rules, bodies, places)?;
    let costs = expressions::costs(&errors);
    let mut wrong = vec![];
    let mut most = 0;
    for (place, (function, expected)) in functions.iter().enumerate() {
        let name = format!("f{place}");
        let answer = costs.get(&*name);
        let (found, steps) = answer.with_context(|| format!("{input}: no answer for {name}"))?;
        most = most.max(*steps);
        if found != expected {
            wrong.push(format!(
                "{input}, {name}\ncompiler: {found}\nwork list: {expected}\n{function}\n{:?}\n{}",
                rules.0, rules.1
            ));
        }
    }
    Ok((wrong, most))
}

/// The compiler must find no way for the whole expressions of [`LIMITS`], and still select
/// all of their operations.
fn check_limits(places: [&Path; 3]) -> Result<()> {
    for (index, (rules, function)) in limits()?.iter().enumerate() {
        let name = format!("limit{index}");
        let (input, output, errors) = select(&name, rules, [function.clone()].into_iter(), places)?;
        let found = expressions::costs(&errors);
        let (found, steps) = found.get("f0").context("no answer")?;
        ensure!(found.is_empty(), "{input} reaches no limit: {found}");
        ensure!(!output.contains(" G_"), "{input} is not selected: {output}");
        println!("{input} has no way in {steps} steps, but its operations have one");
    }
    Ok(())
}

const SECONDS: u32 = 120;

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["target", cases, directory] => {
            // Each one keeps the pseudo-instructions of those before it.
            let sets = read(cases)?.into_iter().map(|(rules, _)| rules);
            for rules in sets.chain(limits()?.into_iter().map(|(rules, _)| rules)) {
                let (target, ..) = target(&rules, Path::new(directory))?;
                emit::write(Path::new(directory), &target.files)?;
            }
        }
        ["run", cases, directory, llvm, out] => {
            let sets = read(cases)?;
            let places = [directory, llvm, out].map(Path::new);
            check_limits(places)?;
            let next = AtomicUsize::new(0);
            let work = || {
                let mut found = vec![];
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(set) = sets.get(index) else {
                        return found;
                    };
                    found.push(compare(index, set, places));
                }
            };
            let all = thread::scope(|scope| {
                let threads: Vec<_> = (0..THREADS).map(|_| scope.spawn(work)).collect();
                let all = threads.into_iter().map(|thread| thread.join().unwrap());
                all.flatten().collect::<Result<Vec<_>>>()
            })?;
            let functions: usize = sets.iter().map(|(_, functions)| functions.len()).sum();
            let steps = all.iter().map(|(_, steps)| steps).max();
            let wrong: Vec<_> = all.iter().flat_map(|(wrong, _)| wrong).collect();
            for text in &wrong {
                println!("{text}\n");
            }
            println!(
                "{functions} expressions with {} sets of rules, in at most {} steps: {} differ",
                sets.len(),
                steps.context("no cases")?,
                wrong.len()
            );
            ensure!(wrong.is_empty(), "the searches differ");
        }
        _ => bail!("expected `target` or `run`, and files"),
    }
    Ok(())
}
