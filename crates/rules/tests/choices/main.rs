//! Whether the prover sees every choice of registers that the compiler may make.
//!
//! Each short rule for `toytiny` runs with every choice of registers and all inputs.
//! Which choices there are is in `docs/register-choices.md`, and does not come from
//! the prover. If the prover calls a rule proved, each of these runs must be right.
//! So this can find mistakes of a kind that nobody knows yet.
#[path = "../common/mod.rs"]
mod common;
mod programs;
mod runs;

use std::{
    cell::Cell,
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use model::TargetModel;
use prover::{Answer, NEVER};
use rules::{
    Place, RuleSet,
    choices::{Compiler, SameName},
    registers::never_changing,
};
use toy_isas::toytiny;

use common::{RUNS, is_refused_by_tester};
use programs::{Domain, Program, Size, Term};
use runs::{Cpu, Every, Mistake, Runs, show_all};

/// For one proof. They take milliseconds.
const LIMIT: Duration = Duration::from_secs(60);

/// How often the test says how far it is.
const PROGRESS: usize = 10_000;

/// What is true about a rule, whatever the prover says.
enum Truth {
    Right,
    /// Only with new registers for each instruction, and the generator makes a
    /// pseudo-instruction of the rule. So no program is wrong today.
    WrongIfSeparate(Mistake),
    Wrong(Mistake),
}

/// Runs a rule for all inputs in its domain.
fn truth(runs: &Runs, program: &Program, term: &Term, domain: Domain) -> Truth {
    if !runs.can_name_fixed() {
        return Truth::Wrong("an operand cannot name a register of the rule".into());
    }
    let inputs = program.inputs();
    let stays_together = runs.compiler.stays_together();
    let mut only_separate = None;
    for number in 0..1u32 << (2 * inputs.len()) {
        let index = |name: &str| inputs.iter().position(|input| *input == name);
        let leaf = |name: &str| number >> (2 * index(name).expect("it is an input")) & 3;
        if !domain.contains(&leaf) {
            continue;
        }
        let expected = term.value(&leaf);
        let places = inputs
            .iter()
            .map(|name| (place(runs.cpu.model, name), leaf(name)));
        // An operand can also be in a register that always holds the same number.
        let constants = never_changing(runs.cpu.model);
        let constants = constants.map(|(register, value)| (Place::Fixed(register), value));
        let places: Vec<_> = places.chain(constants).collect();
        let describe = |mistake: Mistake| {
            let inputs: Vec<_> = inputs
                .iter()
                .map(|i| format!("{i} = {}", leaf(i)))
                .collect();
            format!("{mistake}, for {}", inputs.join(", "))
        };
        if let Some(mistake) = runs.whole(&places, expected) {
            return Truth::Wrong(describe(mistake));
        }
        if only_separate.is_none()
            && let Some(mistake) = runs.separate(&places, expected)
        {
            let mistake = describe(mistake);
            if !stays_together {
                return Truth::Wrong(mistake);
            }
            only_separate = Some(mistake);
        }
    }
    only_separate.map_or(Truth::Right, Truth::WrongIfSeparate)
}

fn place(model: &TargetModel, name: &str) -> Place {
    match name.strip_prefix('$') {
        Some(name) => Place::Virtual(name.into()),
        None => {
            let mut roles = model.abi.registers.roles.iter();
            Place::Fixed(roles.find(|role| role.name == name).expect(name).register)
        }
    }
}

/// Whether the pattern does, which is the second line.
fn names_sp(rule: &str) -> bool {
    rule.lines().nth(1).is_some_and(|line| line.contains("sp"))
}

/// How often something happened, with the first examples.
#[derive(Default)]
struct Report {
    counts: BTreeMap<String, (usize, Vec<String>)>,
    rules: usize,
    /// How many of them are right, and about how many of these the prover was asked.
    right: [usize; 2],
    /// For all runs, and for all proofs.
    times: [Duration; 2],
}

impl Report {
    fn add(&mut self, what: impl Into<String>, example: impl FnOnce() -> String) {
        let what = what.into();
        // A long run shows these before its end.
        let is_urgent = is_failure(&what);
        let (count, examples) = self.counts.entry(what.clone()).or_default();
        *count += 1;
        if is_urgent || examples.len() < number("EXAMPLES", 3) {
            let example = example();
            if is_urgent {
                println!("{what}: {example}");
            }
            if examples.len() < number("EXAMPLES", 3) {
                examples.push(example);
            }
        }
    }

    fn join(&mut self, other: Self) {
        self.rules += other.rules;
        for (right, more) in self.right.iter_mut().zip(other.right) {
            *right += more;
        }
        for (time, more) in self.times.iter_mut().zip(other.times) {
            *time += more;
        }
        for (what, (count, examples)) in other.counts {
            let ours = self.counts.entry(what).or_default();
            ours.0 += count;
            ours.1.extend(examples);
            ours.1.truncate(number("EXAMPLES", 3));
        }
    }

    /// How many rules have a result that starts with this.
    fn count(&self, start: &str) -> usize {
        let counts = self.counts.iter();
        let counts = counts.filter(|(what, _)| what.starts_with(start));
        counts.map(|(_, (count, _))| count).sum()
    }

    fn check(&self) {
        let failures: Vec<_> = self.counts.keys().filter(|what| is_failure(what)).collect();
        assert!(failures.is_empty(), "{failures:?}");
        assert!(self.count("proved, and right") > 0 && self.count("wrong for both") > 0);
    }

    fn print(&self) {
        for (what, (count, examples)) in &self.counts {
            println!("{count:7} {what}");
            for example in examples {
                println!("            {}", example.replace('\n', "\n            "));
            }
        }
    }
}

/// Whether the test fails if this happens once. Without an answer of the prover, the
/// test shows nothing about a rule.
fn is_failure(what: &str) -> bool {
    let failures = ["PROVED", "unknown", NO_ANSWER, NO_CHOICE, UNEXPECTED];
    failures.iter().any(|start| what.starts_with(start))
}

const NO_ANSWER: &str = "no answer";
/// The generated compiler would really make this choice. If the rule is wrong with it,
/// then the test says so too.
const UNEXPECTED: &str = "the generator allows a choice of registers that cannot be right";
const NO_CHOICE: &str = "no choice of registers for one of the two ways";
/// See Q180 in `docs/questions.md`.
const KNOWN_MISTAKE: &str = "PROVED ALTHOUGH WRONG if one value is in two registers";
/// One instruction changes a copy of `sp`, which the pattern does not name. The prover
/// does not ask about registers that LLVM chooses for this instruction alone.
const KNOWN_FOR_SP: &str = "PROVED ALTHOUGH WRONG if `sp` is changed in another register";
const MISTAKE: &str = "PROVED ALTHOUGH WRONG";

/// Compares the prover with the truth for one rule. If the rule is right, it only asks
/// for every `right`-th one.
fn compare(
    cpu: &Cpu,
    program: &Program,
    term: &Term,
    domain: Domain,
    right: usize,
    report: &mut Report,
) {
    report.rules += 1;
    let text = program.rule(term, domain);
    let set = match RuleSet::parse(cpu.model, &text) {
        Ok(set) => set,
        Err(error) => {
            let reason = error.split(": ").last().unwrap_or_default().to_owned();
            return report.add(format!("refused by the rule check: {reason}"), || text);
        }
    };
    let rule = &set.rules[0];
    let start = Instant::now();
    let runs = Runs::new(cpu, rule);
    // Otherwise, a wrong program could count as impossible.
    let stays_together = runs.compiler.stays_together();
    assert_eq!(stays_together, rule.is_pseudo(cpu.model), "{text}");
    let truth = truth(&runs, program, term, domain);
    if let Some(assignment) = &*runs.unexpected.borrow() {
        let choice = show_all(assignment);
        report.add(UNEXPECTED, || format!("{text}\n{choice}"));
    }
    // Whether it is wrong with other registers for a value that is read twice.
    let is_wrong_with = |mut runs: Runs, same_name| {
        runs.compiler.same_name = same_name;
        matches!(self::truth(&runs, program, term, domain), Truth::Wrong(_))
    };
    // Otherwise, a rule would be right only because nothing was tried.
    let [separate, whole] = runs.choices.each_ref().map(Cell::get);
    if matches!(truth, Truth::Right) && (separate == 0 || whole == 0) {
        report.add(NO_CHOICE, || {
            format!("{text}\n{separate} separate, {whole} whole")
        });
    }
    if matches!(truth, Truth::Right) {
        report.right[0] += 1;
        if report.right[0] % right != 0 {
            return;
        }
        report.right[1] += 1;
    }
    let middle = Instant::now();
    let answer = prover::prove(cpu.model, rule, LIMIT);
    report.times[0] += middle - start;
    report.times[1] += middle.elapsed();
    match (answer, truth) {
        (Ok(Answer::Proved), Truth::Right) => report.add("proved, and right", || text),
        (Ok(Answer::Proved), Truth::Wrong(mistake)) => {
            let what = match is_wrong_with(runs, SameName::OneRegister) {
                false => KNOWN_MISTAKE,
                true if program.changes_a_copy_of_sp() && !names_sp(&text) => KNOWN_FOR_SP,
                true => MISTAKE,
            };
            report.add(what, || format!("{text}\n{mistake}"));
        }
        (Ok(Answer::Proved), Truth::WrongIfSeparate(mistake)) => {
            let what = "proved, and wrong if it were no pseudo-instruction";
            report.add(what, || format!("{text}\n{mistake}"));
        }
        (Ok(Answer::Wrong(_)), Truth::Wrong(_)) => report.add("wrong for both", || text),
        (Ok(Answer::Wrong(example)), Truth::WrongIfSeparate(_)) => {
            let what = "called wrong, and right only because it is a pseudo-instruction";
            report.add(what, || format!("{text}\n{example}"));
        }
        (Ok(Answer::Wrong(example)), Truth::Right) => {
            // The prover is more careful than LLVM needs, as decided for Q180.
            let what = match is_wrong_with(runs, SameName::TwoRegisters) {
                true => "called wrong, and wrong only with one value in two registers of a class",
                false => "called wrong, but right",
            };
            report.add(what, || format!("{text}\n{example}"));
        }
        (Ok(Answer::Unsupported(reason)), _) => {
            report.add(format!("unsupported: {reason}"), || text);
        }
        (Ok(Answer::Unknown(reason)), _) => report.add(format!("unknown: {reason}"), || text),
        (Err(error), truth) => {
            let truth = match truth {
                Truth::Right => "right".into(),
                Truth::WrongIfSeparate(mistake) | Truth::Wrong(mistake) => mistake,
            };
            // Such a rule does nothing, whether it is wrong or not.
            let what = match error == NEVER {
                true => error,
                false => format!("{NO_ANSWER}: {error}"),
            };
            report.add(what, || format!("{text}\n{truth}"));
        }
    }
}

/// Whether to ask only about patterns that are defined for all inputs, or also about
/// those that need two of them to be equal or different.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Domains {
    One,
    All,
}

