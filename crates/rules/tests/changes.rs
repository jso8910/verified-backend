//! Changes correct rules in simple ways. Almost every result is wrong, so a rule
//! that is still proved shows either a harmless change or a hole in the prover.
mod common;

use std::{
    collections::BTreeMap,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use isa_spec::syntax::ResolvedForm;
use model::TargetModel;
use prover::{Answer, NEVER};
use rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, RuleSet, check,
    number::{Number, NumberOperator},
    operation::{OPERATIONS, Operation},
    test::{Failure, SEED},
};

use common::{
    Target, both, few, print_few,
    results::{Results, commit},
    toyflags, toymin, toyshort,
};

/// Other instructions to try for each one of a rule.
const FORMS: usize = 6;
/// Random inputs for each changed rule.
const RUNS: usize = 300;
/// For each proof. Few changes need more, and those stay unknown.
const LIMIT: Duration = Duration::from_secs(5);
const PROVED: &str = "proved";
const UNKNOWN: &str = "unknown";
/// These rules calculate in an odd way on purpose, so that a mistake of the
/// compiler shows. Many of their changes are right too, for example because
/// they only change what comes out for a far shift, which is undefined.
const ODD_RULES: [&str; 4] = [
    "select_by_parts",
    "sub_shl_sub",
    "select_shl_by_parts",
    "index_of_4",
];

/// Every rule that differs from this one in a single place, with what differs.
fn changed(model: &TargetModel, rule: &Rule) -> Vec<(String, Rule)> {
    let mut all = vec![];
    let mut add = |what: String, change: &dyn Fn(&mut Rule)| {
        let mut other = rule.clone();
        change(&mut other);
        if other != *rule {
            all.push((what, other));
        }
    };
    if rule.condition.is_some() {
        add("no condition".into(), &|rule| rule.condition = None);
    }
    match &rule.action {
        Action::Select(steps) => {
            let mut names = vec![];
            rule.pattern.visit(&mut |node| {
                if let Node::Register(name) = node
                    && !names.contains(name)
                {
                    names.push(name.clone());
                }
            });
            for (index, step) in steps.iter().enumerate() {
                let form = &model.syntax.forms[step.form];
                let at = |what: &str| format!("{index} {}: {what}", form.form.name);
                let step_of = |rule: &mut Rule, change: &dyn Fn(&mut rules::Step)| {
                    let Action::Select(steps) = &mut rule.action else {
                        unreachable!("the action has the same kind");
                    };
                    change(&mut steps[index]);
                };
                add(at("left out"), &|rule| {
                    if let Action::Select(steps) = &mut rule.action {
                        steps.remove(index);
                    }
                });
                let others = model.syntax.forms.iter().enumerate();
                let others = others.filter(|(_, other)| has_same_shape(form, other));
                for (other, name) in others.filter(|(i, _)| *i != step.form).take(FORMS) {
                    add(at(&name.form.name), &|rule| {
                        step_of(rule, &|step| step.form = other);
                    });
                }
                for (position, operand) in step.operands.iter().enumerate() {
                    let operand_name = &form.operands[position].operand.name;
                    let changes = other_operands(operand, &names);
                    for (what, operand) in changes {
                        add(at(&format!("{operand_name} {what}")), &|rule| {
                            step_of(rule, &|step| step.operands[position] = operand.clone());
                        });
                    }
                }
                let inputs = step.operands.iter().enumerate();
                let inputs: Vec<_> = inputs.filter(|(_, o)| input(o).is_some()).collect();
                for (i, (first, a)) in inputs.iter().enumerate() {
                    for (second, b) in &inputs[i + 1..] {
                        let [a_name, b_name] =
                            [first, second].map(|i| &form.operands[*i].operand.name);
                        add(at(&format!("{a_name} and {b_name} swapped")), &|rule| {
                            step_of(rule, &|step| {
                                *input_mut(&mut step.operands[*first]) = input(b).cloned();
                                *input_mut(&mut step.operands[*second]) = input(a).cloned();
                            });
                        });
                    }
                }
                for operand in &step.operands {
                    if let Operand::Register {
                        output: Some(Place::Virtual(name)),
                        ..
                    } = operand
                        && name != RESULT
                        && !names.contains(name)
                    {
                        names.push(name.clone());
                    }
                }
            }
        }
        Action::Rewrite(replacement) | Action::Combine(replacement) => {
            for (what, other) in other_nodes(replacement) {
                add(what, &|rule| match &mut rule.action {
                    Action::Rewrite(node) | Action::Combine(node) => *node = other.clone(),
                    Action::Select(_) => unreachable!("the action has the same kind"),
                });
            }
        }
    }
    all
}

