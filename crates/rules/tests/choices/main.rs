//! Whether the prover sees every choice of registers that the compiler may make.
//!
//! Each short rule for `toytiny` runs with every choice of registers and all inputs.
//! Which choices there are is in `docs/register-choices.md`, and does not come from
//! the prover. If the prover calls a rule proved, each of these runs must be right.
//! So this can find mistakes of a kind that nobody knows yet.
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
use prover::Answer;
use rules::{Place, RuleSet, choices::SameName};
use toy_isas::toytiny;

use programs::{Domain, Program, Size, Term};
use runs::{Cpu, Mistake, Runs, show_all};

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
        let places: Vec<_> = places.collect();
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
    /// How many rules are right, and about how many of these the prover was asked.
    right: [usize; 2],
    /// For all runs, and for all proofs.
    times: [Duration; 2],
}

impl Report {
    fn add(&mut self, what: impl Into<String>, example: impl FnOnce() -> String) {
        let what = what.into();
        // A long run shows these before its end.
        let is_urgent = ["PROVED", "unknown", "no answer", NO_CHOICE, UNEXPECTED];
        let is_urgent = is_urgent.iter().any(|start| what.starts_with(start));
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

    fn count(&self, what: &str) -> usize {
        self.counts.get(what).map_or(0, |(count, _)| *count)
    }

    fn check(&self) {
        for mistake in [MISTAKE, KNOWN_MISTAKE, KNOWN_FOR_SP, NO_CHOICE, UNEXPECTED] {
            assert_eq!(self.count(mistake), 0, "{mistake}");
        }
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
            report.add(format!("no answer: {error}"), || format!("{text}\n{truth}"));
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

/// Asks about all rules of one instruction, and those of every `step`-th program of
/// two, with a few threads. For `right`, see [`compare`]. Each thread makes the
/// programs again and takes its own ones, so none of them needs a list.
///
/// With `PART=1/2`, it takes only the second half of the programs. All parts together
/// are the whole list.
fn run(size: &Size, domains: Domains, step: usize, right: usize) -> Report {
    let (machine, abi) = (toytiny::machine(), toytiny::abi());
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
        ],
        ..Size::all()
    }
}

#[test]
fn some_short_rules() {
    run(&short_list(), Domains::One, 1, 10).check();
}

/// Each of these rules is wrong for one reason only. The short list and the choices of
/// registers must still show that, or the test above shows nothing.
#[test]
fn former_mistakes_are_wrong() {
    // The prover once called these proved.
    let former = [
        // It counted the old value of r2 as needed until the end, also where the
        // second instruction replaces it.
        "(and (sub (add sp r2) $a) 3) -> r2\n  MOV rd=$t ra=r2\n  ACC_AB rd=sp -> r2 ra=$a rb=$t",
        // It counted a fixed register as in use after its last use.
        "(and (sub (add r1 $b) $a) 3)\n  ACC_A1 rd=r1 -> $dst ra=$a rb=$b",
        // One value in two registers (Q180).
        "(and $a 3)\n  NAR_AB rd=$dst ra=$a rb=$a",
        // It did not ask about new registers for one instruction.
        "(and (sub $a $b) 3) -> r1\n  IGN_DB rd=sp -> r1 ra=$a rb=$b",
    ];
    are_wrong(&short_list(), Domain::All, true, &former);
    // Only if the generator lets `$dst` replace the `sp` that `ra` reads.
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
}

/// Checks this for the first rule that ends with each text. `keeps_sp` is that of
/// [`rules::choices::Compiler`].
fn are_wrong(size: &Size, wanted_domain: Domain, keeps_sp: bool, wanted: &[&str]) {
    let mut wanted = wanted.to_vec();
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
            wanted.remove(index);
        });
    });
    assert!(wanted.is_empty(), "not in the list: {wanted:?}");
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