/// Every rule of a program.
fn cases(program: &Program, domains: Domains, mut found: impl FnMut(&Term, Domain)) {
    let inputs = program.inputs();
    for term in program.terms() {
        found(&term, Domain::All);
        if domains == Domains::One {
            continue;
        }
        for (index, &a) in inputs.iter().enumerate() {
            for &b in &inputs[index + 1..] {
                found(&term, Domain::Different(a, b));
                found(&term, Domain::Equal(a, b));
            }
        }
    }
}

/// The ISA that the rules are for.
fn toy(size: &Size) -> common::Toy {
    match size.has_zero {
        true => (toytiny::machine_with_zero(), toytiny::abi_with_zero()),
        false => (toytiny::machine(), toytiny::abi()),
    }
}

/// Asks about all rules of one instruction, and those of every `step`-th program of
/// two, with a few threads. For `right`, see [`compare`]. Each thread makes the
/// programs again and takes its own ones, so none of them needs a list.
///
/// With `PART=1/2`, it takes only the second half of the programs. All parts together
/// are the whole list.
fn run(size: &Size, domains: Domains, step: usize, right: usize) -> Report {
    let (machine, abi) = toy(size);
    let start = Instant::now();
    let mut report = Report::default();
    // Each needs memory for a solver.
    let threads = number("THREADS", 3);
    let (part, parts) = part();
    let seen = AtomicUsize::new(0);
    thread::scope(|scope| {
        let seen = &seen;
        let work = |worker: usize| {
            let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
            let cpu = Cpu::new(&model);
            let mut report = Report::default();
            let (mut number, mut taken) = (0, 0);
            size.programs(|program| {
                if program.lines.len() == 1 || number % step == 0 {
                    if taken % parts == part && taken / parts % threads == worker {
                        cases(&program, domains, |term, domain| {
                            compare(&cpu, &program, term, domain, right, &mut report);
                            let seen = seen.fetch_add(1, Relaxed) + 1;
                            if seen.is_multiple_of(PROGRESS) {
                                println!("{seen} rules in {:?}", start.elapsed());
                            }
                        });
                    }
                    taken += 1;
                }
                number += 1;
            });
            report
        };
        let workers: Vec<_> = (0..threads).map(|n| scope.spawn(move || work(n))).collect();
        for worker in workers {
            report.join(worker.join().expect("a worker does not panic"));
        }
    });
    let [runs, proofs] = report.times;
    println!(
        "{} rules, {} right, {} of these asked, {:?}: {runs:?} for runs, {proofs:?} for proofs",
        seen.into_inner(),
        report.right[0],
        report.right[1],
        start.elapsed()
    );
    report.print();
    report
}