fn input(operand: &Operand) -> Option<&Place> {
    match operand {
        Operand::Register { input, .. } => input.as_ref(),
        _ => None,
    }
}

fn input_mut(operand: &mut Operand) -> &mut Option<Place> {
    match operand {
        Operand::Register { input, .. } => input,
        _ => unreachable!("only registers have inputs"),
    }
}

/// Whether both have operands with the same names and kinds, so that one can
/// stand in for the other.
fn has_same_shape(a: &ResolvedForm, b: &ResolvedForm) -> bool {
    let shape = |form: &ResolvedForm| -> Vec<_> {
        let operands = form.operands.iter();
        operands
            .map(|o| (o.operand.name.clone(), o.operand.kind.clone(), o.bits.len()))
            .collect()
    };
    shape(a) == shape(b)
}

fn beside(number: &Number) -> [(&'static str, Number); 2] {
    let add = |difference| {
        let number = Box::new(number.clone());
        Number::Binary(
            NumberOperator::Add,
            number,
            Box::new(Number::Literal(difference)),
        )
    };
    [("+ 1", add(1)), ("- 1", add(-1))]
}

fn other_operands(operand: &Operand, names: &[String]) -> Vec<(String, Operand)> {
    let numbers = |number: &Number, wrap: &dyn Fn(Number) -> Operand| -> Vec<_> {
        let beside = beside(number).into_iter();
        beside.map(|(what, n)| (what.to_owned(), wrap(n))).collect()
    };
    match operand {
        Operand::Register {
            input: Some(input),
            output,
        } => {
            let others = names.iter().map(|name| Place::Virtual(name.clone()));
            let others = others.filter(|other| other != input);
            others
                .map(|other| {
                    let what = format!("{other:?}");
                    let input = Some(other);
                    let output = output.clone();
                    (what, Operand::Register { input, output })
                })
                .collect()
        }
        Operand::Number(number) => numbers(number, &Operand::Number),
        Operand::Named(number) => numbers(number, &Operand::Named),
        Operand::Pool(PoolValue::Number(number)) => {
            numbers(number, &|number| Operand::Pool(PoolValue::Number(number)))
        }
        _ => vec![],
    }
}

/// Other operations and numbers, and swapped operands, anywhere in the tree.
fn other_nodes(node: &Node) -> Vec<(String, Node)> {
    let mut all = vec![];
    match node {
        Node::Number(number) => {
            let beside = beside(number).into_iter();
            all.extend(beside.map(|(what, n)| (format!("{number:?} {what}"), Node::Number(n))));
        }
        Node::Operation(operation, operands) => {
            let same_operands = OPERATIONS.iter().filter(|(_, other, _)| {
                other.operands() == operands.len()
                    && std::mem::discriminant(other) == std::mem::discriminant(operation)
            });
            for (name, other, _) in same_operands {
                let what = format!("{} to {name}", operation.name());
                all.push((what, Node::Operation(*other, operands.clone())));
            }
            if operands.len() > 1 && !matches!(operation, Operation::Branch) {
                let mut swapped = operands.clone();
                swapped.swap(0, 1);
                let what = format!("{} with swapped operands", operation.name());
                all.push((what, Node::Operation(*operation, swapped)));
            }
            for (index, operand) in operands.iter().enumerate() {
                for (what, other) in other_nodes(operand) {
                    let mut operands = operands.clone();
                    operands[index] = other;
                    all.push((what, Node::Operation(*operation, operands)));
                }
            }
        }
        _ => {}
    }
    all.retain(|(_, other)| other != node);
    all
}

/// What came out for one changed rule.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Outcome {
    /// Of the random tester, then of the solver.
    answers: [String; 2],
    times: [Duration; 2],
    /// Of the tester or the prover, not of the rule.
    mistake: Option<String>,
    /// How well a proved rule was tested, if few random inputs counted.
    few: Option<String>,
}

