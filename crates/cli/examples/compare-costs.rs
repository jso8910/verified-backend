//! Asks the generated compiler what `crates/rules/tests/cheapest` asked the work list, with
//! the same rules and costs. `scripts/compare-costs.sh` runs it. Also compiles expressions
//! that reach a limit or write the stack pointer, see [`SPECIAL`].
//!
//!     compare-costs target CASES TARGETS      writes a target for trials for each ISA of
//!                                             CASES, which knows the pseudo-instructions of
//!                                             all its rules
//!     compare-costs run CASES TARGETS BUILD OUT
//!
//! TARGETS has a folder for each target, and BUILD is the one of LLVM's build. Each line of
//! CASES has the ISA, the costs of the instructions, the rules, a function and the expected
//! answer.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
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
/// The ELF machine number of the first target. The others have the next ones.
const NUMBER: u16 = 0xbe00;
/// Compilers that run at the same time.
const THREADS: usize = 6;

/// So many steps are allowed to compare the searches at a limit.
const FEW_STEPS: [usize; 3] = [5, 20, 80];

/// So many steps are enough for every expression of the tests. If the search did not remember
/// answers inside circles, those of `circles.rs` would need more.
const ENOUGH_STEPS: usize = 20_000;

/// The only rules whose result may be the stack pointer, see [`SPECIAL`].
const FOR_SP: [&str; 2] = ["copy_select", "copy_sp"];

/// Right rules to add to the hand-written ones of toymin, an expression, and the way that the
/// compiler must find. If there is none, it must select the operations one by one. The first
/// four reach a limit: 20 rewrites inside each other, 1,000,000 steps twice, and 200 operations
/// inside each other. The last one writes the stack pointer.
const SPECIAL: [(&str, &str, &str); 5] = [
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
  (xor (addsatu (xor $a -1) $b) -1)

rewrite addsatu
  (addsatu $a $b)
  (or (add $a $b) (sub 0 (ltu (add $a $b) $b)))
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
        "",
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
        "6 0 0 24 0 xor_constant shl_constant shrs_constant shl_constant shrs_constant add",
    ),
    (
        // These follow each other in many orders. The rule for `add` comes after them, because
        // a rewrite costs nothing itself.
        "
rewrite sub_add
  (sub $a $b)
  (add (add $a (xor $b -1)) 1)

rewrite add_sub
  (add $a $b)
  (sub $a (sub 0 $b))

",
        "    %0:gpr(s32) = COPY $REGISTER
    %1:gpr(s32) = COPY $REGISTER
    %2:gpr(s32) = G_ADD %0, %1
    $REGISTER = COPY %2(s32)
",
        "1 0 0 4 0 add",
    ),
    (
        // Every rewrite puts 20 more operations around the first operand.
        "
rewrite deeper
  (sub $a $b)
  (sub (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor (xor $a 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) 1) $b)

",
        "    %0:gpr(s32) = COPY $REGISTER
    %1:gpr(s32) = COPY $REGISTER
    %2:gpr(s32) = G_SUB %0, %1
    $REGISTER = COPY %2(s32)
",
        "1 0 0 4 0 sub",
    ),
    (
        // A branch for the `select` is cheaper, but it cannot write a certain register.
        "
rewrite copy_select
  (copy $a)
  (select (eq $a 0) 0 $a)

select copy_sp
  (copy $a)
  ADDI rd=$t ra=$a imm=0
  ADDI rd=$u ra=$t imm=0
  ADDI rd=$v ra=$u imm=0
  ADDI rd=$w ra=$v imm=0
  ADDI rd=$x ra=$w imm=0
  ADDI rd=$y ra=$x imm=0
  ADDI rd=$z ra=$y imm=0
  ADDI rd=$p ra=$z imm=0
  ADDI rd=$q ra=$p imm=0
  ADDI rd=$r ra=$q imm=0
  ADDI rd=$dst ra=$r imm=0

",
        "    %0:gpr(s32) = COPY $REGISTER
    $r_r14 = COPY %0(s32)
",
        "11 0 0 44 0 copy_sp",
    ),
];

/// The rules, the expression and the way of each of [`SPECIAL`].
fn special() -> Result<Vec<(Rules, String, &'static str)>> {
    let usual = fs::read_to_string(hand_written::rule_file("toymin"))?;
    let all = SPECIAL.iter();
    Ok(all
        .map(|(rules, function, way)| {
            let rules = ("toymin".into(), vec![], format!("{rules}\n{usual}"));
            (rules, (*function).into(), *way)
        })
        .collect())
}