fn part() -> (usize, usize) {
    let part = std::env::var("PART").unwrap_or("0/1".into());
    let numbers = part.split_once('/').expect("PART is like 0/2");
    let [part, parts] = [numbers.0, numbers.1].map(|n| n.parse().expect("PART is like 0/2"));
    assert!(part < parts, "PART counts from 0");
    (part, parts)
}

fn number(name: &str, otherwise: usize) -> usize {
    std::env::var(name).map_or(otherwise, |value| value.parse().expect(name))
}

/// Rules that show each kind of mistake that the prover has had. Fewer than in
/// [`all_short_rules`], because each proof takes time.
fn short_list() -> Size {
    Size {
        pairs: vec![
            [vec!["mov", "sub"], vec!["acc_ab"]],
            [vec!["ign_sp"], vec!["cmp_sp"]],
            // Here `$t` can be in the register of an operand that the first one reads.
            [vec!["sub_da"], vec!["mov"]],
        ],
        ..Size::all()
    }
}

#[test]
fn some_short_rules() {
    let report = run(&short_list(), Domains::One, 1, 10);
    report.check();
    // These do not depend on which right rules the prover was asked about. If a change
    // of the list or of the choices is on purpose, correct them here.
    let kinds = ["refused by the rule check", "wrong for both", "unsupported"];
    let counts = kinds.map(|kind| (kind, report.count(kind)));
    let expected = [2_146, 2_223, 16];
    assert_eq!(counts, [0, 1, 2].map(|kind| (kinds[kind], expected[kind])));
    assert_eq!(report.right[0], 1_750);
    // So nothing else happened.
    assert_eq!(report.rules, 6_135);
}