impl Outcome {
    fn new(answers: [&str; 2], times: [Duration; 2], mistake: Option<String>) -> Self {
        let answers = answers.map(str::to_owned);
        Self {
            answers,
            times,
            mistake,
            few: None,
        }
    }

    /// One line of a file, with what was changed.
    fn line(&self, what: &str) -> String {
        let [tested, proved] = &self.answers;
        let [testing, proving] = self.times.map(|time| time.as_micros());
        let few = self.few.as_deref().unwrap_or_default();
        let mistake = self.mistake.as_deref().unwrap_or_default();
        format!("{what}\t{tested}\t{testing}\t{proved}\t{proving}\t{few}\t{mistake}")
    }

    fn from_line(line: &str, what: &str) -> Self {
        let parts: Vec<_> = line.splitn(7, '\t').collect();
        let [saved, tested, testing, proved, proving, few, mistake] = parts[..] else {
            panic!("{line} is no result");
        };
        assert_eq!(saved, what);
        let time = |text: &str| Duration::from_micros(text.parse().expect(line));
        let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        let times = [time(testing), time(proving)];
        Self {
            few: text(few),
            ..Self::new([tested, proved], times, text(mistake))
        }
    }
}

/// A `rewrite` makes the same claim as a `combine`, so both must have the same answers. Only
/// the time can make a difference, if one of the proofs has no answer.
fn outcome(model: &TargetModel, changed: &Rule) -> Outcome {
    let outcome = outcome_of(model, changed);
    let Action::Rewrite(replacement) = &changed.action else {
        return outcome;
    };
    let combine = Rule {
        action: Action::Combine(replacement.clone()),
        ..changed.clone()
    };
    let other = outcome_of(model, &combine);
    let is_open = |outcome: &Outcome| outcome.answers[1] == UNKNOWN;
    let is_same = match is_open(&outcome) || is_open(&other) {
        true => outcome.answers[0] == other.answers[0],
        false => outcome.answers == other.answers,
    };
    let other_answers = || format!("as a `combine`, the answers are {:?}", other.answers);
    let mistake = other.mistake.clone();
    let mistake = mistake.or_else(|| (!is_same).then(other_answers));
    Outcome {
        mistake: outcome.mistake.clone().or(mistake),
        ..outcome
    }
}

fn outcome_of(model: &TargetModel, changed: &Rule) -> Outcome {
    if check(model, changed).is_err() {
        return Outcome::new(["not run", "refused before"], [Duration::ZERO; 2], None);
    }
    let both = match both(model, changed, RUNS, LIMIT) {
        Ok(both) => both,
        Err(contradiction) => {
            let answers = ["contradiction"; 2];
            return Outcome::new(answers, [Duration::ZERO; 2], Some(contradiction));
        }
    };
    let mut mistake = None;
    let tested = match both.tested {
        Ok(_) => "no example",
        Err(Failure::Example(_)) => "example",
        Err(Failure::NeverApplied(_)) => "never applied",
        Err(Failure::NearlyAllSkipped(_)) => "nearly all skipped",
        Err(failure @ (Failure::Timeout(_) | Failure::Error(_))) => {
            mistake = Some(failure.to_string());
            "error"
        }
    };
    let proved = match both.proved {
        Ok(Answer::Proved) => PROVED,
        Ok(Answer::Wrong(_)) => "wrong",
        Ok(Answer::Unknown(_)) => UNKNOWN,
        Ok(Answer::Unsupported(_)) => "unsupported",
        Err(error) if error == NEVER => "can never apply",
        Err(error) => {
            mistake = Some(error);
            "error"
        }
    };
    Outcome {
        few: few(&both.counted),
        ..Outcome::new([tested, proved], both.times, mistake)
    }
}