/// The ISA, the costs of the instructions and the rules.
type Rules = (String, expressions::InstructionCosts, String);

/// The functions and the expected answers for the same rules.
type Questions = (Rules, Vec<(String, expressions::Expected)>);

fn read(file: &str) -> Result<Vec<Questions>> {
    let mut all = BTreeMap::<Rules, Vec<_>>::new();
    for line in fs::read_to_string(file)?.lines() {
        let (isa, costs, rules, function, expected): expressions::Asked =
            serde_json::from_str(line)?;
        all.entry((isa, costs, rules))
            .or_default()
            .push((function, expected));
    }
    Ok(all.into_iter().collect())
}

/// A target, and what is needed to use it.
struct Built {
    target: Target,
    /// Its own folder.
    directory: PathBuf,
    triple: String,
    /// One that LLVM allocates.
    register: String,
}

/// The target for these rules. The costs change only the table of the rules.
fn target(rules: &Rules, targets: &Path) -> Result<Built> {
    let (isa, costs, text) = rules;
    let (index, mut machine, abi) = cli::find_public(isa)?;
    let number = NUMBER + u16::try_from(index)?;
    let as_built = TargetModel::derive(&machine, &abi).map_err(Error::msg)?;
    let directory = targets.join(&as_built.names.id);
    let new = |model: &TargetModel| {
        let rules = RuleSet::parse(model, text);
        let mut rules = rules.map_err(|error| Error::msg(format!("{error}")))?;
        for rule in &mut rules.rules {
            // Nothing runs, so the answer of the prover does not matter.
            rule.moves_sp = Some(match FOR_SP.contains(&&*rule.name) {
                true => StackPointer::May,
                false => StackPointer::Unknown,
            });
        }
        Target::new(model, number, &rules, NOTE, &directory).map_err(Error::msg)
    };
    let built = new(&as_built)?;
    expressions::set_costs(&mut machine, costs);
    let model = TargetModel::derive(&machine, &abi).map_err(Error::msg)?;
    let mut registers = model.abi.registers.roles.iter();
    let register = registers.find(|role| model.is_allocatable(role.register));
    let register = names::register(register.context("no register")?);
    Ok(Built {
        target: new(&model)?.for_compiler_of(built),
        triple: model.names.triple.clone(),
        directory,
        register,
    })
}

/// Functions, and a compiler with the rules for them.
struct Trial<'a> {
    llvm: &'a Path,
    library: PathBuf,
    triple: String,
    input: PathBuf,
}