/// The same with a register that is always 0, for all right rules.
#[test]
fn short_rules_with_a_register_that_never_changes() {
    let report = run(&Size::with_zero(), Domains::One, 1, 1);
    report.check();
    let kinds = ["proved, and right", "wrong for both"];
    let counts = kinds.map(|kind| report.count(kind));
    // The other 5 read `$a` twice, and are only wrong with it in two registers.
    assert_eq!(counts, [286, 288]);
    assert_eq!(report.rules, 579);
}

/// `ADD` adds 1 more if `ra` names `r1`, which is always 0. Without the prover, the
/// random tester or this test, the two others must still find it. So each is asked alone.
#[test]
fn an_operand_can_be_in_a_register_that_never_changes() {
    let size = Size {
        only: vec!["add"],
        pairs: vec![],
        ..Size::with_zero()
    };
    let (machine, abi) = toy(&size);
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    let cpu = Cpu::new(&model);
    let wanted = "select it\n  (and (add $a $b) 3)\n  ADD rd=$dst ra=$a rb=$b";
    let set = RuleSet::parse(&model, wanted).expect("the rule check accepts it");
    let rule = &set.rules[0];

    // Both ways to insert it are wrong, and only if `$a` is 0.
    let runs = Runs::new(&cpu, rule);
    let zero = never_changing(&model).map(|(register, value)| (Place::Fixed(register), value));
    let zero: Vec<_> = zero.collect();
    for (a, is_wrong) in [(0, true), (1, false)] {
        let mut values = vec![(place(&model, "$a"), a), (place(&model, "$b"), 2)];
        values.extend(zero.clone());
        for mistake in [runs.whole(&values, a + 2), runs.separate(&values, a + 2)] {
            assert_eq!(mistake.is_some(), is_wrong, "$a = {a}: {mistake:?}");
        }
    }

    match rules::test::test(&model, rule, RUNS) {
        Err(rules::test::Failure::Example(example)) => {
            assert!(example.contains("$a in r1"), "{example}");
        }
        other => panic!("the random tester says {other:?}"),
    }

    match prover::prove(&model, rule, LIMIT) {
        Ok(Answer::Wrong(example)) => {
            let reason = "wrong only because the compiler can put an operand in a register \
                          that never changes, here `$a` in `r1`";
            assert!(example.contains(reason), "{example}");
            // The first of the two proofs finds it already.
            assert!(example.contains(rules::test::INSERTED_AS_ONE), "{example}");
        }
        other => panic!("the prover says {other:?}"),
    }
    // The other instruction reads `$a` too, but cannot name `r1`. So only new registers
    // for each instruction show the mistake.
    let text = "select it\n  (and (add $a $b) 3)\n  ADD rd=$t ra=$a rb=$b\n  \
                IGN_SP rd=$t -> $dst ra=$a";
    let set = RuleSet::parse(&model, text).expect("the rule check accepts it");
    let runs = Runs::new(&cpu, &set.rules[0]);
    let mut values = vec![(place(&model, "$a"), 0), (place(&model, "$b"), 2)];
    values.extend(zero.clone());
    assert_eq!(runs.whole(&values, 2), None);
    assert!(runs.separate(&values, 2).is_some());
    is_refused_by_tester(&model, &set.rules[0], RUNS).unwrap();
    let answer = prover::prove(&model, &set.rules[0], LIMIT);
    let Ok(Answer::Wrong(example)) = &answer else {
        panic!("the prover says {answer:?}");
    };
    assert!(example.contains("here `$a` in `r1`"), "{example}");
    // A write to `r1` does nothing, so `$a` is still there.
    let text = "select it\n  (and (add $a $b) 3)\n  MOV rd=r1 ra=$b\n  ADD rd=$dst ra=$a rb=$b";
    let set = RuleSet::parse(&model, text).expect("the rule check accepts it");
    let runs = Runs::new(&cpu, &set.rules[0]);
    assert!(runs.whole(&values, 2).is_some());
    assert_eq!(*runs.unexpected.borrow(), None);
    // This is also wrong if `$a` is in two registers, so `r1` is not the only reason. The
    // first proof can only find `r1`.
    let text = "select it\n  (and (add $a (and $a 3)) 3)\n  SUB_AB rd=$t ra=$a rb=$a\n  \
                ADD rd=$dst ra=$a rb=$t";
    let set = RuleSet::parse(&model, text).expect("the rule check accepts it");
    match prover::prove(&model, &set.rules[0], LIMIT) {
        Ok(Answer::Wrong(example)) => {
            assert!(example.contains("$a in r1"), "{example}");
            assert!(!example.contains("only because"), "{example}");
        }
        other => panic!("the prover says {other:?}"),
    }
}