/// Tells the other threads to stop if this one panics.
struct StopOnPanic<'s>(&'s AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

/// Calculates what is not in `saved` yet, `jobs` at once, and saves each result.
/// Nothing new starts after a mistake or a panic. Returns all results in order.
fn work(
    count: usize,
    jobs: usize,
    saved: BTreeMap<usize, Outcome>,
    save: impl Fn(usize, &Outcome) + Sync,
    calculate: impl Fn(usize) -> Outcome + Sync,
) -> BTreeMap<usize, Outcome> {
    let must_stop = AtomicBool::new(saved.values().any(|outcome| outcome.mistake.is_some()));
    let next = AtomicUsize::new(0);
    let new = || {
        let _stop = StopOnPanic(&must_stop);
        let mut new = vec![];
        while !must_stop.load(Ordering::Relaxed) {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            if saved.contains_key(&index) {
                continue;
            }
            let outcome = calculate(index);
            save(index, &outcome);
            if outcome.mistake.is_some() {
                must_stop.store(true, Ordering::Relaxed);
            }
            new.push((index, outcome));
        }
        new
    };
    let new: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs).map(|_| scope.spawn(new)).collect();
        let workers = workers.into_iter();
        workers.flat_map(|worker| worker.join().unwrap()).collect()
    });
    saved.into_iter().chain(new).collect()
}

/// The changed rules that are still proved, of every `step`th change. Fails if the
/// random tester and the solver contradict each other about any of them.
fn still_proved(target: impl Target, text: &str, step: usize) -> Vec<String> {
    target.with(|model| {
        let changes = all_changes(model, text).into_iter().step_by(step);
        let changes: Vec<_> = changes.collect();
        let calculate = |index: usize| outcome(model, &changes[index].1);
        let outcomes = work(changes.len(), 1, BTreeMap::new(), |_, _| {}, calculate);
        summary(model, &changes, &outcomes)
    })
}

/// Like [`still_proved`], for every change. Saves each result in a file, and
/// continues there if it was stopped.
fn still_proved_of_all(target: impl Target, text: &str) -> Vec<String> {
    target.with(|model| {
        let changes = all_changes(model, text);
        let name = &model.machine.name;
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/changed-rules");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("{name}.txt"));
        let commit = commit();
        let count = changes.len();
        let run = format!(
            "{name}, {count} changes, commit {commit}, seed {SEED}, {RUNS} inputs, {LIMIT:?} \
             for the solver"
        );
        let (results, saved) = Results::open(&path, &run).unwrap_or_else(|error| panic!("{error}"));
        println!(
            "{} of {count} results are in {}",
            saved.len(),
            path.display()
        );
        let saved = saved
            .into_iter()
            .map(|(index, line)| (index, Outcome::from_line(&line, &changes[index].0)));
        let save =
            |index: usize, outcome: &Outcome| results.save(index, &outcome.line(&changes[index].0));
        let calculate = |index: usize| outcome(model, &changes[index].1);
        let outcomes = work(count, JOBS, saved.collect(), save, calculate);
        summary(model, &changes, &outcomes)
    })
}

fn all_changes(model: &TargetModel, text: &str) -> Vec<(String, Rule)> {
    let mut rules = RuleSet::parse(model, text).unwrap().rules;
    let count = rules.len();
    rules.retain(|rule| !ODD_RULES.contains(&&*rule.name));
    assert_eq!(rules.len(), count - ODD_RULES.len());
    let changes = rules.iter().flat_map(|rule| {
        let changes = changed(model, rule).into_iter();
        changes.map(|(what, changed)| (format!("{}: {what}", rule.name), changed))
    });
    changes.collect()
}