impl<'a> Trial<'a> {
    fn new(
        name: &str,
        rules: &Rules,
        functions: impl Iterator<Item = String>,
        [targets, llvm, out]: [&'a Path; 3],
    ) -> Result<Self> {
        let built = target(rules, targets)?;
        let out = out.join(name);
        fs::create_dir_all(&out)?;
        let library = out.join("rules.so");
        let library =
            match build(&built.target, &built.directory, llvm, &library).map_err(Error::msg)? {
                Outcome::Library(library) => library.path().to_owned(),
                Outcome::BuildAgain(why) => bail!("{why}"),
            };
        let input = out.join("functions.mir");
        fs::write(&input, expressions::module(functions, &built.register))?;
        Ok(Self {
            llvm,
            library,
            triple: built.triple,
            input,
        })
    }

    /// Selects the instructions. Returns the result and what the search prints.
    fn select(&self, option: Option<String>) -> Result<(String, String)> {
        let triple = &self.triple;
        let mut command = limited(&self.llvm.join("bin/llc"), SECONDS);
        command.args(expressions::options(triple)).args(option);
        command.arg(format!("-mtriple={triple}"));
        command.arg(format!("-{triple}-rules={}", self.library.display()));
        command.args(["-o", "-"]).arg(&self.input);
        let run = output_of(&mut command, SECONDS).map_err(Error::msg)?;
        let errors = String::from_utf8(run.stderr)?;
        ensure!(run.status.success(), "{}: {errors}", self.input.display());
        Ok((String::from_utf8(run.stdout)?, errors))
    }
}

/// What came out for one set of rules.
#[derive(Default)]
struct Compared {
    /// A text for each answer of the compiler that is not the expected one.
    wrong: Vec<String>,
    /// The most steps.
    steps: usize,
    /// For each of [`FEW_STEPS`]: how many expressions reach this limit, and for how many of
    /// them the first search does not win.
    limited: [[usize; 2]; FEW_STEPS.len()],
}

fn compare(index: usize, (rules, functions): &Questions, places: [&Path; 3]) -> Result<Compared> {
    let bodies = functions.iter().map(|(function, _)| function.clone());
    let trial = Trial::new(&index.to_string(), rules, bodies, places)?;
    let input = trial.input.display();
    let all = expressions::all_options(&trial.triple).map(|option| trial.select(option));
    let all: Vec<_> = all.into_iter().collect::<Result<_>>()?;
    let all: Vec<_> = all.iter().map(|(_, e)| expressions::costs(e)).collect();
    let mut compared = Compared::default();
    let mut answers = vec![];
    for (place, (function, expected)) in functions.iter().enumerate() {
        let name = format!("f{place}");
        let found = all.iter().map(|costs| costs.get(&*name).copied());
        let found: Option<Vec<_>> = found.collect();
        let found = found.with_context(|| format!("{input}: no answer for {name}"))?;
        compared.steps = compared.steps.max(found[0].steps);
        for (search, (found, expected)) in found.iter().zip(expected).enumerate() {
            if found.way != expected {
                compared.wrong.push(format!(
                    "{input}, {name}, search {search}\ncompiler: {}\nwork list: {expected}\n\
                     {function}\n{:?}\n{}",
                    found.way, rules.1, rules.2
                ));
            }
        }
        answers.push(<[_; 4]>::try_from(found).expect("one for each search"));
    }
    for (most, count) in FEW_STEPS.into_iter().zip(&mut compared.limited) {
        let option = format!("-{}-test-cost-steps={most}", trial.triple);
        let (_, errors) = trial.select(Some(option))?;
        let limited = expressions::costs(&errors);
        for (place, all) in answers.iter().enumerate() {
            let found = limited.get(&*format!("f{place}")).context("no answer")?;
            expressions::check_limited_steps(most, *found, *all);
            count[0] += usize::from(found.steps > most);
            count[1] += usize::from(found.again.is_some());
        }
    }
    Ok(compared)
}

/// The compiler must find the ways of [`SPECIAL`], and always select everything.
fn check_special(places: [&Path; 3]) -> Result<()> {
    for (index, (rules, function, way)) in special()?.iter().enumerate() {
        let name = format!("special{index}");
        let trial = Trial::new(&name, rules, [function.clone()].into_iter(), places)?;
        let input = trial.input.display();
        let (output, errors) = trial.select(None)?;
        let found = expressions::costs(&errors);
        let found = found.get("f0").context("no answer")?;
        ensure!(found.way == *way, "{input}: {found:?}");
        ensure!(!output.contains(" G_"), "{input} is not selected: {output}");
        println!("{input} is selected: {found:?}");
    }
    Ok(())
}

const SECONDS: u32 = 120;

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["target", cases, targets] => {
            // Each one keeps the pseudo-instructions of those before it.
            let sets = read(cases)?.into_iter().map(|(rules, _)| rules);
            for rules in sets.chain(special()?.into_iter().map(|(rules, ..)| rules)) {
                let built = target(&rules, Path::new(targets))?;
                emit::write(&built.directory, &built.target.files)?;
            }
        }
        ["run", cases, targets, llvm, out] => {
            let sets = read(cases)?;
            let places = [targets, llvm, out].map(Path::new);
            check_special(places)?;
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
            let steps = all.iter().map(|compared| compared.steps).max();
            let steps = steps.context("no cases")?;
            let wrong: Vec<_> = all.iter().flat_map(|compared| &compared.wrong).collect();
            for (index, most) in FEW_STEPS.iter().enumerate() {
                let sum = |which: usize| -> usize {
                    let counts = all.iter().map(|compared| compared.limited[index][which]);
                    counts.sum()
                };
                println!(
                    "with {most} steps, {} expressions reach the limit, and for {} the second \
                     search or a later one wins",
                    sum(0),
                    sum(1)
                );
            }
            for text in &wrong {
                println!("{text}\n");
            }
            println!(
                "{functions} expressions with {} sets of rules, in at most {} steps: {} differ",
                sets.len(),
                steps,
                wrong.len()
            );
            ensure!(wrong.is_empty(), "the searches differ");
            ensure!(
                steps <= ENOUGH_STEPS,
                "a search needs more than {ENOUGH_STEPS} steps"
            );
        }
        _ => bail!("expected `target` or `run`, and files"),
    }
    Ok(())
}