/// Lanai has such a register. The runs of this test only know numbers of two bits.
#[test]
fn a_register_can_always_be_minus_1() {
    let (machine, mut abi) = (toytiny::machine_with_zero(), toytiny::abi_with_zero());
    abi.registers.constants[0].1 = u32::MAX;
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    let text = "select it\n  (and (add $a $b) 3)\n  ADD rd=$dst ra=$a rb=$b";
    let set = RuleSet::parse(&model, text).expect("the rule check accepts it");
    let tested = rules::test::test(&model, &set.rules[0], RUNS);
    let proved = prover::prove(&model, &set.rules[0], LIMIT);
    let (Err(rules::test::Failure::Example(tested)), Ok(Answer::Wrong(proved))) = (tested, proved)
    else {
        panic!("both must find the mistake");
    };
    for example in [tested, proved] {
        assert!(example.contains("$a = 0xffffffff"), "{example}");
        assert!(example.contains("$a in r1"), "{example}");
    }
}

/// The list has no rule that shows these.
#[test]
fn instructions_keep_an_order_that_matters() {
    let (machine, abi) = (toytiny::machine(), toytiny::abi());
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    let check = |rule: &str, orders: &[[usize; 2]], stays_together| {
        let set = RuleSet::parse(&model, &format!("select it\n  {rule}"));
        let set = set.expect("the rule check accepts it");
        let rule = &set.rules[0];
        let compiler = Compiler::new(&model, rule);
        let mut found = vec![];
        Every::first(|every| {
            found.push(compiler.order(every));
            None::<()>
        });
        assert_eq!(found, orders, "{rule:?}");
        assert_eq!(compiler.stays_together(), stays_together, "{rule:?}");
        assert_eq!(rule.is_pseudo(&model), stays_together, "{rule:?}");
    };
    // Nobody reads the flag of either instruction.
    let flags = "(sub $a $b) -> r2\n  FLG_A1 rd=r2 ra=$a rb=$b\n  FLG_A1 rd=$u ra=$a rb=$b";
    check(flags, &[[0, 1], [1, 0]], false);
    // Nobody reads the first result, but the second one is that of the rule.
    let replaced = "(sub $a $b) -> r2\n  MOV rd=r2 ra=$a\n  SUB rd=r2 ra=$a rb=$b";
    check(replaced, &[[0, 1]], false);
    // The second instruction reads `r1` without an operand.
    let implicit = "(add (sub $a (sub $a $b)) (and r1 0))\n  WR1_AB ra=$a rb=$b\n  \
                    RD1_A1 rd=$dst ra=$a";
    check(implicit, &[[0, 1]], true);
}