/// Prints how often each pair of answers came, and how long it took. Returns what
/// is still proved. An unknown answer agrees with nothing, and is a line of its own.
fn summary(
    model: &TargetModel,
    changes: &[(String, Rule)],
    outcomes: &BTreeMap<usize, Outcome>,
) -> Vec<String> {
    let mut counts: BTreeMap<_, (usize, [Duration; 2])> = BTreeMap::new();
    let mut proved = vec![];
    let mut few = vec![];
    let mut mistakes = vec![];
    for (index, outcome) in outcomes {
        let what = &changes[*index].0;
        let (count, times) = counts.entry(&outcome.answers).or_default();
        *count += 1;
        for (sum, time) in times.iter_mut().zip(outcome.times) {
            *sum += time;
        }
        if outcome.answers[1] == PROVED {
            proved.push(what.clone());
        }
        let counted = outcome.few.iter();
        few.extend(counted.map(|counted| format!("{what}: {counted}")));
        let mistake = outcome.mistake.iter();
        mistakes.extend(mistake.map(|mistake| format!("{what}: {mistake}")));
    }
    println!("{}: random inputs, solver", model.machine.name);
    for ([tested, answer], (count, [testing, proving])) in counts {
        println!("{count:6} {tested} ({testing:.0?}), {answer} ({proving:.0?})");
    }
    print_few(&few);
    assert!(
        mistakes.is_empty(),
        "stop and tell the designer, see docs/prover.md:\n{}",
        mistakes.join("\n")
    );
    assert_eq!(outcomes.len(), changes.len());
    proved
}

/// A run that was stopped continues, and never uses the results of another one.
#[test]
fn saved_results() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("results.txt");
    let _ = fs::remove_file(&path);
    let agree = Outcome {
        few: Some("3 counted".into()),
        ..Outcome::new(["example", "wrong"], [Duration::from_micros(3); 2], None)
    };
    let contradiction = Outcome::new(
        ["contradiction"; 2],
        [Duration::ZERO; 2],
        Some("both".into()),
    );
    let run = |header: &str, mistake: Option<usize>| {
        let (results, saved) = Results::open(&path, header)?;
        let saved = saved.into_iter();
        let saved = saved.map(|(index, line)| (index, Outcome::from_line(&line, "change")));
        let calculated = Mutex::new(vec![]);
        let outcomes = work(
            5,
            1,
            saved.collect(),
            |index, outcome| results.save(index, &outcome.line("change")),
            |index| {
                calculated.lock().unwrap().push(index);
                match mistake == Some(index) {
                    true => contradiction.clone(),
                    false => agree.clone(),
                }
            },
        );
        Ok::<_, String>((calculated.into_inner().unwrap(), outcomes))
    };

    let (calculated, outcomes) = run("one", None).unwrap();
    assert_eq!(calculated, [0, 1, 2, 3, 4]);
    assert!(outcomes.values().all(|outcome| *outcome == agree));
    // A crash after two results, and while the third was written.
    let text = fs::read_to_string(&path).unwrap();
    let lines: Vec<_> = text.lines().collect();
    fs::write(&path, format!("{}\n2\tchan", lines[..3].join("\n"))).unwrap();
    let (calculated, outcomes) = run("one", None).unwrap();
    assert_eq!(calculated, [2, 3, 4]);
    assert_eq!(outcomes.len(), 5);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert!(run("other", None).unwrap_err().contains("another run"));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);

    // Two runs at once would mix their results.
    let (first, _) = Results::open(&path, "one").unwrap();
    let error = Results::open(&path, "one").err().unwrap();
    assert!(error.contains("in use by another run"), "{error}");
    drop(first);
    assert!(run("one", None).is_ok());

    // Nothing runs after a contradiction, also not in the next attempt.
    fs::remove_file(&path).unwrap();
    for calculates in [&[0, 1][..], &[]] {
        let (calculated, outcomes) = run("one", Some(1)).unwrap();
        assert_eq!(calculated, calculates);
        assert_eq!(outcomes[&1], contradiction);
    }
}

/// A thread that panics does not leave the others at work for hours.
#[test]
fn a_panic_stops_all_work() {
    let calculated = AtomicUsize::new(0);
    let has_panicked = AtomicBool::new(false);
    let calculate = |index| {
        if index == 0 {
            has_panicked.store(true, Ordering::Relaxed);
            panic!("on purpose");
        }
        while !has_panicked.load(Ordering::Relaxed) {
            thread::yield_now();
        }
        thread::sleep(Duration::from_millis(1));
        calculated.fetch_add(1, Ordering::Relaxed);
        Outcome::new(["example", "wrong"], [Duration::ZERO; 2], None)
    };
    let count = 5000;
    let all = AssertUnwindSafe(|| work(count, 2, BTreeMap::new(), |_, _| {}, calculate));
    assert!(catch_unwind(all).is_err());
    assert!(calculated.into_inner() < count - 1);
}

fn rules_of(isa: &str) -> String {
    std::fs::read_to_string(common::hand_written::rule_file(isa)).unwrap()
}

/// Shifting to the left and back does the same as rotating first.
const EXTENSIONS: [&str; 3] = [
    "sext8: shl to rotl",
    "sext16: shl to rotl",
    "sext16: shl to rotr",
];

#[test]
fn changed_rules_of_toymin() {
    let proved = still_proved(toymin(), &rules_of("toymin"), 1);
    let harmless = [
        // The operand holds only these constants anyway.
        "constant_small: no condition",
        // The other operand is 0.
        "constant_small: 1 ADDI: XORI",
        // These commute, here and below.
        "add: 0 ADD: ra and rb swapped",
        "and: 0 AND: ra and rb swapped",
        "or: 0 OR: ra and rb swapped",
        "xor: 0 XOR: ra and rb swapped",
        EXTENSIONS[0],
        EXTENSIONS[1],
        EXTENSIONS[2],
        // Only 0 is at most 0.
        "eq: eq to leu",
        "eq: eq with swapped operands",
        // All of these are 0 exactly if the operands are equal.
        "eq: xor to sub",
        "eq: xor to abds",
        "eq: xor to abdu",
        "eq: xor to subsats",
        "eq: xor to cmps",
        "eq: xor to cmpu",
        "eq: xor with swapped operands",
        // The sign is extended afterwards, so the load may do it already.
        "load8s: load8u to load8s",
        "load16s: load16u to load16s",
        "branch_eq: 0 BEQ: ra and rb swapped",
        "branch_ne: 0 BNE: ra and rb swapped",
        "select_masked: 1 XOR: ra and rb swapped",
        "select_masked: 2 AND: ra and rb swapped",
        "select_masked: 3 XOR: ra and rb swapped",
    ];
    assert_eq!(proved, harmless);
}