/// LLVM can copy the value of a fixed register before an earlier instruction, and then
/// use the register for something else. Not if a later instruction reads it there.
#[test]
fn a_copy_of_a_fixed_register_can_move_up() {
    let (machine, abi) = (toytiny::machine(), toytiny::abi());
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    // Whether `$a` can replace another value in `r1` for the first instruction.
    let is_free = |into: &str, later: &str| {
        let text = format!("select it\n  (add $a r1){into}\n  MOV rd=$t ra=$a\n  {later}");
        let set = RuleSet::parse(&model, &text).expect("the rule check accepts it");
        let compiler = Compiler::new(&model, &set.rules[0]);
        let value = |place: &Place| match place {
            Place::Fixed(_) => 1,
            Place::Virtual(_) => 2,
        };
        let r1 = place(&model, "r1");
        Every::first(|every| {
            let chosen = compiler.separate(&[0, 1], 0, value, every)?;
            (chosen[1].map(Place::Fixed).as_ref() == Some(&r1)).then_some(())
        })
        .is_some()
    };
    assert!(is_free("", "ACC_AB rd=r1 -> $dst ra=$t rb=$t"));
    assert!(!is_free("", "ACC_AB rd=r1 -> $dst ra=r1 rb=$t"));
    assert!(!is_free("", "SUB_AB rd=$dst ra=r1 rb=$t"));
    // These read it without an operand, also where the operand alone is only copied.
    assert!(!is_free("", "RD1_A1 rd=$dst ra=$t"));
    assert!(!is_free("", "ACR_A1 rd=r1 -> $dst ra=$t"));
    assert!(!is_free(" -> r1", "ACC_AB rd=r1 -> r1 ra=$t rb=$t"));
}

/// If an operand is in the stack pointer already, the generated compiler lets the result
/// replace it there, although the instruction still reads the stack pointer.
#[test]
fn the_result_can_replace_an_operand_in_sp() {
    let (machine, abi) = (toytiny::machine(), toytiny::abi());
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    let sp = model.abi.registers.stack_pointer;
    // Whether both operands can be `sp`, for an operand with this distance from it.
    let is_possible = |old: &str, distance: u32| {
        let text = format!("select it\n  (copy {old})\n  IGN_SP rd={old} -> $dst ra=sp");
        let set = RuleSet::parse(&model, &text).expect("the rule check accepts it");
        let compiler = Compiler::new(&model, &set.rules[0]);
        assert!(compiler.keeps_sp);
        let value = |place: &Place| match place {
            Place::Fixed(_) => 0x1000,
            Place::Virtual(_) => 0x1000 + distance,
        };
        let both = |every: &mut Every| {
            let chosen = compiler.separate(&[0], 0, value, every)?;
            (chosen == [Some(sp), Some(sp)]).then_some(())
        };
        Every::first(both).is_some()
    };
    assert!(is_possible("$a", 0) && is_possible("sp", 0));
    assert!(!is_possible("$a", 4));
}

/// Each of these rules is wrong for one reason only. The short list and the choices of
/// registers must still show that, or the test above shows nothing.
#[test]
fn former_mistakes_are_wrong() {
    // The prover once called these proved.
    let former = [
        // It counted the old value of r2 as needed until the end, also where the
        // second instruction replaces it. Wrong if `$t` and `$a` are one register.
        "(and (sub (add sp r2) $a) 3) -> r2\n  MOV rd=$t ra=r2\n  ACC_AB rd=sp -> r2 ra=$a rb=$t",
        // It counted a fixed register as in use after its last use. Wrong if `$a` is in
        // `r1`, which is free after the copy to `$dst`.
        "(and (sub (add r1 $b) $a) 3)\n  ACC_A1 rd=r1 -> $dst ra=$a rb=$b",
        // One value in two registers (Q180). Wrong if only `ra` is in `r1`, which `rb`
        // cannot name.
        "(and $a 3)\n  NAR_AB rd=$dst ra=$a rb=$a",
        // The same if the first operand has the smaller class. Wrong if only `rb` is in
        // `r1`.
        "(and $a 3)\n  NAR_BA rd=$dst ra=$a rb=$a",
        // It did not ask about new registers for one instruction. Wrong if `$b` is equal
        // to `sp` and uses the copy of it in `r1`.
        "(and (sub $a $b) 3) -> r1\n  IGN_DB rd=sp -> r1 ra=$a rb=$b",
    ];
    are_wrong(&short_list(), Domain::All, true, &former);
    // Only if the generator lets `$dst` replace the `sp` that `ra` reads. Wrong if `$t`
    // is in `r1`, which has an equal value.
    let replaced = "(add (and $a 3) (and r1 0))\n  IGN_SP rd=sp -> $t ra=sp\n  \
                    CMP_SP rd=$a -> $dst ra=sp rb=$t";
    are_wrong(&short_list(), Domain::All, false, &[replaced]);
    // Only if the second instruction runs first. Then `$a` can be in `r1`.
    let moved = "SUB_A1 rd=r2 ra=$a rb=$b\n  MOV rd=$u ra=r1";
    let size = Size {
        pairs: vec![[vec!["sub_a1"], vec!["mov"]]],
        fixed: 2,
        ..Size::all()
    };
    are_wrong(&size, Domain::Different("$a", "r1"), true, &[moved]);
    // The same, but both instructions write the flag, and nobody reads it.
    let moved = "FLG_A1 rd=r2 ra=$a rb=$b\n  FLG_A1 rd=$u ra=r1 rb=r1";
    let size = Size {
        pairs: vec![[vec!["flg_a1"], vec!["flg_a1"]]],
        odd: 2,
        ..size
    };
    are_wrong(&size, Domain::Different("$a", "r1"), true, &[moved]);
}

/// Checks this for the first rule that ends with each text. `keeps_sp` is that of
/// [`rules::choices::Compiler`].
fn are_wrong(size: &Size, wanted_domain: Domain, keeps_sp: bool, wanted: &[&str]) {
    let mut wanted = wanted.to_vec();
    let mut missed = vec![];
    let (machine, abi) = (toytiny::machine(), toytiny::abi());
    let model = TargetModel::derive(&machine, &abi).expect("the toy is supported");
    let cpu = Cpu::new(&model);
    size.programs(|program| {
        cases(&program, Domains::All, |term, domain| {
            let text = program.rule(term, domain);
            let found = wanted.iter().position(|lines| text.ends_with(lines));
            let Some(index) = found.filter(|_| domain == wanted_domain) else {
                return;
            };
            let set = RuleSet::parse(&model, &text).expect("the rule check accepts it");
            let mut runs = Runs::new(&cpu, &set.rules[0]);
            runs.compiler.keeps_sp = keeps_sp;
            let truth = truth(&runs, &program, term, domain);
            assert!(matches!(truth, Truth::Wrong(_)), "{text}");
            if keeps_sp {
                let answer = prover::prove(&model, &set.rules[0], LIMIT);
                assert!(matches!(answer, Ok(Answer::Wrong(_))), "{text}\n{answer:?}");
                missed.extend(is_refused_by_tester(&model, &set.rules[0], RUNS).err());
            }
            wanted.remove(index);
        });
    });
    assert!(wanted.is_empty(), "not in the list: {wanted:?}");
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
#[ignore = "takes hours, see docs/register-choices.md"]
fn all_short_rules() {
    let domains = match number("DOMAINS", 1) {
        0 => Domains::One,
        _ => Domains::All,
    };
    run(&Size::all(), domains, number("STEP", 1), number("RIGHT", 1)).check();
}