#[test]
fn changed_rules_of_toyshort() {
    let proved = still_proved(toyshort(), &rules_of("toyshort"), 1);
    let harmless = [
        // The comparison is only there to change the flags. Without it, this is
        // the rule `symbol`.
        "symbol_with_flags: 1 CMP: left out",
        // These commute.
        "add: 0 ADD: rd and rs swapped",
        "and: 0 AND: rd and rs swapped",
        "or: 0 OR: rd and rs swapped",
        "xor: 0 XOR: rd and rs swapped",
        EXTENSIONS[0],
        EXTENSIONS[1],
        EXTENSIONS[2],
        "branch_eq: 0 CMP: rs and rb swapped",
        "branch_ne: 0 CMP: rs and rb swapped",
        "select_masked: 1 XOR: rd and rs swapped",
        "select_masked: 2 AND: rd and rs swapped",
        "select_masked: 3 XOR: rd and rs swapped",
        // One of the two terms is 0, because one mask is 0 and the other one has all
        // bits.
        "select_once: add to or",
        "select_once: add to xor",
        "select_once: add to maxu",
        "select_once: add to abdu",
        "select_once: add to addsatu",
        "select_once: add to addsats",
        "select_once: add with swapped operands",
        // The smaller one of a number and such a mask, for each of the two.
        "select_once: and to minu",
        "select_once: and with swapped operands",
        "select_once: and to minu",
        "select_once: and with swapped operands",
        // For a mask, these also give the other one.
        "select_once: xor to abdu",
        "select_once: xor to cmpu",
        "select_once: xor with swapped operands",
        "masked_shl: 2 OR: rd and rs swapped",
        // `$sign` is 0, or both operands have all bits.
        "masked_shl: 3 XOR: SUB",
        "masked_shl: 3 XOR: rd and rs swapped",
        // `$far` is 0 for every distance whose result is defined.
        "masked_shl: 4 SRLI: SRAI",
        "masked_shl: 4 SRLI: shamt + 1",
        "masked_shl: 5 ADD: SUB",
        "masked_shl: 5 ADD: OR",
        "masked_shl: 5 ADD: XOR",
        "masked_shl: 5 ADD: SLL",
        "masked_shl: 5 ADD: rd and rs swapped",
        "branch_ne_is_0: 0 CMP: rs and rb swapped",
        // `$copy` has the value of `$a`.
        "branch_ne_is_not_0: 1 CMP: rs Virtual(\"a\")",
        "branch_ne_is_not_0: 1 CMP: rs and rb swapped",
        "branch_sum_is_difference: 0 ADD: rd and rs swapped",
        "branch_sum_is_difference: 2 CMP: rs and rb swapped",
    ];
    assert_eq!(proved, harmless);
}

#[test]
fn changed_rules_of_toyflags() {
    let proved = still_proved(toyflags(), &rules_of("toyflags"), 1);
    let harmless = [
        // These commute.
        "add: 0 ADD: ra and rb swapped",
        "and: 0 AND: ra and rb swapped",
        "or: 0 OR: ra and rb swapped",
        "xor: 0 XOR: ra and rb swapped",
        EXTENSIONS[0],
        EXTENSIONS[1],
        EXTENSIONS[2],
        "branch_eq: 0 CMP: ra and rb swapped",
        "branch_ne: 0 CMP: ra and rb swapped",
        "select_masked: 1 XOR: ra and rb swapped",
        "select_masked: 2 AND: ra and rb swapped",
        "select_masked: 3 XOR: ra and rb swapped",
    ];
    assert_eq!(proved, harmless);
}

/// How many rules `all_changed_rules` works on at once.
const JOBS: usize = 4;

/// These have more changes than anyone wants to wait for in every test run.
macro_rules! samples {
    ($($name:ident: $target:expr, $file:literal;)*) => {
        $(mod $name {
            use super::*;

            #[test]
            fn some_changed_rules() {
                still_proved($target, &rules_of($file), 50);
            }

            /// Prints what is still proved, so that it can be checked by hand.
            #[test]
            #[ignore = "takes long, see docs/prover.md"]
            fn all_changed_rules() {
                for rule in still_proved_of_all($target, &rules_of($file)) {
                    println!("{rule}");
                }
            }
        })*
    };
}

samples! {
    toymixed: (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()), "toymixed";
    rv32im: (isa_riscv::machine(), isa_riscv::abi::ilp32()), "rv32im";
    lanai: (isa_lanai::machine(), isa_lanai::abi::abi()), "lanai";
    or1k: (isa_or1k::machine(), isa_or1k::abi::abi()), "or1k";
    arm7tdmi: (isa_arm::machine(), isa_arm::abi::aapcs32()), "arm7tdmi";
}
