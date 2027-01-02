//! A scripted client plays the agents of a run, with good, wrong and malformed
//! submissions. After everything that can happen, the rules are still only proved ones.
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use harness::{
    CheckedRules, Group, NotProved, Optimization, Options, Run, Settings, groups,
    log::{Contradiction, Event, Limit, Line, MovesSp, Reason, RunnerEvent},
    tools::{Answer, Attempt, Call, Changed, EntryDetails, Overview, RuleId, RuleWarning},
};
use model::TargetModel;
use proofs::{Allowed, ProofFile, Versions};
use rules::{
    RuleSet,
    stack_pointer::StackPointer,
    test::About,
    work_list::{Entry, Section, State},
};
use serde_json::{Value, json};

mod attacks;
mod common;
mod compile;
#[path = "common/compiler.rs"]
mod compiler;
#[path = "../../rules/tests/steps/examples.rs"]
mod examples;
#[path = "../../../tests/hand_written.rs"]
mod hand_written;
mod in_steps;
#[path = "common/times.rs"]
mod times;
use common::{LIMIT, folder, model, model_within, versions};
use compiler::{PROGRAM, StandIn, rv32im};
use times::time_in;

const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
/// For toymixed. `CADD` changes a register, so the compiler needs this for a rule with it.
const COPY_FOR_CADD: &str = "select copy\n  (copy $a)\n  CMV rd=$dst rs1=$a";
const XOR: &str = "select xor\n  (xor $a $b)\n  XOR rd=$dst ra=$a rb=$b";
const OR: &str = "select or\n  (or $a $b)\n  OR rd=$dst rs1=$a rs2=$b";
const WRONG: &str = "select or\n  (or $a $b)\n  XOR rd=$dst ra=$a rb=$b";
const EQ: &str = "select eq\n  (eq $a $b)\n  XOR rd=$t ra=$a rb=$b\n  SLTIU rd=$dst ra=$t imm=1";
const CONSTANT: &str = "select constant\n  (value #c)\n  LUI rd=$high imm=zext(c >> 16, 16)\n  ORI rd=$dst ra=$high imm=c & 0xffff";
/// Together with `SUB` and `XOR`, this covers `abs`. Without one of them, `abs` breaks.
const ABS: &str = "rewrite abs\n  (abs $a)\n  (sub (xor $a (shrs $a 31)) (shrs $a 31))\n\n\
                   select sign\n  (shrs $a 31)\n  SRAI rd=$dst ra=$a shamt=31";
const RUN: &str = "run";

type Target = &'static TargetModel<'static>;

fn settings() -> Settings {
    Settings::new(LIMIT)
}

fn start(model: Target, folder: &Path) -> Run<'static> {
    Run::start(model, folder, RUN, settings()).unwrap()
}

fn resume(model: Target, folder: &Path) -> Run<'static> {
    let run = Run::resume(model, folder, RUN, &folder.join("rules"), settings()).unwrap();
    assert_only_proved(model, &run);
    assert_reasons(folder);
    run
}

fn lines(folder: &Path) -> Vec<Line> {
    let text = fs::read_to_string(log(folder)).unwrap();
    let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    let lines: Vec<Line> = lines.collect();
    for line in &lines {
        // Everything that agents got, in every test.
        let answer = match &line.event {
            Event::Answered { answer, .. } => json!(answer).to_string(),
            Event::Malformed { error, .. } | Event::Refused { error, .. } => error.clone(),
            _ => continue,
        };
        assert_eq!(time_in(&answer), None, "{answer}");
    }
    lines
}

/// Every call has an answer, and exactly the changes that did not happen have a reason.
fn assert_reasons(folder: &Path) {
    let mut open = BTreeSet::new();
    let mut others = BTreeSet::new();
    for line in lines(folder) {
        match line.event {
            Event::Called { call, .. } => {
                let calls = if call.is_change() {
                    &mut open
                } else {
                    &mut others
                };
                calls.insert(line.number);
            }
            Event::Changed(change) => assert!(open.remove(&change.call())),
            Event::Answered {
                call,
                refused,
                limit,
                ..
            } => {
                assert!(limit.is_some() || !refused.contains(&Reason::Limit));
                assert_eq!(open.remove(&call), !refused.is_empty(), "call {call}");
                others.remove(&call);
            }
            _ => {}
        }
    }
    assert!(open.is_empty() && others.is_empty(), "{open:?} {others:?}");
}

/// The reasons in the last line of the log.
fn reasons(folder: &Path) -> Vec<Reason> {
    match lines(folder).pop().unwrap().event {
        Event::Answered { refused, .. }
        | Event::Malformed { refused, .. }
        | Event::Refused { refused, .. } => refused.into_iter().collect(),
        other => panic!("{other:?}"),
    }
}

/// The limit in the last line of the log, if the call was over one.
fn limit(folder: &Path) -> Option<Limit> {
    match lines(folder).pop().unwrap().event {
        Event::Answered { limit, .. } => limit,
        Event::Refused { limit, .. } => Some(limit),
        other => panic!("{other:?}"),
    }
}

/// A run in which one agent has all entries.
fn start_alone(model: Target, folder: &Path) -> Run<'static> {
    let run = start(model, folder);
    assign_all(&run, "a");
    run
}

fn assign_all(run: &Run, agent: &str) {
    let list = run.work_list().unwrap();
    let names: Vec<_> = list
        .entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    run.assign(agent, &names).unwrap();
}

/// Asks the prover itself, and not the run.
fn assert_only_proved(model: Target, run: &Run) {
    for rule in RuleSet::parse(model, &run.rules().unwrap()).unwrap().rules {
        let decision = prover::decide(model, &rule, None, LIMIT).unwrap();
        assert_eq!(decision.answer, prover::Answer::Proved, "{}", rule.name);
    }
}

fn names(run: &Run) -> Vec<String> {
    let text = run.rules().unwrap();
    let headers = text
        .lines()
        .filter(|line| !line.starts_with(' ') && !line.is_empty());
    let names = headers.map(|line| line.split(' ').nth(1).unwrap().to_owned());
    names.collect()
}

fn change(run: &Run, agent: &str, tool: &str, arguments: Value) -> Changed {
    match run.call_json(agent, tool, &arguments) {
        Ok(Answer::Change(changed)) => {
            assert_eq!(changed.is_done, changed.refused.is_empty());
            changed
        }
        other => panic!("{other:?}"),
    }
}

fn submit(run: &Run, agent: &str, rules: &[&str]) -> Changed {
    change(
        run,
        agent,
        "submit_rule",
        json!({ "rules": rules.join("\n") }),
    )
}

fn replace(run: &Run, agent: &str, replaces: &[&RuleId], rules: &[&str]) -> Changed {
    let arguments = json!({ "rules": rules.join("\n"), "replaces": replaces });
    change(run, agent, "submit_rule", arguments)
}

/// Adds rules that nothing speaks against.
fn add(run: &Run, agent: &str, rules: &[&str]) -> Changed {
    let changed = submit(run, agent, rules);
    assert!(changed.is_done, "{changed:?}");
    changed
}

fn id(name: &str, changed: &Changed) -> RuleId {
    RuleId {
        name: name.into(),
        number: changed.number.unwrap(),
    }
}

fn overview(run: &Run, agent: &str, arguments: Value) -> Overview {
    match run.call_json(agent, "work_list", &arguments) {
        Ok(Answer::WorkList(overview)) => overview,
        other => panic!("{other:?}"),
    }
}

fn entry(run: &Run, name: &str) -> EntryDetails {
    match run.call_json("a", "work_list", &json!({ "entry": name })) {
        Ok(Answer::Entry(entry)) => *entry,
        other => panic!("{other:?}"),
    }
}

fn log(folder: &Path) -> PathBuf {
    folder.join(RUN).join("log.jsonl")
}

/// The rules that the scripted agents know. The real ones have to find their own.
fn known(model: &TargetModel) -> Vec<(String, rules::Rule)> {
    let file = hand_written::rule_file(&model.machine.name);
    RuleSet::split(model, &fs::read_to_string(file).unwrap()).unwrap()
}

/// An agent that submits every rule for its entries, each one after a wrong one, until
/// nothing changes any more.
fn play(model: Target, run: &Run, agent: &str) {
    let own = overview(run, agent, json!({})).yours;
    let list = run.work_list().unwrap();
    let is_own = |rule: &rules::Rule| {
        let mut entries = list.entries.iter().filter(|entry| entry.is_for(rule));
        entries.any(|entry| own.contains(&entry.name))
    };
    loop {
        let mut has_changed = false;
        for (text, rule) in known(model) {
            if !is_own(&rule) || names(run).contains(&rule.name) {
                continue;
            }
            assert!(
                run.call_json(agent, "submit_rule", &json!({ "rule": text }))
                    .is_err()
            );
            let wrong = WRONG.replace("select or", "select wrong");
            assert!(!submit(run, agent, &[&text, &wrong]).is_done);
            has_changed |= submit(run, agent, &[&text]).is_done;
        }
        if !has_changed {
            break;
        }
    }
}

#[test]
fn several_agents_complete_a_toy_isa() {
    let model = model("toymin");
    let folder = folder("complete");
    let run = start(model, &folder);
    let groups = groups(&run.work_list().unwrap().entries, 30);
    let agents: Vec<_> = (0..groups.len())
        .map(|index| format!("agent {index}"))
        .collect();
    for (agent, group) in agents.iter().zip(&groups) {
        run.assign(agent, group).unwrap();
    }
    thread::scope(|scope| {
        for agent in &agents {
            scope.spawn(|| play(model, &run, agent));
        }
    });
    // An agent may have stopped while it waited for a rule of another one.
    for agent in &agents {
        play(model, &run, agent);
    }
    assert_only_proved(model, &run);
    let expected: BTreeSet<_> = known(model)
        .into_iter()
        .map(|(_, rule)| rule.name)
        .collect();
    assert_eq!(names(&run).into_iter().collect::<BTreeSet<_>>(), expected);
    assert_eq!(run.work_list().unwrap().errors().count(), 0);

    let rules = folder.join("rules");
    assert_eq!(run.finish(&rules, &versions(run.model())), Ok(vec![]));
    let file = rules.join("toymin").join(RUN).join("toymin.rules");
    assert_eq!(fs::read_to_string(file).unwrap(), run.rules().unwrap());
    assert!(
        !rules
            .join("toymin")
            .join(RUN)
            .join("INCOMPLETE.txt")
            .exists()
    );

    let text = run.rules().unwrap();
    drop(run);
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).unwrap();
    assert_eq!(run.rules().unwrap(), text);
    let late = submit(&run, &agents[0], &[WRONG]);
    let ended = "the run has ended, and its rules do not change any more. Stop here";
    assert_eq!(late.refused, [ended]);
}

/// Every entry goes to one agent, and the table decides which ones belong together.
#[test]
fn divides_the_entries_of_every_isa() {
    let mut targets = toy_isas::all();
    targets.extend([
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ]);
    for (machine, abi) in &targets {
        let model = TargetModel::derive(machine, abi).unwrap();
        let empty = RuleSet::parse(&model, "").unwrap();
        let entries = harness::work_list(&model, &empty, &[]).unwrap().entries;
        let all: BTreeSet<_> = entries.iter().map(|entry| entry.name.clone()).collect();
        for most in [1, 7, usize::MAX] {
            let groups = groups(&entries, most);
            assert!(groups.iter().all(|group| (1..=most).contains(&group.len())));
            let has = |group: &[String], is_it: fn(&Entry) -> bool| {
                let mut found = entries.iter().filter(|entry| is_it(entry));
                found.any(|entry| group.contains(&entry.name))
            };
            let is_mixed = |group: &Vec<String>| {
                has(group, harness::is_in_frame) && has(group, harness::is_general_access)
            };
            assert!(!groups.iter().any(is_mixed), "{}", machine.name);
            assert!(groups.iter().any(|group| has(group, harness::is_in_frame)));
            let given: Vec<_> = groups.into_iter().flatten().collect();
            assert_eq!(given.len(), all.len(), "{}", machine.name);
            assert_eq!(given.into_iter().collect::<BTreeSet<_>>(), all);
        }
        // Somebody can submit each rule. LLVM never makes the operations of the others, so
        // they need another rule that uses them, in the same submission.
        let is_for_none = |rule: &rules::Rule| !entries.iter().any(|entry| entry.is_for(rule));
        let others = known(&model).into_iter().map(|(_, rule)| rule);
        let others: Vec<_> = others.filter(is_for_none).map(|rule| rule.name).collect();
        let expected: &[&str] = match &*machine.name {
            "or1k" => &["abds", "abdu", "clmul"],
            _ => &[],
        };
        assert_eq!(others, expected, "{}", machine.name);
        let of = |name: &str| {
            let entry = entries.iter().find(|entry| entry.name.contains(name));
            entry.map(Group::of)
        };
        use Group::*;
        for (name, group) in [
            ("a constant", ConstantsAndAddresses),
            ("`load16s`", LoadsAndStores),
            ("storing the return address", LoadsAndStores),
            ("a branch on `eq`", ComparisonsAndBranches),
            ("`ltu`", ComparisonsAndBranches),
            ("`select`", ComparisonsAndBranches),
            ("a copy of a register", FramesAndCopies),
            ("adding 16 to", FramesAndCopies),
            ("`add` at any distance", FramesAndCopies),
            ("`add`", Arithmetic),
            ("`sext8`", Arithmetic),
            ("`remu`", Arithmetic),
            ("`ctpop`", Rest),
        ] {
            let found = of(name);
            assert_eq!(found.unwrap_or(group), group, "{}: {name}", machine.name);
        }
    }
}

#[test]
fn only_proved_rules_are_added() {
    let model = model("toymin");
    let folder = folder("proved");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);

    // One that is wrong, also together with a good one.
    for rules in [&[WRONG][..], &[SUB, WRONG], &[WRONG, SUB]] {
        let changed = submit(&run, "a", rules);
        assert!(!changed.is_done && changed.number.is_none(), "{changed:?}");
        for rule in &changed.rules {
            let is_wrong =
                matches!(&rule.problem, Some(NotProved::Wrong(example)) if !example.is_empty());
            assert_eq!((rule.is_proved, is_wrong), (false, true));
        }
        // Random inputs refuse it before anything is proved, so there is no word about SUB.
        let rules: Vec<_> = changed.rules.iter().map(|rule| &*rule.name).collect();
        assert_eq!(rules, ["or"]);
        assert_eq!(names(&run), ["add"]);
    }

    // Malformed ones.
    for rules in [
        "",
        "; nothing",
        "select sub",
        "sub",
        "select sub\n  (sub $a $b\n",
        "\0",
        "(((((",
    ] {
        let answer = run.call_json("a", "submit_rule", &json!({ "rules": rules }));
        assert!(answer.is_err(), "{rules}: {answer:?}");
    }
    for (tool, arguments) in [
        ("submit_rule", json!({})),
        ("submit_rule", json!({ "rules": 1 })),
        ("submit_rule", json!({ "rules": SUB, "is_proved": true })),
        ("submit_rule", Value::Null),
        ("remove_rule", json!({ "rule": "add" })),
        ("add_rule", json!({ "rules": SUB })),
        ("", json!({})),
    ] {
        assert!(
            run.call_json("a", tool, &arguments).is_err(),
            "{tool} {arguments}"
        );
    }
    assert_eq!(names(&run), ["add"]);
    // `check` says the same as a submission, and changes nothing.
    let rules = [SUB, WRONG].join("\n");
    let checked = run.call_json("a", "check", &json!({ "rules": rules }));
    let Ok(Answer::Check(checked)) = checked else {
        panic!("{checked:?}");
    };
    let proved: Vec<_> = checked.rules.iter().map(|rule| rule.is_proved).collect();
    assert_eq!(
        (proved, checked.not_checked.is_empty()),
        (vec![true, false], false)
    );
    assert_eq!(names(&run), ["add"]);
    assert_only_proved(model, &run);
    drop(run);
    assert_eq!(names(&resume(model, &folder)), ["add"]);
}

#[test]
fn a_timeout_is_not_a_proof() {
    let model = model("toymin");
    let folder = folder("timeout");
    let limit = Settings::new(Duration::ZERO);
    let run = Run::start(model, &folder, RUN, limit.clone()).unwrap();
    assign_all(&run, "a");
    let changed = submit(&run, "a", &[ADD]);
    assert!(
        matches!(changed.rules[0].problem, Some(NotProved::Unknown(_))),
        "{changed:?}"
    );
    assert_eq!((changed.is_done, run.rules().unwrap().trim()), (false, ""));
    assert_eq!(reasons(&folder), [Reason::Unknown]);
    submit(&run, "a", &[ADD, WRONG]);
    // Random inputs come before the first proof.
    assert_eq!(reasons(&folder), [Reason::Wrong]);
    drop(run);

    // A run whose proofs take too long the next time does not continue, and loses nothing.
    let run = resume(model, &folder);
    add(&run, "a", &[ADD]);
    drop(run);
    let before = fs::read(log(&folder)).unwrap();
    let error = Run::resume(model, &folder, RUN, &folder.join("rules"), limit.clone())
        .err()
        .unwrap();
    assert!(
        error.contains("`add` was proved before, but not again"),
        "{error}"
    );
    assert_eq!(fs::read(log(&folder)).unwrap(), before);
    assert_eq!(names(&resume(model, &folder)), ["add"]);

    // Ending a run can be repeated, too.
    let rules = folder.join("rules");
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).unwrap();
    fs::write(folder.join("blocked"), "").unwrap();
    assert!(
        run.finish(&folder.join("blocked"), &versions(run.model()))
            .is_err()
    );
    add(&run, "a", &[SUB]);
    let missing = run.finish(&rules, &versions(run.model())).unwrap();
    assert!(
        missing.contains(&"no rule covers `and`: no rule applies".to_owned()),
        "{missing:?}"
    );
    let notice = rules.join("toymin").join(RUN).join("INCOMPLETE.txt");
    let notice = fs::read_to_string(notice).unwrap();
    assert!(
        missing.iter().all(|entry| notice.contains(entry)),
        "{notice}"
    );
}

fn arm() -> Target {
    let machine = Box::leak(Box::new(isa_arm::machine()));
    let abi = Box::leak(Box::new(isa_arm::abi::aapcs32()));
    Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
}

fn state(run: &Run, name: &str) -> State {
    entry(run, name).entry.state
}

const LOWER: &str = "adding -8 to `sp`";

/// Its result may not be the stack pointer, because the compiler copies `$a` to it first.
const COPIED: &str = "select lower\n  (add $a #c)\n  if c < 0\n  CMP_R rn=$a rm=$a\n  \
                      SUB_I_COND rd=$a -> $dst rn=$a imm=-c cond=eq";

/// A rule that is right, but would expose the stack for a moment if its result was the
/// stack pointer, is accepted. It does not count where the stack pointer moves.
#[test]
fn a_rule_that_may_not_move_the_stack_pointer() {
    const COPY: &str = "select copy\n  (copy $a)\n  MOV_R rd=$dst rm=$a";
    const DIRECT: &str = "select direct\n  (add $a #c)\n  if c < 0\n  SUB_I rd=$dst rn=$a imm=-c";
    let model = arm();
    let folder = folder("stack-pointer");
    let run = start_alone(model, &folder);
    let check = json!({ "rules": format!("{COPY}\n{COPIED}") });
    let Ok(Answer::Check(checked)) = run.call_json("a", "check", &check) else {
        panic!("the rules can be checked");
    };
    let changed = add(&run, "a", &[COPY, COPIED]);
    for results in [&checked.rules, &changed.rules] {
        let [copy, lower] = &results[..] else {
            panic!("{results:?}");
        };
        assert!(copy.is_proved && lower.is_proved);
        assert_eq!(copy.stack_pointer, None);
        let reason = lower.stack_pointer.as_ref().unwrap();
        assert!(
            reason.starts_with("no: the compiler never puts"),
            "{reason}"
        );
        assert!(!reason.contains("in time"), "{reason}");
    }
    assert_eq!(state(&run, "a copy to `sp`"), State::Covered);
    let is_open = |run: &Run| {
        let entry = entry(run, LOWER).entry;
        assert_eq!(entry.state, State::Open);
        // Nobody may think that more time would help.
        let problem = entry.problem.unwrap_or_default();
        assert!(!problem.contains("in time"), "{problem}");
    };
    is_open(&run);
    drop(run);
    let run = resume(model, &folder);
    is_open(&run);
    add(&run, "a", &[DIRECT]);
    assert_eq!(state(&run, LOWER), State::Covered);
}

/// Q181, Q184 and Q198: without an answer, a rule is accepted and counts as one that may
/// not move the stack pointer, and everybody hears why. A run does not continue without one
/// if an entry depends on it.
#[test]
fn no_answer_about_the_stack_pointer() {
    // Both write their result twice, and the second time without a change.
    const ANY: &str = "select any\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                       CADD rd=$t -> $dst rs1=r0";
    const NAMED: &str = "select named\n  (add sp #c) -> sp\n  ADDI rd=sp rs1=sp imm=c\n  \
                         ADDI rd=sp rs1=sp imm=0";
    const LOWER: &str = "adding -16 to `r2`";
    let model = model("toymixed");
    let folder = folder("stack-pointer-late");
    let mut late = settings();
    late.stack_pointer_limit = Duration::ZERO;
    let start_late = || {
        let run = Run::start(model, &folder, RUN, late.clone()).unwrap();
        assign_all(&run, "a");
        run
    };
    let check = |changed: &Changed, can_be_elsewhere: bool| {
        assert!(changed.rules[0].is_proved);
        let reason = changed.rules[0].stack_pointer.as_ref().unwrap();
        assert!(reason.starts_with("no answer in time: "), "{reason}");
        for part in ["help the proof", "leave the rule as it is"] {
            assert!(reason.contains(part), "{reason}");
        }
        assert_eq!(reason.contains("everywhere else"), can_be_elsewhere);
    };
    let run = start_late();
    check(&add(&run, "a", &[ANY, COPY_FOR_CADD]), true);
    drop(run);
    let resume_late = || {
        let before = fs::read(log(&folder)).unwrap();
        let error = Run::resume(model, &folder, RUN, &folder.join("rules"), late.clone())
            .err()
            .unwrap();
        assert_eq!(fs::read(log(&folder)).unwrap(), before);
        for part in ["Nothing is lost", "less busy"] {
            assert!(error.contains(part), "{error}");
        }
        error
    };
    // The answers about the stack pointer in the log, for a call or after a new start.
    let logged = || {
        let questions = lines(&folder)
            .into_iter()
            .filter_map(|line| match line.event {
                Event::Answered { questions, .. } | Event::Continued { questions, .. } => {
                    Some(questions)
                }
                _ => None,
            });
        let questions = questions.flat_map(|questions| questions.stack_pointer);
        Vec::from_iter(questions.map(|question| (question.rule, question.answer)))
    };
    let any = |answers: &[MovesSp]| Vec::from_iter(answers.iter().map(|a| ("any".into(), *a)));
    assert_eq!(logged(), any(&[MovesSp::TimedOut]));
    // No entry depends on this rule. The log must not say that the answer is a proved "no".
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), late.clone()).unwrap();
    assert_eq!(names(&run), ["any", "copy"]);
    drop(run);
    assert_eq!(logged(), any(&[MovesSp::TimedOut; 2]));

    let run = resume(model, &folder);
    let expected = [MovesSp::TimedOut, MovesSp::TimedOut, MovesSp::Yes];
    assert_eq!(logged(), any(&expected));
    assert_eq!(
        entry(&run, LOWER).entry.problem.as_deref(),
        Some("for example by -16")
    );
    drop(run);

    fs::remove_dir_all(&folder).unwrap();
    let run = start_late();
    let changed = add(&run, "a", &[NAMED]);
    check(&changed, false);
    let is_explained = |state: State, problem: &Option<String>| {
        let problem = problem.as_ref().unwrap();
        assert_eq!(state, State::Open);
        for part in ["the result of `named`", "no answer in time", "by -16"] {
            assert!(problem.contains(part), "{problem}");
        }
    };
    let mut entries = changed.entries.iter();
    let lower = entries.find(|entry| entry.name == LOWER).unwrap();
    is_explained(lower.state, &lower.problem);
    // Also after another change.
    add(
        &run,
        "a",
        &["select add\n  (add $a $b)\n  ADD rd=$dst rs1=$a rs2=$b"],
    );
    let lower = entry(&run, LOWER).entry;
    is_explained(lower.state, &lower.problem);
    drop(run);
    let error = resume_late();
    for part in [
        "`named`. These entries depend on it: ",
        LOWER,
        "adding 16 to `r2`",
    ] {
        assert!(error.contains(part), "{error}");
    }

    let run = resume(model, &folder);
    let lower = entry(&run, LOWER).entry;
    assert_eq!((lower.state, lower.problem), (State::Covered, None));
}

/// Its result may be the stack pointer.
const EQUAL: &str = "select equal\n  (eq $a $b)\n  CMP_R rn=$a rm=$b\n  \
                     MOV_I rd=$zero imm=0\n  MOV_I_COND rd=$zero -> $dst imm=1 cond=eq";

/// Changes the lines of a log, as if somebody else had written it.
fn edit(folder: &Path, change: impl Fn(&mut Value)) {
    let text = fs::read_to_string(log(folder)).unwrap();
    let lines = text.lines().map(|line| {
        let mut line = serde_json::from_str(line).unwrap();
        change(&mut line);
        format!("{line}\n")
    });
    let lines: String = lines.collect();
    fs::write(log(folder), lines).unwrap();
}

/// Changes what the answers to calls say about the stack pointer for this rule.
fn edit_answers(folder: &Path, rule: &str, change: impl Fn(&mut Value)) {
    edit(folder, |line| {
        let answered = line["event"].get_mut("answered");
        let answers = answered.and_then(|answered| answered.get_mut("stack_pointer"));
        let answers = answers.and_then(Value::as_array_mut).into_iter().flatten();
        answers.filter(|old| old["rule"] == rule).for_each(&change);
    });
}

fn say(folder: &Path, rule: &str, answer: &str) {
    edit_answers(folder, rule, |old| {
        assert_ne!(old["answer"], answer);
        old["answer"] = answer.into();
    });
}

fn contradictions(folder: &Path) -> Vec<Contradiction> {
    let events = lines(folder).into_iter().map(|line| line.event);
    let all = events.filter_map(|event| match event {
        Event::Contradicted(all) => Some(all),
        _ => None,
    });
    all.flatten().collect()
}

/// The file with the proofs, with other words after the name and the hash of a rule.
fn with_answer(proofs: &str, rule: &str, answer: &str) -> String {
    let lines = proofs.lines().map(|line| {
        let words: Vec<_> = line.split(' ').collect();
        match words[0] == rule {
            true => format!("{rule} {} {answer} {}\n", words[1], words[words.len() - 1]),
            false => format!("{line}\n"),
        }
    });
    let changed: String = lines.collect();
    assert_ne!(changed, proofs);
    changed
}

/// Q308 and Q317: a sure answer about the stack pointer that contradicts one in the log
/// ends the run, whichever comes first and whichever versions gave them.
#[test]
fn a_run_that_contradicts_its_log_ends_for_good() {
    let model = arm();
    let folder = folder("contradicts-log");
    let finished = folder.join("rules");
    let file = finished.join("arm7tdmi").join(RUN).join("arm7tdmi.proofs");
    let run = start(model, &folder);
    assign_all(&run, "a");
    add(&run, "a", &[COPIED, EQUAL]);
    run.finish(&finished, &Versions::new(model, "isa-arm").unwrap())
        .unwrap();
    drop(run);
    let [honest_log, honest_file] = [&log(&folder), &file].map(|f| fs::read_to_string(f).unwrap());
    let reset = || {
        fs::write(log(&folder), &honest_log).unwrap();
        fs::write(&file, &honest_file).unwrap();
    };
    let try_again =
        |settings: Settings| Run::resume(model, &folder, RUN, &finished, settings).err();
    let answered = lines(&folder)
        .into_iter()
        .position(|line| matches!(line.event, Event::Answered { .. }));
    let answered = answered.unwrap() as u64;
    let now = search::Versions::current();
    let mut other = now.clone();
    other.tool = "f".repeat(64);
    let not_sp = |file: &str, rule: &str| {
        let words = file.lines().find(|line| line.starts_with(rule)).unwrap();
        let method = words.split(' ').nth(3).unwrap();
        with_answer(file, rule, &format!("proved {method} not-sp contradicted"))
    };

    for (rule, before) in [("lower", "yes"), ("equal", "no")] {
        for (prover, expected) in [
            (Some(&now), "The same version of the prover gave both"),
            (Some(&other), "Two versions of the prover gave them"),
            (None, "The log does not say which version"),
        ] {
            reset();
            say(&folder, rule, before);
            edit(&folder, |line| {
                if let Some(started) = line["event"].get_mut("started") {
                    started["prover"] = json!(prover);
                    if prover.is_none() {
                        started.as_object_mut().unwrap().remove("prover");
                    }
                }
            });
            let count = lines(&folder).len();
            let error = try_again(settings()).unwrap();
            let line = format!("in line {} of the log", answered + 1);
            let first = format!("`{before}` before");
            for part in [
                "SERIOUS MISTAKE",
                &format!("`{rule}`"),
                &first,
                &line,
                expected,
            ] {
                assert!(error.contains(part), "{part}\n{error}");
            }
            assert_eq!(error.contains("tool ffffffffffff"), prover == Some(&other));
            assert_eq!(lines(&folder).len(), count + 1);
            let [why] = &contradictions(&folder)[..] else {
                panic!("{error}");
            };
            assert_eq!((why.about(), &why.reason), (About::StackPointer, &error));
            assert_eq!(why.rule, if rule == "lower" { COPIED } else { EQUAL });
            assert_eq!(why.prover.as_ref(), Some(&now));
            let earlier = why.earlier.as_ref().unwrap();
            assert_eq!((earlier.line, earlier.prover.as_ref()), (answered, prover));
            // Only this rule has another line, and it is still proved.
            let expected = not_sp(&honest_file, rule);
            assert_eq!(fs::read_to_string(&file).unwrap(), expected);

            // As if the program had been killed before it changed the file.
            fs::write(&file, &honest_file).unwrap();
            let ended = fs::read_to_string(log(&folder)).unwrap();
            assert_eq!(try_again(settings()), Some(error));
            assert_eq!(fs::read_to_string(&file).unwrap(), expected);
            assert_eq!(fs::read_to_string(log(&folder)).unwrap(), ended);
        }
    }

    // The log names each rule, because the others stay as they are in the file. All are in one
    // line, so that no stop of the program can lose one.
    reset();
    say(&folder, "lower", "yes");
    say(&folder, "equal", "no");
    let count = lines(&folder).len();
    let error = try_again(settings()).unwrap();
    assert!(error.contains("`lower`") && error.contains("`equal`"));
    assert_eq!(lines(&folder).len(), count + 1);
    assert_eq!(contradictions(&folder).len(), 2);
    let both = not_sp(&not_sp(&honest_file, "lower"), "equal");
    assert_eq!(fs::read_to_string(&file).unwrap(), both);
    fs::remove_file(&file).unwrap();
    let missing = try_again(settings()).unwrap();
    assert!(missing.starts_with(&error) && missing.contains("does not say this"));

    // Before, the prover did not support this rule there (Q319).
    reset();
    say(&folder, "equal", "no");
    edit_answers(&folder, "equal", |old| old["is_unsupported"] = true.into());
    assert_eq!(try_again(settings()), None);
    assert_eq!(fs::read_to_string(&file).unwrap(), honest_file);

    // No answer in time contradicts nothing, now or before. But it hides nothing either.
    reset();
    say(&folder, "equal", "timed_out");
    assert_eq!(try_again(settings()), None);
    reset();
    say(&folder, "equal", "no");
    let mut late = settings();
    late.stack_pointer_limit = Duration::ZERO;
    assert_eq!(try_again(late), None);
    assert_eq!(fs::read_to_string(&file).unwrap(), honest_file);
    assert!(try_again(settings()).is_some());
    let earlier = contradictions(&folder).remove(0).earlier.unwrap();
    assert_eq!(earlier.line, answered);

    // Also an answer from after a new start, whose line has its own version.
    reset();
    assert_eq!(try_again(settings()), None);
    edit(&folder, |line| {
        if let Some(continued) = line["event"].get_mut("continued") {
            continued["prover"] = json!(other);
            for old in continued["stack_pointer"].as_array_mut().unwrap() {
                old["answer"] = "yes".into();
                // As in an old log, which has only the name.
                old.as_object_mut().unwrap().remove("text").unwrap();
            }
        }
    });
    let error = try_again(settings()).unwrap();
    assert!(error.contains("`lower`") && !error.contains("`equal`"));
    let earlier = contradictions(&folder).remove(0).earlier.unwrap();
    assert_eq!(earlier.prover, Some(other.clone()));
    assert!(earlier.line > answered);
}

/// An answer about another rule that had the same name says nothing about this one.
#[test]
fn an_answer_about_a_replaced_rule_contradicts_nothing() {
    let model = arm();
    let folder = folder("contradicts-replaced");
    let run = start(model, &folder);
    assign_all(&run, "a");
    let first = add(&run, "a", &[COPIED]);
    drop(run);
    let run = resume(model, &folder);
    let named = EQUAL.replace("equal", "lower");
    let id = json!({ "name": "lower", "number": first.number });
    let answer = run.call_json(
        "a",
        "submit_rule",
        &json!({ "rules": named, "replaces": [id] }),
    );
    assert!(
        matches!(&answer, Ok(Answer::Change(changed)) if changed.is_done),
        "{answer:?}"
    );
    drop(run);
    for _ in 0..2 {
        drop(resume(model, &folder));
    }
    assert!(contradictions(&folder).is_empty());
}

/// For toymixed: it writes its result twice, so there is a question about the stack pointer.
const TWICE: &str = "select twice\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                     CADD rd=$t -> $dst rs1=r0";

fn check(run: &Run, rule: &str) -> Result<Answer, String> {
    run.call_json("a", "check", &json!({ "rules": rule }))
}

/// Q416.1 and Q500: what an agent gets from those that it replaces.
#[test]
fn the_next_agent_gets_the_rules_that_were_only_checked() {
    let folder = folder("only-checked");
    let named = |rule: &str, name: &str| {
        let (_, rest) = rule.split_once('\n').unwrap();
        format!("select {name}\n{rest}")
    };
    let left = |run: &Run, agents: &[&str]| {
        let agents: Vec<_> = agents.iter().map(|&agent| agent.to_owned()).collect();
        run.checked_rules(&agents).unwrap()
    };
    let check_as = |run: &Run, agent: &str, rules: &[&str]| {
        let rules = json!({ "rules": rules.join("\n") });
        run.call_json(agent, "check", &rules).unwrap()
    };
    let run = start(model("toymin"), &folder);
    assign_all(&run, "a");
    assert_eq!(left(&run, &["a"]), CheckedRules::default());
    // Only the proved ones of a call count.
    let wrong = named(ADD, "wrong").replace("(add", "(or");
    check_as(&run, "a", &[ADD, &wrong, SUB]);
    assert_eq!(left(&run, &["a"]).rules, [SUB, ADD]);
    // The same rule again is there once, with its last text, whatever its name is.
    let renamed = named(ADD, "again");
    check_as(&run, "a", &[&renamed]);
    assert_eq!(left(&run, &["a"]).rules, [&renamed, SUB]);
    let third = SUB.replace("sub", "xor").replace("SUB", "XOR");
    // The rules of others are only for those that replace them.
    let swapped = ADD.replace("ra=$a rb=$b", "ra=$b rb=$a");
    assert_ne!(swapped, ADD);
    check_as(&run, "b", &[&swapped]);
    assert_eq!(left(&run, &["b"]).rules, [&*swapped]);
    assert_eq!(left(&run, &["a", "b"]).rules, [&swapped, &renamed, SUB]);
    assert_eq!(left(&run, &["c"]), CheckedRules::default());
    // Neither an error nor a `check` with `run` has rules.
    assert!(check(&run, "select").is_err());
    // A submitted rule is not in the list, also if it was refused. Another form of it is.
    let refused = submit(&run, "a", &[SUB, &wrong]);
    assert!(!refused.is_done);
    assert_eq!(left(&run, &["a"]).rules, [&*renamed]);
    assert!(submit(&run, "a", &[ADD]).is_done);
    assert_eq!(left(&run, &["a", "b"]).rules, [&*swapped]);

    // Everything follows from the log.
    let expected = left(&run, &["a", "b"]);
    drop(run);
    let run = resume(model("toymin"), &folder);
    assert_eq!(left(&run, &["a", "b"]), expected);
    drop(run);
    // The limit is for the list as it is shown, with what is around the rules.
    let two = CheckedRules {
        rules: vec![swapped.clone(), third.clone()],
        left_out: 0,
    };
    let one = CheckedRules {
        rules: vec![swapped.clone()],
        left_out: 1,
    };
    let length = |list: &CheckedRules| list.shown().chars().count();
    let run = resume(model("toymin"), &folder);
    check_as(&run, "a", &[&third]);
    check_as(&run, "b", &[&swapped]);
    assert_eq!(left(&run, &["a", "b"]), two);
    drop(run);
    let none = CheckedRules {
        rules: vec![],
        left_out: 2,
    };
    for (most, expected) in [
        (length(&two), &two),
        (length(&two) - 1, &one),
        (length(&one), &one),
        (length(&one) - 1, &none),
    ] {
        let short = Settings {
            checked_characters: most,
            ..settings()
        };
        let rules = folder.join("rules");
        let run = Run::resume(model("toymin"), &folder, RUN, &rules, short).unwrap();
        let some = left(&run, &["a", "b"]);
        assert_eq!(some, *expected, "{most}");
        assert!(length(&some) <= most.max("[]".len()));
    }
}

/// Makes the last answers of calls about this rule the opposite ones.
fn say_the_opposite(folder: &Path, rule: &str) {
    edit_answers(folder, rule, |old| {
        old["answer"] = match old["answer"].as_str().unwrap() {
            "yes" => "no".into(),
            "no" => "yes".into(),
            other => panic!("{other}"),
        };
        old.as_object_mut().unwrap().remove("is_unsupported");
    });
}

/// Q308: the same rule in another call, also with another name, and also if the run does not
/// have it any more. An old log has only the name of the rule beside the answer.
#[test]
fn the_same_rule_in_another_call_is_compared() {
    let model = model("toymixed");
    let renamed = TWICE.replace("select twice", "select again");
    for (index, (is_submitted, is_old, then_submit, rule)) in [
        (false, false, true, TWICE),
        (false, false, false, &renamed),
        (true, false, true, &renamed),
        (true, false, false, TWICE),
        (false, true, true, &renamed),
        (true, true, false, TWICE),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = folder(&format!("contradicts-other-call-{index}"));
        let run = start_alone(model, &folder);
        add(&run, "a", &[COPY_FOR_CADD]);
        if is_submitted {
            let added = add(&run, "a", &[TWICE]);
            let id = json!({ "rule": id("twice", &added) });
            assert!(change(&run, "a", "remove_rule", id).is_done);
        } else {
            check(&run, TWICE).unwrap();
        }
        // The same answer as before is fine.
        check(&run, &renamed).unwrap();
        drop(run);
        // Only this one is changed below, so the line of the other `check` is not named.
        let first = lines(&folder).into_iter().find_map(|line| {
            let asked = line.event.questions()?;
            (!asked.stack_pointer.is_empty()).then_some(line.number)
        });
        let first = first.unwrap();
        say_the_opposite(&folder, "twice");
        if is_old {
            edit_answers(&folder, "twice", |old| {
                old.as_object_mut().unwrap().remove("text").unwrap();
            });
        }
        // The run does not have the rule, so nothing is asked about it.
        let run = resume(model, &folder);
        assert_eq!(names(&run), ["copy"]);
        let error = match then_submit {
            true => run.call_json("a", "submit_rule", &json!({ "rules": rule })),
            false => check(&run, rule),
        };
        let error = error.unwrap_err();
        let line = format!("The earlier answer is in line {} of the log", first + 1);
        for part in ["SERIOUS MISTAKE", &line, "The same version of the prover"] {
            assert!(error.contains(part), "{index}: {part}\n{error}");
        }
        let [why] = &contradictions(&folder)[..] else {
            panic!("{error}");
        };
        assert_eq!((why.about(), &*why.rule), (About::StackPointer, rule));
        // For good.
        assert_eq!(run.rules().unwrap_err(), error);
        drop(run);
        let again = Run::resume(model, &folder, RUN, &folder.join("rules"), settings());
        assert_eq!(again.err(), Some(error));
    }
}

/// Exchanges two texts in the log, as if the prover had said the same about the other one.
fn replace_in_log(folder: &Path, old: &str, new: &str) {
    let text = fs::read_to_string(log(folder)).unwrap();
    assert!(text.contains(old), "{text}");
    fs::write(log(folder), text.replace(old, new)).unwrap();
}

/// As in an old log, which has only the names beside the proofs.
fn without_texts_of_proofs(folder: &Path) {
    edit(folder, |line| {
        let events = line["event"].as_object_mut().into_iter().flatten();
        let proofs = events.filter_map(|(_, event)| event.get_mut("proofs"));
        for proof in proofs.filter_map(Value::as_array_mut).flatten() {
            let proof = proof.as_object_mut().unwrap();
            assert!(proof.remove("text").is_some());
            proof.remove("answer");
        }
    });
}

/// Q355: the prover called a rule wrong, and later proves it, or the other way round. The run
/// does not have the rule.
#[test]
fn a_rule_that_is_wrong_and_proved_ends_the_run() {
    let model = model("toymin");
    let good = ADD.replace("select add", "select other");
    let bad = good.replace("  ADD rd", "  SUB rd");
    for (index, (first_good, is_submitted, is_old, then_submit)) in [
        (false, false, false, true),
        (false, false, true, false),
        (false, true, false, false),
        (false, true, true, true),
        (true, false, false, true),
        (true, false, true, false),
        (true, true, false, false),
        (true, true, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = folder(&format!("wrong-and-proved-{index}"));
        let run = start_alone(model, &folder);
        let (first, then) = match first_good {
            true => (ADD.to_owned(), &bad),
            false => (ADD.replace("  ADD rd", "  SUB rd"), &good),
        };
        match is_submitted {
            false => _ = check(&run, &first).unwrap(),
            true if first_good => {
                let added = add(&run, "a", &[&first]);
                let kept = "select kept\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
                assert!(replace(&run, "a", &[&id("add", &added)], &[kept]).is_done);
            }
            true => {
                let refused = change(&run, "a", "submit_rule", json!({ "rules": first }));
                assert!(!refused.is_done);
            }
        }
        // The same answer again is fine, also with another name.
        let same = first.replace("select add", "select same");
        check(&run, &same).unwrap();
        drop(run);
        let of = |name| format!("  {name} rd=$dst ra=$a");
        let (old, new) = match first_good {
            true => (of("ADD"), of("SUB")),
            false => (of("SUB"), of("ADD")),
        };
        replace_in_log(&folder, &old, &new);
        if is_old {
            without_texts_of_proofs(&folder);
        }
        let last = lines(&folder).len();
        let run = resume(model, &folder);
        assert!(!names(&run).contains(&"add".into()));
        let error = match then_submit {
            true => run.call_json("a", "submit_rule", &json!({ "rules": then })),
            false => check(&run, then),
        };
        let error = error.unwrap_err();
        let both = match first_good {
            true => "`proved` before, and now `wrong: ",
            false => "`wrong` before, and now `proved`",
        };
        let line = format!("The earlier answer is in line {last} of the log");
        for part in ["SERIOUS MISTAKE", "the rule `other`", both, &line] {
            assert!(error.contains(part), "{index}: {part}\n{error}");
        }
        let [why] = &contradictions(&folder)[..] else {
            panic!("{error}");
        };
        assert_eq!((why.about(), &why.rule), (About::Rule, then));
        assert_eq!(run.rules().unwrap_err(), error);
        drop(run);
        let again = Run::resume(model, &folder, RUN, &folder.join("rules"), settings());
        assert_eq!(again.err(), Some(error));
    }
}

/// The condition belongs to the rule: without it, this one is wrong for most constants.
#[test]
fn a_rule_with_another_condition_is_another_rule() {
    let folder = folder("another-condition");
    let run = start_alone(model("toymin"), &folder);
    let small = "select small\n  (add $a #c)\n  if c >= 0 && c < 100\n  \
                 ADDI rd=$dst ra=$a imm=c & 0xff";
    let always = small.replace("  if c >= 0 && c < 100\n", "");
    for (rule, expected) in [(&*always, "wrong"), (small, "proved"), (&*always, "wrong")] {
        check(&run, rule).unwrap();
        let last = lines(&folder).pop().unwrap();
        let proofs = &last.event.questions().unwrap().proofs;
        let answers = proofs.iter().map(|proof| json!(proof.answer));
        assert_eq!(answers.collect::<Vec<_>>(), [expected]);
    }
    add(&run, "a", &[small]);
    assert!(contradictions(&folder).is_empty());
}

/// Q355, if the run still has the rule. Then the answer when it continues is compared.
#[test]
fn a_rule_of_the_run_that_was_wrong_before_ends_it() {
    let model = model("toymin");
    let folder = folder("wrong-before");
    let run = start_alone(model, &folder);
    check(&run, &ADD.replace("  ADD rd", "  SUB rd")).unwrap();
    add(&run, "a", &[ADD, SUB]);
    drop(run);
    let honest = fs::read_to_string(log(&folder)).unwrap();
    assert_eq!(names(&resume(model, &folder)), ["add", "sub"]);
    for is_old in [false, true] {
        fs::write(log(&folder), &honest).unwrap();
        replace_in_log(&folder, "(add $a $b)\\n  SUB rd", "(add $a $b)\\n  ADD rd");
        if is_old {
            without_texts_of_proofs(&folder);
        }
        let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).err();
        let error = error.unwrap();
        assert!(
            error.contains("`wrong` before, and now `proved`"),
            "{error}"
        );
        let [why] = &contradictions(&folder)[..] else {
            panic!("{error}");
        };
        assert_eq!((why.about(), &*why.rule), (About::Rule, ADD));
        let first = lines(&folder).into_iter().find(|line| {
            let asked = line.event.questions();
            asked.is_some_and(|all| !all.proofs.is_empty())
        });
        assert_eq!(why.earlier.as_ref().unwrap().line, first.unwrap().number);
    }
}

/// Q308 and Q317, with an answer in the log about a rule that the run still has: one that is
/// not proved in time and one that is wrong must not hide the contradiction about another.
#[test]
fn nothing_hides_a_contradiction_about_another_rule() {
    const OR: &str = "select or\n  (or $a $b)\n  OR rd=$dst rs1=$a rs2=$b";
    let model = model("toymixed");
    let folder = folder("contradicts-hidden");
    let finished = folder.join("rules");
    let file = finished.join("toymixed").join(RUN).join("toymixed.proofs");
    let run = start_alone(model, &folder);
    // After a wrong rule, no later one is asked, so the wrong one is the last.
    add(&run, "a", &[COPY_FOR_CADD, TWICE, OR]);
    run.write_unfinished(&finished, &versions(model)).unwrap();
    drop(run);
    let honest = [&log(&folder), &file].map(|file| fs::read_to_string(file).unwrap());
    let reset = || {
        fs::write(log(&folder), &honest[0]).unwrap();
        fs::write(&file, &honest[1]).unwrap();
    };
    let try_again =
        |settings: Settings| Run::resume(model, &folder, RUN, &finished, settings).err();
    let mut late = settings();
    late.proof_limit = Duration::ZERO;
    // Without the contradiction, this can be tried again.
    let error = try_again(late.clone()).unwrap();
    assert!(error.contains("not again"), "{error}");
    assert!(contradictions(&folder).is_empty());

    say_the_opposite(&folder, "twice");
    let error = try_again(late).unwrap();
    assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
    let about = |all: Vec<Contradiction>| {
        let all = all.iter().map(|why| (why.about(), why.rule.clone()));
        all.collect::<Vec<_>>()
    };
    let twice = (About::StackPointer, TWICE.to_owned());
    assert_eq!(about(contradictions(&folder)), [twice.clone()]);

    reset();
    say_the_opposite(&folder, "twice");
    let wrong = OR.replace("  OR", "  XOR");
    edit(&folder, |line| {
        if let Some(changed) = line["event"].get_mut("changed") {
            changed["added"][2] = wrong.clone().into();
        }
    });
    let error = try_again(settings()).unwrap();
    assert!(
        error.contains("`or`") && error.contains("`twice`"),
        "{error}"
    );
    assert_eq!(
        about(contradictions(&folder)),
        [(About::Rule, wrong), twice]
    );
    let stored = fs::read_to_string(&file).unwrap();
    let line = stored.lines().find(|line| line.starts_with("twice "));
    assert!(line.unwrap().contains(" not-sp contradicted "), "{stored}");

    // The rule itself is asked about too, and can be wrong as well.
    reset();
    replace_in_log(&folder, "(add $a #c)", "(xor $a #c)");
    say_the_opposite(&folder, "twice");
    let error = try_again(settings()).unwrap();
    let both = TWICE.replace("(add", "(xor");
    assert_eq!(
        about(contradictions(&folder)),
        [(About::Rule, both.clone()), (About::StackPointer, both)],
        "{error}"
    );
}

/// Q317. The run has written its files, and continues before the contradiction. While a
/// `vb prove` is at work, the file cannot get it, and the message says so. The next
/// `--continue` makes up for it. The file can also have the rule under another name (Q357).
#[test]
fn a_continued_run_knows_its_files() {
    let model = model("toymixed");
    let folder = folder("contradicts-files");
    let finished = folder.join("rules");
    let file = finished.join("toymixed").join(RUN).join("toymixed.proofs");
    let renamed = TWICE.replace("select twice", "select again");
    for (is_locked, rule) in [(false, TWICE), (true, &renamed), (false, &renamed)] {
        let _ = fs::remove_dir_all(&folder);
        let run = start_alone(model, &folder);
        add(&run, "a", &[COPY_FOR_CADD]);
        let added = add(&run, "a", &[TWICE]);
        run.write_unfinished(&finished, &versions(model)).unwrap();
        // The files still have the rule, but nothing asks about it when the run continues.
        let id = json!({ "rule": id("twice", &added) });
        assert!(change(&run, "a", "remove_rule", id).is_done);
        drop(run);
        say_the_opposite(&folder, "twice");
        let run = resume(model, &folder);
        let is_stored = || {
            let text = fs::read_to_string(&file).unwrap();
            let line = text.lines().find(|line| line.starts_with("twice "));
            line.unwrap().contains(" not-sp contradicted ")
        };
        assert!(!is_stored());
        let lock = is_locked.then(|| proofs::Lock::of(&file.with_extension("rules")).unwrap());
        let error = check(&run, rule).unwrap_err();
        assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
        assert!(!error.contains("does not have this rule"), "{error}");
        for part in ["`vb prove` may be at work", "does not say this"] {
            assert_eq!(error.contains(part), is_locked, "{error}");
        }
        assert_eq!(is_stored(), !is_locked);
        drop((run, lock));
        let again = Run::resume(model, &folder, RUN, &finished, settings()).err();
        let again = again.unwrap();
        assert!(again.starts_with("SERIOUS MISTAKE"), "{again}");
        assert!(!again.contains("does not say this"), "{again}");
        assert!(is_stored());
    }
}

/// Q382. A `vb prove` is at work while the run writes its files again and then finds a
/// contradiction. The old answers must not replace it.
#[test]
fn old_proofs_do_not_replace_those_of_a_run() {
    let model = model("toymixed");
    let folder = folder("replaced-files");
    let finished = folder.join("rules");
    let file = finished.join("toymixed").join(RUN).join("toymixed.proofs");
    let run = start_alone(model, &folder);
    add(&run, "a", &[COPY_FOR_CADD, TWICE]);
    run.write_unfinished(&finished, &versions(model)).unwrap();
    // `vb prove` starts here.
    let lock = proofs::Lock::of(&file.with_extension("rules")).unwrap();
    let old = ProofFile::read(&fs::read_to_string(&file).unwrap()).unwrap();
    let mut saver = lock.saver(&file, Some(&old));
    saver.save(&old).unwrap();

    add(&run, "a", &[OR]);
    run.write_unfinished(&finished, &versions(model)).unwrap();
    drop(run);
    say_the_opposite(&folder, "twice");
    let error = Run::resume(model, &folder, RUN, &finished, settings()).err();
    let error = error.unwrap();
    assert!(error.starts_with("SERIOUS MISTAKE"), "{error}");
    assert!(!error.contains("does not say this"), "{error}");
    let new = fs::read_to_string(&file).unwrap();
    assert!(
        new.contains(" not-sp contradicted ") && new.contains("\nor "),
        "{new}"
    );

    // It ends here.
    let error = saver.save(&old).unwrap_err();
    assert!(error.contains("somebody has replaced"), "{error}");
    assert_eq!(fs::read_to_string(&file).unwrap(), new);
}

/// An old log has a line for each rule, which does not say what it is about. The rule then
/// counts as wrong.
#[test]
fn reads_the_contradictions_of_an_old_log() {
    let model = model("toymin");
    let folder = folder("contradicts-old-log");
    let finished = folder.join("rules");
    let file = finished.join("toymin").join(RUN).join("toymin.proofs");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD, SUB, XOR]);
    run.write_unfinished(&finished, &versions(model)).unwrap();
    drop(run);
    let honest = fs::read_to_string(&file).unwrap();
    let mut text = fs::read_to_string(log(&folder)).unwrap();
    for (reason, rule) in [("first", ADD), ("second", XOR)] {
        let line = json!({
            "number": text.lines().count(),
            "milliseconds": 0,
            "event": { "contradicted": { "reason": reason, "rule": rule } },
        });
        text += &format!(
            "{line}
"
        );
    }
    fs::write(log(&folder), &text).unwrap();
    let error = Run::resume(model, &folder, RUN, &finished, settings()).err();
    assert_eq!(
        error.unwrap(),
        "first
second"
    );
    let expected = with_answer(&honest, "add", "wrong contradicted");
    let expected = with_answer(&expected, "xor", "wrong contradicted");
    assert_eq!(fs::read_to_string(&file).unwrap(), expected);
    assert_eq!(fs::read_to_string(log(&folder)).unwrap(), text);
}

/// Q308. Nobody has changed this log.
#[test]
fn the_log_says_what_gives_the_answers() {
    let model = model("toymin");
    let folder = folder("versions-in-log");
    drop(start(model, &folder));
    drop(resume(model, &folder));
    let events = lines(&folder).into_iter().map(|line| line.event);
    let provers = events.map(|event| match event {
        Event::Started { prover, .. } | Event::Continued { prover, .. } => prover,
        other => panic!("{other:?}"),
    });
    let now = search::Versions::current();
    assert_eq!(provers.collect::<Vec<_>>(), [Some(now.clone()), Some(now)]);
}

/// Q317. The log and the file have a wrong rule with a proof, as if the prover had made a
/// mistake before.
#[test]
fn a_rule_that_is_wrong_now_is_wrong_in_the_file() {
    const OR: &str = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
    let model = model("toymin");
    let folder = folder("wrong-in-file");
    let finished = folder.join("rules");
    let file = finished.join("toymin").join(RUN).join("toymin.proofs");
    let run = start(model, &folder);
    assign_all(&run, "a");
    add(&run, "a", &[ADD, OR]);
    run.write_unfinished(&finished, &versions(model)).unwrap();
    drop(run);
    let honest = fs::read_to_string(&file).unwrap();
    replace_in_log(&folder, "  OR rd", "  XOR rd");
    let before = fs::read_to_string(log(&folder)).unwrap();
    let mut set = RuleSet::parse(model, &format!("{ADD}\n\n{WRONG}\n")).unwrap();
    let hash = proofs::rule_hash(model, &set.rules[1], None).unwrap();
    let lines = honest.lines().map(|line| {
        let words: Vec<_> = line.split(' ').collect();
        match words[0] {
            "or" => line.replace(words[1], &hash),
            _ => line.into(),
        }
    });
    let mistaken = lines.collect::<Vec<_>>().join("\n") + "\n";
    let allow = |set: &mut RuleSet| {
        let file = ProofFile::read(&fs::read_to_string(&file).unwrap()).unwrap();
        file.allow(model, &versions(model), set, Allowed::default())
    };
    for (old, new) in [
        (
            &mistaken,
            with_answer(&mistaken, "or", "wrong contradicted"),
        ),
        // The file has another rule with this name.
        (&honest, honest.clone()),
    ] {
        fs::write(log(&folder), &before).unwrap();
        fs::write(&file, old).unwrap();
        if old == &mistaken {
            assert!(allow(&mut set).is_ok());
        }
        let error = Run::resume(model, &folder, RUN, &finished, settings()).err();
        let error = error.unwrap();
        for part in [
            "the rule `or` was proved before",
            "The earlier answer is in line",
        ] {
            assert!(error.contains(part), "{error}");
        }
        let [why] = &contradictions(&folder)[..] else {
            panic!("{error}");
        };
        assert_eq!((why.about(), &*why.rule), (About::Rule, WRONG));
        assert_eq!(fs::read_to_string(&file).unwrap(), new);
        // Q357: then nothing else would say it.
        let is_missing = "does not have this rule, with any names, so it does not say this: `or`";
        assert_eq!(error.contains(is_missing), old == &honest, "{error}");
    }
    fs::write(&file, with_answer(&mistaken, "or", "wrong contradicted")).unwrap();
    set = RuleSet::parse(model, &format!("{ADD}\n\n{WRONG}\n")).unwrap();
    let error = allow(&mut set).unwrap_err();
    assert!(error.contains("the stored answer is `wrong`"), "{error}");
}

/// The file with the proofs keeps "yes", "no" and "no answer in time" apart.
#[test]
fn the_proofs_say_what_may_move_the_stack_pointer() {
    let model = arm();
    let folder = folder("stack-pointer-proofs");
    let rules = folder.join("rules");
    let versions = Versions::new(model, "isa-arm").unwrap();
    let written = |run: &Run| {
        run.write_unfinished(&rules, &versions).unwrap();
        let file = rules.join("arm7tdmi").join(RUN).join("arm7tdmi.proofs");
        let file = ProofFile::read(&fs::read_to_string(file).unwrap()).unwrap();
        let answers = file.entries.into_iter().map(|entry| match entry.answer {
            proofs::Answer::Proved { stack_pointer, .. } => (entry.name, stack_pointer),
            other => panic!("{other:?}"),
        });
        Vec::from_iter(answers)
    };
    // Random inputs show the "no" without the solver.
    let expected = |equal| {
        [("lower", StackPointer::MustNot), ("equal", equal)]
            .map(|(name, answer)| (name.into(), Some(answer)))
    };
    let mut late = settings();
    late.stack_pointer_limit = Duration::ZERO;
    let run = Run::start(model, &folder, RUN, late).unwrap();
    assign_all(&run, "a");
    add(&run, "a", &[COPIED, EQUAL]);
    assert_eq!(written(&run), expected(StackPointer::Unknown));
    drop(run);
    assert_eq!(
        written(&resume(model, &folder)),
        expected(StackPointer::May)
    );
}

/// A rule that names the stack pointer needs an answer, because it is part of the proof.
#[test]
fn a_rule_for_the_stack_pointer_needs_its_full_proof() {
    let steps = |first: &str, second: &str| {
        format!(
            "select steps\n  (add sp #c) -> sp\n  if c >= -1000 && c <= 1000\n  \
             ADDI rd=sp ra=sp imm={first}\n  ADDI rd=sp ra=sp imm={second}"
        )
    };
    let folder = folder("stack-pointer-named");
    let mut settings = settings();
    settings.stack_pointer_limit = Duration::ZERO;
    let run = Run::start(model("toymin"), &folder, RUN, settings.clone()).unwrap();
    assign_all(&run, "a");
    let wrong = submit(&run, "a", &[&steps("1024", "c - 1024")]);
    assert!(
        !wrong.is_done && reasons(&folder) == [Reason::Wrong],
        "{wrong:?}"
    );
    drop(run);
    settings.proof_limit = Duration::ZERO;
    let run = Run::resume(
        model("toymin"),
        &folder,
        RUN,
        &folder.join("rules"),
        settings,
    )
    .unwrap();
    let unknown = submit(&run, "a", &[&steps("c", "0")]);
    assert!(
        !unknown.is_done && reasons(&folder) == [Reason::Unknown],
        "{unknown:?}"
    );
    assert_eq!(names(&run), [""; 0]);
}

/// `tests/logs` has logs that the version before the question about the stack pointer
/// wrote (commit 638c15f). Everything in them is checked as in a new run.
#[test]
fn reads_or_refuses_the_log_of_an_older_version() {
    let folder = folder("older-version");
    let write = |text: &str| {
        fs::create_dir_all(folder.join(RUN)).unwrap();
        fs::write(log(&folder), text).unwrap();
    };
    let old = include_str!("logs/unsafe-stack-pointer.jsonl");
    assert!(old.contains(r#"{"name":"adding -8 to `sp`","problem":null,"state":"covered"}"#));
    write(old);
    let run = resume(arm(), &folder);
    assert_eq!(names(&run), ["copy", "lower"]);
    assert_eq!(state(&run, "a copy to `sp`"), State::Covered);
    assert_eq!(state(&run, LOWER), State::Open);
    drop(run);

    // Other code can change `r5` between the instructions.
    let old = include_str!("logs/changed-register.jsonl");
    assert!(old.contains(r#""is_done":true"#));
    write(old);
    let error = Run::resume(
        model("toymin"),
        &folder,
        RUN,
        &folder.join("rules"),
        settings(),
    )
    .err();
    let error = error.expect("the rule is refused today");
    assert!(
        error.contains("line 4 of the log") && error.contains("`r5`"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(log(&folder)).unwrap(), old);
}

/// Random inputs refuse a wrong rule before anything asks the solver, also about the work
/// list. They never accept one: what they cannot test still needs a proof.
#[test]
fn random_inputs_come_before_the_solver() {
    let slow = model_within("toymin", Duration::ZERO);
    let folder = folder("random");
    let run = Run::start(slow, &folder, RUN, Settings::new(Duration::ZERO)).unwrap();
    assign_all(&run, "a");
    let wrong = CONSTANT.replace("ORI", "ANDI");
    let changed = submit(&run, "a", &[ADD, &wrong, WRONG]);
    let rules: Vec<_> = changed.rules.iter().map(|rule| &*rule.name).collect();
    assert_eq!(rules, ["constant", "or"]);
    assert_eq!(reasons(&folder), [Reason::Wrong]);
    // The log has the example of each.
    let Event::Answered { questions, .. } = lines(&folder).pop().unwrap().event else {
        panic!("the last line is the answer");
    };
    let tested: Vec<_> = questions
        .proofs
        .iter()
        .map(|proof| &*proof.tested)
        .collect();
    let examples = changed.rules.iter().map(|rule| match &rule.problem {
        Some(NotProved::Wrong(example)) => &**example,
        other => panic!("{other:?}"),
    });
    assert_eq!(tested, examples.collect::<Vec<_>>());
    // It would also break an entry, and the example is more helpful.
    submit(&run, "a", &[&EQ.replace("XOR", "OR")]);
    assert_eq!(reasons(&folder), [Reason::Wrong]);
    drop(run);

    let run = resume(model("toymin"), &folder);
    let rare = |form: &str| {
        format!("select rare\n  (add $a #c)\n  if c - 1000 == 234\n  {form} rd=$dst ra=$a imm=c")
    };
    submit(&run, "a", &[&rare("XORI")]);
    assert_eq!(reasons(&folder), [Reason::Wrong]);
    add(&run, "a", &[&rare("ADDI")]);
    let never = rare("ADDI").replace("c - 1000 == 234", "c < 0 && c > 0");
    let never = never.replace("rare", "never");
    submit(&run, "a", &[&never]);
    assert_eq!(reasons(&folder), [Reason::ProofError]);
    // The prover answers for each rule, also after one that is not proved.
    let other = rare("XORI").replace("rare", "other");
    let changed = submit(&run, "a", &[&other, &never]);
    assert_eq!(reasons(&folder), [Reason::Wrong, Reason::ProofError]);
    assert_eq!(changed.rules.len(), 2);
    assert_eq!(names(&run), ["rare"]);

    // An agent hears if they tested a rule only near its own numbers, and that this is no
    // error. The log has it too.
    let near = rare("ADDI").replace("c - 1000 == 234", "c == 0x1235");
    let changed = add(&run, "a", &[&near.replace("rare", "near"), ADD]);
    let shown = changed
        .rules
        .iter()
        .map(|rule| rule.random_inputs.as_deref());
    let [Some(near), None] = shown.collect::<Vec<_>>()[..] else {
        panic!("{:?}", changed.rules);
    };
    assert!(near.starts_with("it passed only near its own numbers: 1000 inputs passed there"));
    assert!(near.ends_with(". This is no error. The proof decides."));
    let Event::Answered { questions, .. } = lines(&folder).pop().unwrap().event else {
        panic!("the last line is the answer");
    };
    let logged = questions
        .proofs
        .iter()
        .map(|proof| proof.only_near.is_some());
    assert_eq!(logged.collect::<Vec<_>>(), [true, false]);
}

/// An optional entry that was covered may not become undecided, but one that was not may.
#[test]
fn a_covered_entry_stays_decided() {
    let model = model("toymin");
    let folder = folder("undecided");
    let run = start_alone(model, &folder);
    let all: Vec<_> = known(model).into_iter().map(|(text, _)| text).collect();
    let texts: Vec<_> = all.iter().map(|text| &**text).collect();
    // More than one submission may have.
    for part in texts.chunks(settings().submission_rules) {
        add(&run, "a", part);
    }
    let rotate = "rewrite rotl_b\n  (rotl $a $b)\n  \
                  (or (shl $a (and $b 31)) (shru $a (and (sub 0 $b) 31)))";
    // This is right, but the operation only grows.
    let slowly = "rewrite rotl_c\n  (rotl $a $b)\n  (rotl (xor $a 0) $b)";
    let state = || entry(&run, "`rotl`").entry.state;
    let first = add(&run, "a", &[rotate]);
    assert_eq!(state(), State::Covered);

    let rotate_id = id("rotl_b", &first);
    let changed = replace(&run, "a", &[&rotate_id], &[slowly]);
    let [reason] = &changed.refused[..] else {
        panic!("{changed:?}");
    };
    assert!(reason.starts_with("`rotl` is covered now"), "{reason}");
    assert!(reason.contains("`rotl_c` 21 times"), "{reason}");
    assert_eq!(reasons(&folder), [Reason::Uncovers]);
    assert_eq!(state(), State::Covered);

    // What counts is the state after the whole submission. This one leaves it open first.
    let remove = |id: RuleId| change(&run, "a", "remove_rule", json!({ "rule": id }));
    assert!(!remove(rotate_id.clone()).is_done);
    // The compiler does without the new one, so the old one is enough.
    assert!(replace(&run, "a", &[&rotate_id], &[rotate, slowly]).is_done);
    assert_eq!(state(), State::Covered);
    assert_eq!(names(&run).len(), all.len() + 2);
    drop(run);

    // From open to undecided, and other rules can still come.
    let folder = common::folder("undecided-first");
    let run = start_alone(model, &folder);
    let state = || entry(&run, "`rotl`").entry.state;
    let (last, others) = texts.split_last().unwrap();
    add(&run, "a", others);
    assert_eq!(state(), State::Open);
    let new = add(&run, "a", &[slowly]);
    assert_eq!(state(), State::Undecided);
    let rotl = new.entries.iter().find(|entry| entry.name == "`rotl`");
    assert_eq!(rotl.unwrap().state, State::Undecided);
    add(&run, "a", &[last]);
    assert_eq!(state(), State::Undecided);
    add(&run, "a", &[rotate]);
    assert_eq!(state(), State::Covered);
}

/// Also for an entry that is open, because such a rule would later stand in the way of a
/// right one.
#[test]
fn rewrites_that_lead_back_are_refused_at_once() {
    let folder = folder("endless");
    let run = start_alone(model("toymin"), &folder);
    let rewrite = |name: &str, pattern: &str, replacement: &str| {
        format!("rewrite {name}\n  {pattern}\n  {replacement}")
    };
    let refused = |changed: Changed, parts: &[&str]| {
        assert!(!changed.is_done);
        let [reason] = &changed.refused[..] else {
            panic!("{changed:?}");
        };
        assert!(parts.iter().all(|part| reason.contains(part)), "{reason}");
        assert_eq!(reasons(&folder), [Reason::Breaks]);
    };
    let itself = rewrite("same", "(rotl $a #c)", "(rotl $a #c)");
    let text = "the rewrite `same` leads back to itself, for example the pattern of `same` for #c";
    refused(
        submit(&run, "a", &[&itself]),
        &[text, "no other rule helps"],
    );
    assert_eq!(entry(&run, "`rotl`").entry.state, State::Open);

    // Each one alone ends, but not both.
    let left = rewrite("left", "(rotl $a #c)", "(rotr $a #(-c & 31))");
    let right = rewrite("right", "(rotr $a #c)", "(rotl $a #(-c & 31))");
    let both = submit(&run, "a", &[&left, &right]);
    refused(both.clone(), &["the rewrites `", "lead back to each other"]);
    assert!(
        ["`left`", "`right`"]
            .iter()
            .all(|name| both.refused[0].contains(name))
    );
    assert!(!both.refused[0].contains("In the run already"), "{both:?}");
    let first = add(&run, "a", &[&left]);
    let number = first.number.unwrap();
    let other = format!("In the run already: `left` with the number {number}. ");
    refused(submit(&run, "a", &[&right]), &["`right`", &other]);
    assert_eq!(names(&run), ["left"]);
    // As the answer says, the other one can go instead.
    let right = replace(&run, "a", &[&id("left", &first)], &[&right]);
    assert!(right.is_done, "{right:?}");
    assert_eq!(names(&run), ["right"]);

    // These end, the last one after millions of steps.
    let ends = rewrite("ends", "(rotl $a #c)\n  if c > 31", "(rotl $a #(c & 31))");
    let ends = add(&run, "a", &[&ends]);
    let slowly = rewrite("slowly", "(rotl $a #c)\n  if c > 31", "(rotl $a #(c - 32))");
    assert!(replace(&run, "a", &[&id("ends", &ends)], &[&slowly]).is_done);
    assert_eq!(names(&run), ["right", "slowly"]);
}

/// It counts what was covered before, not only what was open.
#[test]
fn a_covered_entry_does_not_break() {
    const NE: &str = "select ne\n  (ne $a $b)\n  XOR rd=$t ra=$a rb=$b\n  \
                      SLTIU rd=$u ra=$t imm=1\n  XORI rd=$dst ra=$u imm=1";
    let folder = folder("covered-to-broken");
    let run = start_alone(model("toymin"), &folder);
    let both = add(&run, "a", &[EQ, NE]);
    assert_eq!(entry(&run, "`ne`").entry.state, State::Covered);
    // Without it, the compiler makes `ne` from `eq` and `xor`, and nothing covers `xor`.
    let refused = change(&run, "a", "remove_rule", json!({ "rule": id("ne", &both) }));
    assert_eq!(refused.refused.len(), 1, "{refused:?}");
    let reason = &refused.refused[0];
    assert!(reason.starts_with("`ne` would break: "), "{reason}");
    assert_eq!(reasons(&folder), [Reason::Breaks]);
    assert_eq!(names(&run), ["eq", "ne"]);
}

/// The solver also answers questions about all rules together. Without an answer, nobody
/// may hear that the rules are bad, or see them accepted.
#[test]
fn no_answer_about_the_work_list_is_no_refusal() {
    let slow = model_within("toymin", Duration::ZERO);
    let folder = folder("questions");
    let run = start_alone(slow, &folder);
    let before = run.work_list().unwrap();
    // These need no question.
    add(&run, "a", &[ADD]);
    let submission = json!({ "rules": CONSTANT });
    let error = run.call_json("a", "submit_rule", &submission).unwrap_err();
    let start = "toymin: the solver has no answer, because the time for one question ran out";
    assert!(error.starts_with(start), "{error}");
    assert!(error.ends_with("Nothing was changed"), "{error}");
    assert_eq!(reasons(&folder), [Reason::NoAnswer]);
    assert_eq!(names(&run), ["add"]);
    let is_covered = |name: &str| {
        let list = run.work_list().unwrap();
        let entry = list.entries.iter().find(|entry| entry.name == name);
        entry.unwrap().state == State::Covered
    };
    assert!(is_covered("`add`") && !is_covered("a constant"));
    assert_eq!(before.entries.len(), run.work_list().unwrap().entries.len());
    drop(run);

    // With enough time, the same rule is right, and the log has both limits.
    let model = model("toymin");
    let run = resume(model, &folder);
    add(&run, "a", &[CONSTANT]);
    drop(run);
    let limits = lines(&folder)
        .into_iter()
        .filter_map(|line| match line.event {
            Event::Started {
                question_seconds, ..
            }
            | Event::Continued {
                question_seconds, ..
            } => Some(question_seconds),
            _ => None,
        });
    assert_eq!(limits.collect::<Vec<_>>(), [0.0, 60.0]);

    // A run does not continue with a list that nobody could decide, but it can later.
    let error = Run::resume(slow, &folder, RUN, &folder.join("rules"), settings())
        .err()
        .unwrap();
    assert!(error.starts_with(start), "{error}");
    assert_eq!(names(&resume(model, &folder)), ["add", "constant"]);
}

/// The program can be killed between writing the folder and the last line of the log.
#[test]
fn ends_a_run_that_was_killed_while_it_ended() {
    let model = model("toymin");
    let folder = folder("ending");
    let rules = folder.join("rules");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    let before = fs::read(log(&folder)).unwrap();
    run.finish(&rules, &versions(run.model())).unwrap();
    drop(run);
    // The log has the method and the times of these proofs, too.
    let mut last = lines(&folder).into_iter().rev().map(|line| line.event);
    assert!(matches!(last.next(), Some(Event::Finished)));
    assert!(matches!(last.next(), Some(Event::Ending)));
    // The files that can be in the folder from now on.
    let Some(Event::Writing { files }) = last.next() else {
        panic!("the files come before the end");
    };
    assert_eq!(files.len(), 3);
    for (name, text) in files {
        let path = rules.join("toymin").join(RUN).join(name);
        assert_eq!(fs::read_to_string(path).unwrap(), text);
    }
    let Some(Event::ProvedAgain(questions)) = last.next() else {
        panic!("the proofs come before the end");
    };
    let [proof] = &questions.proofs[..] else {
        panic!("{questions:?}");
    };
    assert!(proof.rule == "add" && proof.solver.method.is_some());
    assert!(proof.solver.bits_milliseconds.is_some(), "{proof:?}");
    fs::write(log(&folder), before).unwrap();
    let run = resume(model, &folder);
    run.finish(&rules, &versions(run.model())).unwrap();
    // Not if somebody else wrote it.
    drop(run);
    let file = rules.join("toymin").join(RUN).join("toymin.rules");
    fs::write(&file, WRONG).unwrap();
    let error = resume(model, &folder)
        .finish(&rules, &versions(model))
        .unwrap_err();
    assert!(error.contains("has other files already"), "{error}");
    assert_eq!(fs::read_to_string(file).unwrap(), WRONG);
}

/// Wherever the program is killed while it replaces the files, they are the old ones or
/// the new ones together, or are written again.
#[test]
fn files_of_an_unfinished_run_are_replaced_as_a_whole() {
    let model = model("toymin");
    let folder = folder("unfinished");
    let rules = folder.join("rules");
    let written = rules.join("toymin").join(RUN);
    let beside = |what: &str| written.with_file_name(format!(".{RUN}.{what}"));
    let text = || fs::read_to_string(written.join("toymin.rules")).unwrap();
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    let missing = run
        .write_unfinished(&rules, &versions(run.model()))
        .unwrap();
    assert!(!missing.is_empty() && written.join("INCOMPLETE.txt").exists());
    assert!(text().contains("select add") && !text().contains("select sub"));
    // Nothing is new, so the log does not get the files again.
    let before = fs::read(log(&folder)).unwrap();
    assert_eq!(
        run.write_unfinished(&rules, &versions(run.model()))
            .unwrap(),
        missing
    );
    assert_eq!(fs::read(log(&folder)).unwrap(), before);

    // The run goes on.
    add(&run, "a", &[SUB]);
    drop(run);
    let is_replaced = || {
        let run = resume(model, &folder);
        run.write_unfinished(&rules, &versions(run.model()))
            .unwrap();
        assert!(text().contains("select add") && text().contains("select sub"));
        assert_eq!(fs::read_dir(&written).unwrap().count(), 3);
        assert!(!beside("new").exists() && !beside("old").exists());
    };
    // It was killed while it wrote the new files, which has not changed the old ones.
    fs::create_dir(beside("new")).unwrap();
    fs::write(beside("new").join("toymin.rules"), "half").unwrap();
    fs::write(beside("new").join("another"), "").unwrap();
    assert!(!text().contains("select sub"));
    is_replaced();
    // Between the two steps of the exchange.
    fs::rename(&written, beside("old")).unwrap();
    is_replaced();
    // Before it had deleted the old ones.
    fs::create_dir(beside("old")).unwrap();
    is_replaced();

    // Files that this run did not write stay, also at its end: other rules, only other
    // proofs, or one more file.
    let run = resume(model, &folder);
    for name in ["toymin.rules", "toymin.proofs", "notes.txt"] {
        let file = written.join(name);
        let ours = fs::read_to_string(&file).ok();
        fs::write(&file, WRONG).unwrap();
        for result in [
            run.write_unfinished(&rules, &versions(run.model())),
            run.finish(&rules, &versions(run.model())),
        ] {
            assert!(result.unwrap_err().contains("has other files already"));
            assert_eq!(fs::read_to_string(&file).unwrap(), WRONG);
        }
        match ours {
            Some(ours) => fs::write(&file, ours).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
    }
    add(&run, "a", &[XOR]);
    run.finish(&rules, &versions(run.model())).unwrap();
    assert!(text().contains("select xor"));
}

/// Otherwise, a change could follow after the restart, and the run could never end,
/// because the folder has other rules.
#[test]
fn a_run_that_was_killed_while_it_ended_accepts_no_change() {
    let model = model("toymin");
    for is_written in [true, false] {
        let folder = folder(&format!("ending-{is_written}"));
        let rules = folder.join("rules");
        let run = start_alone(model, &folder);
        add(&run, "a", &[ADD]);
        run.finish(&rules, &versions(run.model())).unwrap();
        let text = run.rules().unwrap();
        drop(run);
        let all = fs::read_to_string(log(&folder)).unwrap();
        let (before, last) = all.trim_end().rsplit_once('\n').unwrap();
        assert!(last.contains("\"finished\""), "{last}");
        fs::write(log(&folder), before.to_owned() + "\n").unwrap();
        if !is_written {
            fs::remove_dir_all(&rules).unwrap();
        }

        let run = resume(model, &folder);
        let late = submit(&run, "a", &[SUB]);
        assert!(!late.is_done && late.refused[0].starts_with("the run has ended"));
        assert_eq!(reasons(&folder), [Reason::Ended]);
        run.finish(&rules, &versions(run.model())).unwrap();
        let file = rules.join("toymin").join(RUN).join("toymin.rules");
        assert_eq!(fs::read_to_string(file).unwrap(), text);
        assert!(matches!(
            lines(&folder).pop().unwrap().event,
            Event::Finished
        ));
        // Once more is allowed, and changes nothing.
        let count = lines(&folder).len();
        run.finish(&rules, &versions(run.model())).unwrap();
        assert_eq!(lines(&folder).len(), count);
    }

    // If the rules cannot be written, the run goes on, also after a restart.
    let folder = folder("ending-blocked");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    let blocked = folder.join("blocked");
    fs::write(&blocked, "").unwrap();
    assert!(run.finish(&blocked, &versions(run.model())).is_err());
    add(&run, "a", &[SUB]);
    drop(run);
    let run = resume(model, &folder);
    add(&run, "a", &[XOR]);
    run.finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
}

/// The order of the rules needs the cost and the registers of each one, which can fail.
/// That refuses only this submission.
#[test]
fn a_rule_without_a_place_in_the_order_is_refused() {
    let folder = folder("no-order");
    let run = start_alone(model("toyshort"), &folder);
    // More values at the same time than there are registers.
    let values = 0..12;
    let copies: String = values
        .clone()
        .map(|index| format!("  MOV rd=$t{index} rs=$a\n"))
        .collect();
    let sums: String = values
        .map(|index| format!("  ADD rd=$s{index} -> $s{} rs=$t{index}\n", index + 1))
        .collect();
    let rule = format!(
        "select too_many\n  (copy $a)\n{copies}  MOV rd=$s0 rs=$a\n{sums}  MOV rd=$dst rs=$a"
    );
    let submission = json!({ "rules": rule });
    let error = run.call_json("a", "submit_rule", &submission).unwrap_err();
    assert!(
        error.contains("rule `too_many`: there are too few registers"),
        "{error}"
    );
    assert!(error.contains("Nothing was changed"), "{error}");
    assert_eq!(reasons(&folder), [Reason::RuleSet]);
    // Everybody can go on.
    add(
        &run,
        "a",
        &["select copy\n  (copy $a)\n  MOV rd=$dst rs=$a"],
    );
    assert_eq!(names(&run), ["copy"]);
}

/// The generator asks whether an addition of 0 is a copy. Conditions can also be about a
/// constant inside its other operand, for which no value is known then.
#[test]
fn a_condition_on_an_inner_constant_is_accepted() {
    let folder = folder("inner-constant");
    let run = start_alone(model("toymin"), &folder);
    for (index, (pattern, condition, sum)) in [
        (
            "(add (add $a #c) #d)",
            "c >= 0 && d >= 0 && c + d < 0x8000",
            "c + d",
        ),
        ("(add (add $a #c) #d)", "c == 5 && d == 6", "c + d"),
        ("(add (add $a #d) #c)", "d == 5 && c == 6", "c + d"),
        // Only the instruction limits it.
        ("(add (add $a #c) #d)", "d == 0", "c"),
        ("(add #d (add $a #c))", "c == 5 && d == 7", "c + d"),
        (
            "(add (add (add $a #c) #d) #e)",
            "c == 1 && d == 2 && e == 3",
            "c + d + e",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let rule = format!(
            "select sum_{index}\n  {pattern}\n  if {condition}\n  ADDI rd=$dst ra=$a imm={sum}"
        );
        let submission = json!({ "rules": rule });
        let answer = run.call_json("a", "submit_rule", &submission);
        println!("{pattern}, {condition}: {answer:?}");
        let expected = format!("sum_{index}");
        assert_eq!(names(&run).last(), Some(&expected), "{answer:?}");
    }
    assert_eq!(names(&run).len(), 6);
}

/// Only another version of the tool, or somebody who changes the log, can cause this.
#[test]
fn a_run_with_refused_rules_does_not_continue() {
    let model = model("toyshort");
    let folder = folder("refused-rules");
    let run = start_alone(model, &folder);
    let copy = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a";
    let sum = "select branch_sum\n  (branch (eq (add $a $b) $a) @l)\n  \
               ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb=$a\n  BEQ target=@l";
    add(&run, "a", &[copy, sum]);
    drop(run);
    let good = fs::read_to_string(log(&folder)).unwrap();
    let quoted = |text: &str| serde_json::to_string(text).unwrap();
    // Only in the line of the change. The proofs of the submission stay.
    let added = |rules: String| format!(r#""added":[{rules}"#);
    let without = good.replace(&added(quoted(copy) + ","), &added(String::new()));
    assert_ne!(good, without);
    fs::write(log(&folder), &without).unwrap();
    let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings())
        .err()
        .unwrap();
    assert!(
        error.starts_with("`vb generate` refuses the rules of this run"),
        "{error}"
    );
    assert!(error.contains("no rule copies"), "{error}");
    // The log keeps everything, and only says that somebody tried.
    let after = fs::read_to_string(log(&folder)).unwrap();
    let added = after.strip_prefix(&without).expect("nothing is lost");
    assert_eq!(added.lines().count(), 1, "{added}");
    assert!(added.contains("\"continued\""), "{added}");
    fs::write(log(&folder), good).unwrap();
    assert_eq!(names(&resume(model, &folder)), ["copy", "branch_sum"]);
}

#[test]
fn a_changed_log_proves_nothing() {
    let model = model("toymin");
    let folder = folder("changed-log");
    let run = start_alone(model, &folder);
    add(
        &run,
        "a",
        &[ADD, "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b"],
    );
    drop(run);
    let good = fs::read_to_string(log(&folder)).unwrap();
    let wrong = good.replace("OR rd=", "XOR rd=");
    fs::write(log(&folder), &wrong).unwrap();
    for _ in 0..2 {
        // The second time, not even the right log helps: nobody may try again.
        let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings())
            .err()
            .unwrap();
        assert!(
            error.starts_with("SERIOUS MISTAKE: the rule `or`"),
            "{error}"
        );
        let text = fs::read_to_string(log(&folder)).unwrap();
        fs::write(log(&folder), text.replace("XOR rd=", "OR rd=")).unwrap();
    }
    fs::write(log(&folder), &good).unwrap();
    assert_eq!(names(&resume(model, &folder)), ["add", "or"]);

    // Lines that are damaged, missing or twice there.
    let lines: Vec<_> = good.split_inclusive('\n').collect();
    let damaged = [
        good.replacen("\"number\":1", "\"number\":2", 1),
        [&lines[..1], &lines[2..]].concat().concat(),
        [&lines[..2], &lines[1..]].concat().concat(),
        good.replacen('{', "", 1),
        lines[1..].concat(),
    ];
    for text in damaged {
        fs::write(log(&folder), &text).unwrap();
        let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).err();
        assert!(error.expect(&text).contains("log.jsonl: line "));
        assert_eq!(fs::read_to_string(log(&folder)).unwrap(), text);
    }
}

/// A run is for `select` and `rewrite`. Nothing asks the prover about another kind, or the
/// rule would be stored as one that covers nothing.
#[test]
fn a_run_takes_no_combine_rules() {
    const REFUSED: &str = "This run takes only `select` and `rewrite`";
    let model = model("toymin");
    let folder = folder("combine");
    let run = start_alone(model, &folder);
    let swapped = "combine swapped\n  (add $a $b)\n  (add $b $a)";
    let false_one = "combine false\n  (sub $a $b)\n  (sub $b $a)";
    for rules in [swapped, &format!("{ADD}\n\n{swapped}"), false_one] {
        for (tool, expected) in [("submit_rule", &[Reason::Format][..]), ("check", &[])] {
            let error = run.call_json("a", tool, &json!({ "rules": rules }));
            let error = error.unwrap_err();
            let error = json!(error).to_string();
            assert!(error.contains(REFUSED), "{tool}: {error}");
            let name = if rules == false_one {
                "false"
            } else {
                "swapped"
            };
            assert!(error.contains(name), "{error}");
            let Event::Answered { questions, .. } = lines(&folder).pop().unwrap().event else {
                panic!("the last line is the answer");
            };
            assert!(questions.proofs.is_empty(), "{questions:?}");
            assert_eq!(reasons(&folder), expected);
        }
        assert_eq!(names(&run), [""; 0]);
    }
    add(&run, "a", &[ADD]);
    drop(run);

    // Also not from a log that somebody has changed.
    let good = fs::read_to_string(log(&folder)).unwrap();
    let quoted = |text: &str| serde_json::to_string(text).unwrap();
    let changed = good.replace(&quoted(ADD), &quoted(&swapped.replace("swapped", "add")));
    assert_ne!(good, changed);
    fs::write(log(&folder), changed).unwrap();
    let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings())
        .err()
        .unwrap();
    assert!(error.contains(REFUSED), "{error}");
    fs::write(log(&folder), good).unwrap();
    assert_eq!(names(&resume(model, &folder)), ["add"]);
}

/// Everything that the server can read may arrive here, however deeply it is nested.
#[test]
fn a_run_continues_after_nested_arguments() {
    let model = model("toymin");
    let folder = folder("nested");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    let nested = |depth| {
        let arguments = format!("{{\"rules\":{}{}}}", "[".repeat(depth), "]".repeat(depth));
        serde_json::from_str::<Value>(&arguments)
    };
    // The object around the lists counts as well.
    assert!(nested(127).is_err());
    for depth in 110..127 {
        let answer = run.call_json("a", "submit_rule", &nested(depth).unwrap());
        assert!(answer.unwrap_err().contains("expected a string"));
        assert_eq!(reasons(&folder), [Reason::Arguments]);
    }
    let last = lines(&folder).pop().unwrap().event;
    let Event::Malformed { arguments, .. } = last else {
        panic!("{last:?}");
    };
    assert_eq!(
        serde_json::from_str::<Value>(&arguments).unwrap(),
        nested(126).unwrap()
    );
    drop(run);
    assert_eq!(names(&resume(model, &folder)), ["add"]);
}

/// The file of the log is all that a run has on disk. So cutting it off anywhere is the
/// same as killing the program there.
#[test]
fn a_run_continues_wherever_it_was_cut_off() {
    let model = model("toymin");
    let folder = folder("cut");
    let run = start_alone(model, &folder);
    let first = add(&run, "a", &[ADD]);
    submit(&run, "a", &[WRONG]);
    let sum = ADD.replace("add\n", "sum\n");
    assert!(replace(&run, "a", &[&id("add", &first)], &[&sum, SUB]).is_done);
    drop(run);
    let all = fs::read(log(&folder)).unwrap();
    let ends: Vec<_> = (1..=all.len())
        .filter(|end| all[end - 1] == b'\n')
        .collect();
    let around = ends
        .iter()
        .flat_map(|end| [end - 1, *end, end + 1, end + 40]);
    let cuts: BTreeSet<_> = around.filter(|cut| *cut <= all.len()).collect();
    for cut in cuts {
        fs::write(log(&folder), &all[..cut]).unwrap();
        let text = String::from_utf8_lossy(&all[..cut]).into_owned();
        let complete = text.rsplit_once('\n').map_or("", |(lines, _)| lines);
        if complete.is_empty() {
            // Nobody has started this run yet, so somebody can.
            assert!(Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).is_err());
            start(model, &folder);
            continue;
        }
        let expected: &[&str] = match complete.matches("{\"changed\":").count() {
            0 => &[],
            1 => &["add"],
            _ => &["sum", "sub"],
        };
        let run = resume(model, &folder);
        assert_eq!(names(&run), expected, "cut at {cut}");
        // Each call has an answer now, and the run goes on.
        assign_all(&run, "a");
        let attempts = entry(&run, "`add`").attempts;
        let is_answered = |attempt: &Attempt| attempt.answer.is_some() || attempt.error.is_some();
        assert!(attempts.iter().all(is_answered));
        add(&run, "a", &[XOR]);
        drop(run);
        let mut expected = expected.to_vec();
        expected.push("xor");
        assert_eq!(names(&resume(model, &folder)), expected);
    }
}

const KILLED: &str = "VB_TEST_KILLED_RUN";

/// Not a test of its own: the process that the next test kills.
#[test]
fn process_that_is_killed() {
    let Some(folder) = env::var_os(KILLED) else {
        return;
    };
    let folder = Path::new(&folder);
    let model = model("toymin");
    let run = Run::resume(model, folder, RUN, &folder.join("rules"), settings()).unwrap();
    play(model, &run, "a");
}

#[test]
fn a_run_continues_after_it_was_killed() {
    let model = model("toymin");
    let folder = folder("killed");
    let run = start_alone(model, &folder);
    let mut before = names(&run);
    drop(run);
    // The first answer has about 36,000 bytes. Only the last one is after it.
    for more in [1, 700, 5000, 20_000, 33_333, 45_000] {
        let size = || fs::metadata(log(&folder)).unwrap().len();
        let enough = size() + more;
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["process_that_is_killed", "--exact"])
            .env(KILLED, &folder)
            .spawn()
            .unwrap();
        while size() < enough && child.try_wait().unwrap().is_none() {
            thread::sleep(Duration::from_micros(300));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let after = names(&resume(model, &folder));
        assert!(after.starts_with(&before), "{before:?} {after:?}");
        before = after;
    }
    assert!(!before.is_empty());
    let run = resume(model, &folder);
    play(model, &run, "a");
    assert_eq!(run.work_list().unwrap().errors().count(), 0);
}

/// Both see a version of the rules that the other one changes.
#[test]
fn two_submissions_at_the_same_time() {
    let model = model("toymin");
    let folder = folder("same-time");
    let run = start_alone(model, &folder);
    assign_all(&run, "b");
    let both = |a: &[&str], b: &[&str]| {
        thread::scope(|scope| {
            let a = scope.spawn(|| submit(&run, "a", a).is_done);
            let b = scope.spawn(|| submit(&run, "b", b).is_done);
            [a.join().unwrap(), b.join().unwrap()]
        })
    };
    assert_eq!(both(&[ADD], &[XOR]), [true, true]);
    // Only one of two rules with the same name.
    let other = "select sub\n  (sub $a #c)\n  ADDI rd=$dst ra=$a imm=-c";
    let done = both(&[SUB], &[other]);
    assert_eq!(done.iter().filter(|done| **done).count(), 1, "{done:?}");
    assert_eq!(names(&run).len(), 3);
    assert_only_proved(model, &run);
    drop(run);
    assert_eq!(names(&resume(model, &folder)).len(), 3);
}

#[test]
fn replaces_and_removes_exactly_the_named_rules() {
    let model = model("toymin");
    let folder = folder("replace");
    let run = start_alone(model, &folder);
    let swapped = ADD.replace("ra=$a rb=$b", "ra=$b rb=$a");
    let first = add(&run, "a", &[ADD, SUB]);
    let second = replace(&run, "a", &[&id("add", &first)], &[&swapped]);
    assert!(second.is_done, "{second:?}");
    assert_eq!(names(&run), ["add", "sub"]);

    // The old one is gone, so its number does not name the new one.
    let old = replace(&run, "a", &[&id("add", &first)], &[ADD]);
    let number = second.number.unwrap().to_string();
    assert!(
        old.refused[0].contains(&number) && old.refused[0].contains(&swapped),
        "{old:?}"
    );
    let remove = |id: &RuleId| change(&run, "a", "remove_rule", json!({ "rule": id }));
    assert!(!remove(&id("add", &first)).is_done);
    assert!(!remove(&id("other", &first)).is_done);

    // Nothing that was covered may get worse, but a rule that nobody needs can go.
    let worse = remove(&id("sub", &first));
    assert_eq!(
        worse.refused,
        ["`sub` would no longer be covered: no rule applies"]
    );
    let extra = add(
        &run,
        "a",
        &["select more\n  (sub $a #c)\n  ADDI rd=$dst ra=$a imm=-c"],
    );
    assert!(remove(&id("more", &extra)).is_done);

    // Several with one, and one with several.
    let ids = [id("sub", &first), id("add", &second)];
    let one = replace(&run, "a", &[&ids[0], &ids[1]], &[ADD]);
    assert_eq!(one.refused, worse.refused);
    let names_of = |rules: &str| rules.replace("select ", "select new_");
    let two = replace(
        &run,
        "a",
        &[&ids[0], &ids[1]],
        &[&names_of(SUB), &names_of(ADD)],
    );
    assert!(two.is_done, "{two:?}");
    assert_eq!(names(&run), ["new_sub", "new_add"]);
    // Not if one of the new rules is wrong.
    let wrong = replace(&run, "a", &[&id("new_add", &two)], &[ADD, WRONG]);
    assert!(!wrong.is_done);
    assert_eq!(names(&run), ["new_sub", "new_add"]);
    drop(run);

    // The numbers stay the same after a restart.
    let run = resume(model, &folder);
    assert_eq!(names(&run), ["new_sub", "new_add"]);
    let rules = entry(&run, "`sub`").rules;
    assert_eq!((rules.len(), &rules[0].id), (1, &id("new_sub", &two)));
    assert_eq!(rules[0].text, names_of(SUB));
}

/// Exactly at a limit, everything still works.
/// Running instructions proves nothing. So it adds no rule, and the log has no proof.
#[test]
fn runs_instructions_on_given_values() {
    let folder = folder("run_given");
    let run = start(model("toymin"), &folder);
    let call = |arguments: Value| {
        let answer = run.call_json("a", "check", &arguments)?;
        Ok::<_, String>(serde_json::to_value(answer).unwrap())
    };
    let text = "ADD rd=$t ra=$a rb=$b\nLW rd=$dst ra=$t imm=c";
    let given = json!({
        "instructions": text,
        "values": { "$a": "0x100", "$b": -4, "#c": 4 },
        "memory": { "0x100": "78 56 34 12" },
    });
    assert_eq!(
        call(json!({ "run": given })).unwrap(),
        json!({ "steps": [
            "1 ADD: reads $a=0x100, $b=0xfffffffc, $t: unknown -> 0xfc",
            "2 LW: reads $t=0xfc, $dst: unknown -> 0x12345678, loads 78 56 34 12 at 0x100",
        ] })
    );
    let last = fs::read_to_string(log(&folder)).unwrap();
    let last = last.lines().last().unwrap().to_owned();
    assert!(
        last.contains(r#""proofs":[]"#) && last.contains(r#""stack_pointer":[]"#),
        "{last}"
    );
    assert!(names(&run).is_empty());

    let with = |key: &str, value: Value| {
        let mut given = given.clone();
        given[key] = value;
        json!({ "run": given })
    };
    for (arguments, expected) in [
        (json!({}), "give either `rules` or `run`"),
        (
            json!({ "rules": ADD, "run": given }),
            "give either `rules` or `run`",
        ),
        (json!({ "run": text }), "invalid type"),
        (
            json!({ "run": { "values": {} } }),
            "missing field `instructions`",
        ),
        (
            with("registers", json!({ "$a": "r1" })),
            "unknown field `registers`",
        ),
        (
            with("values", json!({ "$a": 1.5 })),
            "must be a whole number, or a text such as",
        ),
        (
            with("values", json!({ "$a": "five" })),
            "`$a`: `five` is no number",
        ),
        (
            with("values", json!({ "$a": "--1" })),
            "`$a`: `--1` is no number",
        ),
        (
            with("values", json!({ "$a": "-+1" })),
            "`$a`: `-+1` is no number",
        ),
        (
            with("values", json!({ "$a": 1 })),
            "these values are missing: #c, $b",
        ),
        (
            with("memory", json!({ "-4": "00" })),
            "an address cannot be negative",
        ),
        (
            with("instructions", json!("NOTHING rd=$a")),
            "no instruction form `NOTHING`",
        ),
        // A rule is no list of instructions.
        (
            with("instructions", json!(ADD)),
            "no instruction form `select`",
        ),
    ] {
        let error = call(arguments.clone()).unwrap_err();
        assert!(error.contains(expected), "{arguments}: {error}");
    }
    let lines = |count| vec!["ADD rd=$a ra=$a rb=$b"; count].join("\n");
    let most = call(with("instructions", json!(lines(50)))).unwrap();
    assert_eq!(most["steps"].as_array().unwrap().len(), 50);
    let error = call(with("instructions", json!(lines(51)))).unwrap_err();
    assert!(error.contains("51 instructions, and at most 50"), "{error}");
    assert_eq!(limit(&folder), Some(Limit::RunInstructions));
    let error = call(with("memory", json!({ "0": "00 ".repeat(30_000) }))).unwrap_err();
    assert!(error.contains("bytes, and at most 65536"), "{error}");
    assert_eq!(limit(&folder), Some(Limit::SubmissionBytes));
    let huge = json!({ "0": "00 ".repeat(50_000) });
    let error = call(with("memory", huge)).unwrap_err();
    assert!(error.contains("at most 131072"), "{error}");
    assert_eq!(limit(&folder), Some(Limit::CallBytes));
    // With the usual limits, a call is too long before its answer is.
    let short = Settings {
        shown_characters: 100,
        ..settings()
    };
    let short = Run::start(model("toymin"), &folder.join("short"), RUN, short).unwrap();
    let error = short.call_json("a", "check", &json!({ "run": given }));
    let error = error.unwrap_err();
    assert!(error.contains("characters, and at most 100 are"), "{error}");
    assert!(names(&run).is_empty());
}

#[test]
fn refuses_what_is_over_a_limit() {
    let known = settings();
    assert_eq!(known.submission_bytes, 65_536);
    assert_eq!(known.submission_rules, 50);
    assert_eq!(known.run_instructions, 50);
    assert_eq!(known.report_characters, 10_000);
    assert_eq!(known.calls_at_once, 4);
    assert_eq!(known.proofs_at_once.get(), 16);
    assert_eq!(known.call_bytes, 131_072);
    assert_eq!(known.shown_characters, 100_000);
    assert_eq!(known.checked_characters, 10_000);

    let folder = folder("limits");
    let both = [ADD, SUB].join("\n");
    let start = |folder: &Path, submission_bytes, submission_rules| {
        let settings = Settings {
            submission_bytes,
            submission_rules,
            report_characters: 3,
            ..settings()
        };
        let run = Run::start(model("toymin"), folder, RUN, settings).unwrap();
        assign_all(&run, "a");
        run
    };
    let error = |run: &Run, tool: &str, arguments: Value| {
        let error = run.call_json("a", tool, &arguments).unwrap_err();
        assert!(names(run).is_empty());
        error
    };
    let bytes = start(&folder, both.len() + 2, 2);
    let rules = start(&folder.join("rules"), 1000, 1);
    for (tool, expected) in [("check", &[][..]), ("submit_rule", &[Reason::Limit])] {
        // Bytes count here, not characters.
        let text = error(&bytes, tool, json!({ "rules": format!("{both};ä") }));
        assert!(text.contains("bytes, and at most"), "{text}");
        assert_eq!(reasons(&folder), expected);
        assert_eq!(limit(&folder), Some(Limit::SubmissionBytes));
        let text = error(&rules, tool, json!({ "rules": both }));
        assert!(text.contains("2 rules, and at most 1"), "{text}");
        assert_eq!(reasons(&folder.join("rules")), expected);
        assert_eq!(limit(&folder.join("rules")), Some(Limit::SubmissionRules));
    }
    // Here, characters count.
    let report = |text: &str| json!({ "kind": "general", "text": text });
    let text = error(&bytes, "report_problem", report("äöüß"));
    assert!(text.contains("4 characters, and at most 3"), "{text}");
    assert_eq!(limit(&folder), Some(Limit::ReportCharacters));
    let log = fs::read_to_string(log(&folder)).unwrap();
    assert!(
        !log.contains("äöüß")
            && log.contains(r#""tool":"report_problem","error":"the report has 4"#)
    );

    bytes
        .call_json("a", "report_problem", &report("äöü"))
        .unwrap();
    add(&bytes, "a", &[ADD, SUB, ";"]);
    assert_eq!(limit(&folder), None);
    add(&rules, "a", &[ADD]);
    // The refused calls are in the log, and the run can still continue from it.
    drop(bytes);
    assert_eq!(names(&resume(model("toymin"), &folder)), ["add", "sub"]);
}

#[test]
fn an_agent_changes_only_rules_for_its_own_entries() {
    let model = model("toymin");
    let run = start(model, &folder("own"));
    assert!(!submit(&run, "nobody", &[ADD]).is_done);
    let own = ["`abs`", "`shrs`", "`sub`"].map(String::from);
    run.assign("a", &own).unwrap();
    let others = ["a constant", "storing a register near `r13`"].map(String::from);
    run.assign("b", &others).unwrap();
    add(&run, "b", &[CONSTANT]);
    assert!(run.assign("c", &["`subtract`".into()]).is_err());

    let sub = add(&run, "a", &[SUB]);
    assert!(sub.for_others.is_empty());
    // The compiler calculates `abs` from `sub` and `xor`, and does not need `add` for it.
    let alone = submit(&run, "a", &[ABS]);
    let reason = "`abs` would break: ";
    assert!(
        !alone.is_done && alone.refused[0].starts_with(reason),
        "{alone:?}"
    );
    let both = submit(&run, "a", &[ABS, XOR, ADD]);
    let reason = "the rule `add` is for none of your entries";
    assert!(
        !both.is_done && both.refused[0].starts_with(reason),
        "{both:?}"
    );
    assert_eq!(both.refused.len(), 1);
    let both = add(&run, "a", &[ABS, XOR]);
    let filled: Vec<_> = both
        .for_others
        .iter()
        .map(|other| (&*other.rule, &*other.filled))
        .collect();
    assert_eq!(filled, [("xor", &["`xor`".to_owned()][..])]);

    // It is not a rule for one of its own entries now, not even together with others.
    let (xor, sub) = (id("xor", &both), id("sub", &sub));
    for changed in [
        change(&run, "a", "remove_rule", json!({ "rule": xor })),
        replace(&run, "a", &[&xor, &sub], &[XOR, SUB]),
    ] {
        assert_eq!(
            changed.refused,
            ["the rule `xor` is for none of your entries"]
        );
    }

    // A frame entry has the same operation as the general one.
    let store = "select store32\n  (store32 (add $a #c) $v)\n  SW rs=$v imm=c ra=$a";
    assert!(!submit(&run, "a", &[store]).is_done);
    let stored = add(&run, "b", &[store]);
    let covered: Vec<_> = stored.entries.iter().map(|entry| &*entry.name).collect();
    assert!(
        covered.contains(&"storing a register near `r13`"),
        "{covered:?}"
    );

    // An agent has only the entries that it got last.
    run.assign("a", &["`or`".into()]).unwrap();
    assert!(!remove(&run, &id("abs", &both)).is_done);
}

#[test]
fn finds_instructions_with_their_meaning() {
    let mut settings = settings();
    settings.full_matches = 3;
    let run = Run::start(model("toyflags"), &folder("find"), RUN, settings).unwrap();
    let find = |arguments| match run.call_json("a", "find_instructions", &arguments) {
        Ok(Answer::Instructions(found)) => Ok(found),
        Err(error) => Err(error),
        other => panic!("{other:?}"),
    };
    let all = find(json!({})).unwrap();
    assert_eq!(all.instructions.len(), 3);
    assert!(all.others.len() > 10);
    // The one with exactly this name is first.
    let found = find(json!({ "name": "add" })).unwrap();
    let add = &found.instructions[0];
    assert_eq!((&*add.name, add.is_usable, &add.note), ("ADD", true, &None));
    assert_eq!(add.effects[0], "$rd = $ra + $rb");
    assert_eq!(add.effects.len(), 5);
    assert_eq!(add.operands[0], "$rd: 0..15=r0..r15, written");

    let names = |arguments| {
        let found = find(arguments).unwrap();
        let names = found.instructions.into_iter().map(|found| found.name);
        names.chain(found.others).collect::<Vec<_>>()
    };
    let sums = names(json!({ "operation": "+" }));
    assert!(
        sums.contains(&"ADD".into()) && !sums.contains(&"SUB".into()),
        "{sums:?}"
    );
    let sums = names(json!({ "operation": "+", "operands": ["number", "register", "register"] }));
    assert!(
        !sums.is_empty() && !sums.contains(&"ADD".into()),
        "{sums:?}"
    );
    let flags = names(json!({ "changes": ["flag_c", "flag_z"] }));
    assert!(
        flags.contains(&"ADD".into()) && !flags.contains(&"MOV".into()),
        "{flags:?}"
    );
    assert_eq!(
        names(json!({ "name": "ADD", "operation": "jump" })),
        [""; 0]
    );
    // The names of operations in rules.
    let words = find(json!({ "operation": "shrs" })).unwrap().words.unwrap();
    let expected = "The effects have no word `shrs`, so these are the instructions with `>>`.";
    assert!(words.starts_with(expected), "{words}");
    assert_eq!(
        names(json!({ "operation": "add" })),
        names(json!({ "operation": "+" }))
    );
    assert_eq!(find(json!({ "operation": "+" })).unwrap().words, None);
    let error = find(json!({ "operation": "bitreverse" })).unwrap_err();
    assert!(error.contains("no word for `bitreverse`"), "{error}");

    for wrong in [
        json!({ "operation": "plus" }),
        json!({ "changes": ["flag_x"] }),
        json!({ "operands": ["immediate"] }),
        json!({ "opcode": 1 }),
    ] {
        assert!(find(wrong.clone()).is_err(), "{wrong}");
    }
}

/// Some instructions of ARM have thousands of characters, and agents asked for many at once.
#[test]
fn long_answers_about_instructions_come_in_parts() {
    let find = |isa, name, characters: Option<usize>, count| {
        let mut settings = settings();
        settings.full_matches = count;
        if let Some(characters) = characters {
            settings.listed_characters = characters;
        }
        let run = Run::start(model(isa), &folder(name), RUN, settings).unwrap();
        move |arguments| match run.call_json("a", "find_instructions", &arguments) {
            Ok(answer) => Ok(json!(answer)),
            Err(error) => Err(error),
        }
    };
    let list = |answer: &Value, what: &str| answer[what].as_array().unwrap().clone();
    let named = |answer: &Value| {
        let shown = list(answer, "instructions").into_iter();
        shown.map(|one| one["name"].clone()).collect::<Vec<_>>()
    };
    // An ISA with few instructions is not cut.
    let small = find("toymin", "few-instructions", None, 100)(json!({})).unwrap();
    assert!(named(&small).len() > 10 && list(&small, "others").is_empty());
    assert_eq!(small.get("note"), None);

    let whole = find("toyflags", "whole-instructions", Some(1_000_000), 1_000)(json!({})).unwrap();
    let all = named(&whole);
    let length = |value: &Value| value.to_string().chars().count();
    // The names of all count first, and three instructions fit exactly.
    let meanings = &list(&whole, "instructions")[..3];
    let edge = length(&json!(all)) + meanings.iter().map(length).sum::<usize>();
    for (folder, characters, count, shown) in [
        ("at-the-limit", edge, 1_000, 3),
        ("below-the-limit", edge - 1, 1_000, 2),
        ("only-two", edge, 2, 2),
        ("no-room", 0, 1_000, 1),
    ] {
        let find = find("toyflags", folder, Some(characters), count);
        let first = find(json!({})).unwrap();
        assert_eq!(named(&first), all[..shown], "{folder}");
        // The name in the note leads to the next part, until nothing is left.
        let (mut seen, mut part) = (vec![], first);
        loop {
            let shown = named(&part);
            let last = shown.last().expect("each part has an instruction").clone();
            seen.extend(shown);
            assert_eq!(list(&part, "others"), all[seen.len()..], "{folder}");
            let Some(note) = part.get("note") else { break };
            let note = note.as_str().unwrap();
            let left = format!("{} more instructions fit", all.len() - seen.len());
            let next = format!("`{}` as `after`", last.as_str().unwrap());
            assert!(note.starts_with(&left) && note.contains(&next), "{note}");
            part = find(json!({ "after": last })).unwrap();
        }
        assert_eq!(seen, all, "{folder}");
        // Nothing comes after the last one, but that is no reason for fewer filters.
        let end = find(json!({ "after": all.last() })).unwrap();
        assert_eq!((named(&end), list(&end, "others")), (vec![], vec![]));
        assert_eq!(end["notation"], whole["notation"]);
        // `SUB` exists, but it is not in this list.
        for wrong in ["SUB", "nothing"] {
            let why = find(json!({ "name": "ADD", "after": wrong })).unwrap_err();
            assert!(why.contains(&format!("`{wrong}`")) && why.contains("without `after`"));
        }
    }
}

/// The numbers are calculated by hand from the table of RV32IM in docs/instruction-costs.md:
/// 3 for `mul`, 2 for a load, 38 for a division, and 1 for an addition.
#[test]
fn shows_costs() {
    let run = start_alone(rv32im(), &folder("costs"));
    for (name, cost) in [("MUL", 3), ("LW", 2), ("DIVU", 38), ("ADD", 1)] {
        let found = run.call_json("a", "find_instructions", &json!({ "name": name }));
        let found = json!(found.unwrap());
        assert_eq!(found["instructions"][0]["name"], name);
        assert_eq!(found["instructions"][0]["cost"], cost, "{name}");
    }
    let two = "select sum_mul\n  (mul (add $a $b) $c)\n  ADD rd=$t rs1=$a rs2=$b\n  \
               MUL rd=$dst rs1=$t rs2=$c";
    let one = "select mul\n  (mul $a $b)\n  MUL rd=$dst rs1=$a rs2=$b";
    let wrong = "select or\n  (or $a $b)\n  XOR rd=$dst rs1=$a rs2=$b";
    let rewrite = "rewrite sext8\n  (sext8 $a)\n  (shrs (shl $a 24) 24)";
    let costs = |tool: &str, rules: &[&str]| {
        let rules = json!({ "rules": rules.join("\n\n") });
        let answer = json!(run.call_json("a", tool, &rules).unwrap());
        let rules = answer["rules"].as_array().unwrap().clone();
        let costs = rules.iter().map(|rule| rule.get("cost").cloned());
        costs.collect::<Vec<_>>()
    };
    let shown = |cost: &str| Some(json!(cost));
    // A wrong rule has a cost too, and a rewrite has none.
    assert_eq!(
        costs("check", &[two, wrong, rewrite, one]),
        [
            shown("4 (8 bytes)"),
            shown("1 (4 bytes)"),
            None,
            shown("3 (4 bytes)")
        ]
    );
    // Only the wrong rule is in the answer.
    assert_eq!(costs("submit_rule", &[one, wrong]), [shown("1 (4 bytes)")]);
    assert_eq!(
        costs("submit_rule", &[one, two]),
        [shown("3 (4 bytes)"), shown("4 (8 bytes)")]
    );
}

/// An agent reads nothing else about its mistake.
#[test]
fn refusals_say_what_to_do_next() {
    let folder = folder("hints");
    let run = start_alone(model("toymin"), &folder);
    let number = add(&run, "a", &[ADD]).number.unwrap();
    let taken = format!(
        "there is already a rule named `add`, with the number {number}. If yours is better, name \
         the old one in `replaces`. Otherwise, give yours another name"
    );
    assert_eq!(submit(&run, "a", &[SUB, ADD]).refused, [taken]);
    run.assign("b", &["`sub`".into()]).unwrap();
    // This agent could not replace the old rule.
    let sub_as_add = SUB.replace("select sub", "select add");
    assert_eq!(
        submit(&run, "b", &[&sub_as_add]).refused,
        [
            "there is already a rule named `add`, for entries of other agents. Give yours another name"
        ]
    );
    let other = submit(&run, "b", &[SUB, XOR]);
    assert_eq!(other.refused.len(), 1);
    assert!(other.refused[0].ends_with("Leave it out"), "{other:?}");

    let error = |tool: &str, arguments: Value| run.call_json("a", tool, &arguments).unwrap_err();
    let name = |name: &str| error("work_list", json!({ "entry": name }));
    assert_eq!(
        name("add"),
        "the work list has no entry named add. Its name is `add`, with the backticks"
    );
    let unknown = name("adds");
    assert!(unknown.contains("Copy the name from the list"), "{unknown}");
    let rules = |rules: &str| error("submit_rule", json!({ "rules": rules }));
    let open = rules("select or\n  (or $a $b\n  OR rd=$dst ra=$a rb=$b");
    assert_eq!(
        open,
        "line 2: or: a `(` has no `)`, so the next lines count as a part of this one: the ABI has \
         no register `OR`"
    );
    let wrong = rules("select or\n  (or $a $b)\n  OOR rd=$dst ra=$a rb=$b");
    assert_eq!(
        wrong,
        "line 3: or: the target has no instruction form `OOR`. `find_instructions` shows which \
         names there are"
    );
    // Without a missing parenthesis, nobody hears about one.
    let register = rules("select or\n  (or $a b)\n  OR rd=$dst ra=$a rb=$b");
    assert_eq!(register, "line 2: or: the ABI has no register `b`");

    let find = |name: &str| {
        let found = run.call_json("a", "find_instructions", &json!({ "name": name }));
        serde_json::to_value(found.unwrap()).unwrap()
    };
    let nothing = find("nothing");
    let hint = "No instruction fits everything that you gave. Try again with fewer filters";
    assert_eq!(nothing["notation"], hint);
    assert_ne!(find("ADD")["notation"], hint);

    // Earlier attempts look like the answer that the agent got, without Rust's notation.
    submit(&run, "a", &[WRONG]);
    let attempts = serde_json::to_value(entry(&run, "`or`").attempts).unwrap();
    assert_eq!(attempts.as_array().unwrap().len(), 1);
    assert_eq!(attempts[0]["answer"]["is_done"], false);
    assert_eq!(attempts[0].get("error"), None);
    // One without an answer of the solver is an error.
    let folder = common::folder("hints-late");
    let run = start_alone(model_within("toymin", Duration::ZERO), &folder);
    let late = run.call_json("a", "submit_rule", &json!({ "rules": CONSTANT }));
    let attempts = serde_json::to_value(entry(&run, "a constant").attempts).unwrap();
    assert_eq!(attempts[0]["error"], late.unwrap_err());
    assert_eq!(attempts[0].get("answer"), None);
}

/// In the practice run, three agents sent the same rules again and again, because each answer
/// named only a part of what was wrong.
#[test]
fn a_refusal_names_all_problems() {
    let folder = folder("all_problems");
    let run = start(model("toymin"), &folder);
    let own = ["`add`", "`sub`", "`abs`", "`shrs`"].map(String::from);
    run.assign("a", &own).unwrap();
    run.assign("b", &["`xor`".into(), "a constant".into()])
        .unwrap();
    let old = add(&run, "a", &[ADD, SUB]).number.unwrap();
    add(&run, "b", &[CONSTANT]);
    let own = |name: &str| {
        format!(
            "there is already a rule named `{name}`, with the number {old}. If yours is better, \
             name the old one in `replaces`. Otherwise, give yours another name"
        )
    };
    let same = "is for none of your entries. The submission is refused for the same reasons \
                without it.";
    // Two names, a rule of somebody else with a name that is taken, and one with a free name.
    let or = WRONG.replace("XOR", "OR");
    let refused = submit(&run, "a", &[ADD, CONSTANT, &or, SUB]);
    assert_eq!(
        refused.refused,
        [
            own("add"),
            own("sub"),
            "there is already a rule named `constant`, and yours is for none of your entries."
                .into(),
            format!("`or` {same}"),
        ]
    );
    let last = reasons(&folder);
    assert_eq!(last, [Reason::Names, Reason::NotYours]);

    // Also together with an entry that would break. The rule that would prevent it is needed.
    let breaks = submit(&run, "a", &[ABS, &or, ADD]);
    let has = |part: &str| breaks.refused.iter().any(|text| text.contains(part));
    assert_eq!(breaks.refused.len(), 3, "{breaks:?}");
    assert!(has("`abs` would break") && has(&format!("`or` {same}")) && has("named `add`"));
    let needed = submit(&run, "a", &[ABS, XOR, ADD]);
    assert_eq!(needed.refused, [own("add")]);

    // With a wrong rule, or a rule to replace that does not exist.
    let wrong = WRONG.replace("select or", "select sub");
    let wrong = submit(&run, "a", &[&wrong, ADD]);
    assert_eq!(wrong.refused.len(), 3, "{wrong:?}");
    assert!(wrong.refused[1..] == [own("add"), own("sub")] && !wrong.rules.is_empty());
    let nothing = RuleId {
        name: "nothing".into(),
        number: 1,
    };
    assert_eq!(
        replace(&run, "a", &[&nothing], &[ADD]).refused,
        ["there is no rule named `nothing`".into(), own("add")]
    );
    assert_eq!(names(&run), ["add", "sub", "constant"]);
}

/// An agent that leaves out what its submission needs gets further away from the solution.
#[test]
fn a_refusal_calls_a_rule_unneeded_only_if_that_is_certain() {
    let start = |name: &str| {
        let run = start(model("toymin"), &folder(name));
        run.assign("a", &["`xor`".into(), "`eq`".into()]).unwrap();
        run.assign("b", &["`sub`".into(), "`or`".into(), "`and`".into()])
            .unwrap();
        run.assign("c", &["a constant".into()]).unwrap();
        run
    };
    let run = start("partly_needed");
    let rewrite = "rewrite xor\n  (xor $a $b)\n  (sub (or $a $b) (and $a $b))";
    let or = WRONG.replace("XOR", "OR");
    let and = "select and\n  (and $a $b)\n  AND rd=$dst ra=$a rb=$b";
    let old = id("xor", &add(&run, "a", &[XOR]));
    let refused = |rules: &[&str]| {
        let answer = replace(&run, "a", &[&old], rules);
        assert!(!answer.is_done, "{answer:?}");
        answer.refused
    };
    let has = |refused: &[String], part: &str| refused.iter().any(|text| text.contains(part));
    let same = |name: &str| {
        format!(
            "`{name}` is for none of your entries. The submission is refused for the same \
             reasons without it."
        )
    };
    let leave_out = |name: &str| {
        format!(
            "the rule `{name}` is for none of your entries, and the rest of the submission does \
             not need it. Leave it out"
        )
    };

    // The rewrite needs all three, and one is missing.
    let two = refused(&[rewrite, SUB, &or]);
    assert_eq!(two[..2], [same("sub"), same("or")]);
    assert!(two.len() == 3 && has(&two, "`xor` would"), "{two:?}");
    assert!(!has(&two, "Leave it out"));
    // With all three, it is accepted, and none is unneeded. No rule writes a constant yet, but
    // that is an entry of its own and says nothing about the rewrite.
    let other = start("all_needed");
    let old_xor = id("xor", &add(&other, "a", &[XOR]));
    let all = replace(&other, "a", &[&old_xor], &[rewrite, SUB, &or, and]);
    assert!(all.is_done && all.refused.is_empty(), "{all:?}");
    assert!(all.warnings.is_empty(), "{all:?}");
    let for_others = all.for_others.iter();
    let for_others: Vec<_> = for_others.map(|o| (&*o.rule, o.filled.join(" "))).collect();
    let expected = ["sub", "or", "and"].map(|name| (name, format!("`{name}`")));
    assert_eq!(for_others, expected);
    assert_eq!(state(&other, "`xor`"), State::Covered);
    assert_eq!(state(&other, "a constant"), State::Open);

    // The submission is right without these, also without both together.
    let better = XOR.replace("select xor", "select better");
    assert_eq!(
        refused(&[&better, SUB, &or]),
        [leave_out("sub"), leave_out("or")]
    );
    // This one is what is wrong, and then it is not alone.
    let endless = "rewrite swap\n  (or $a $b)\n  (or $b $a)";
    let alone = refused(&[&better, endless]);
    assert_eq!(alone[0], leave_out("swap"));
    assert!(alone.len() == 2 && has(&alone, "leads back to itself"));
    let more = refused(&[endless, EQ]);
    assert_eq!(more[0], "`swap` is for none of your entries.");
    assert!(has(&more, "`xor` would no longer"), "{more:?}");

    // The rewrite needs one of two that do the same, so only one of them can go.
    add(&run, "b", &[&or, and]);
    add(&run, "c", &[CONSTANT]);
    let twice = SUB.replace("select sub", "select twice");
    assert_eq!(refused(&[rewrite, SUB, &twice]), [leave_out("sub")]);
}

/// Without this, an agent whose rules were accepted did not know that it was finished: the
/// entries were covered before, so none of them changed.
#[test]
fn each_answer_says_if_the_agent_is_finished() {
    let run = start(model("toymin"), &folder("finished"));
    run.assign("a", &["`add`".into(), "`sub`".into()]).unwrap();
    run.assign("b", &["`or`".into()]).unwrap();
    let is_finished = |agent: &str| {
        let details = run.call_json(agent, "work_list", &json!({ "entry": "`add`" }));
        let details = serde_json::to_value(details.unwrap()).unwrap();
        let all = overview(&run, agent, json!({})).all_yours_are_covered;
        assert_eq!(details["all_yours_are_covered"], all);
        // Another part of the list does not change the answer.
        let frame = overview(&run, agent, json!({ "section": "frame" }));
        assert_eq!(frame.all_yours_are_covered, all);
        all
    };
    assert!(!add(&run, "a", &[ADD]).all_yours_are_covered);
    assert!(!is_finished("a"));
    assert!(!submit(&run, "a", &[ADD]).all_yours_are_covered);
    assert!(add(&run, "a", &[SUB]).all_yours_are_covered);
    assert!(is_finished("a") && !is_finished("b") && !is_finished("nobody"));
    // Nothing changes for any entry, and the rule can be removed again.
    let more = add(&run, "a", &[&ADD.replace("select add", "select more")]);
    assert!(more.all_yours_are_covered && more.entries.is_empty());
    assert!(submit(&run, "a", &[ADD]).all_yours_are_covered);
    let removed = change(
        &run,
        "a",
        "remove_rule",
        json!({ "rule": id("more", &more) }),
    );
    assert!(removed.is_done && removed.all_yours_are_covered);
}

/// An agent can call `remove_rule` with exactly what the warning says.
#[test]
fn a_warning_names_the_rule_with_its_number() {
    let run = start_alone(model("toymin"), &folder("warning"));
    let first = add(&run, "a", &[PLAIN]);
    assert_eq!(first.warnings, []);
    // The new rules have another number than the one that is never used now. An entry needs one
    // of the two equal rules.
    let second = add(&run, "a", &[GENERAL, &PLAIN.replace("plain", "again")]);
    let [warning, again] = &second.warnings[..] else {
        panic!("{:?}", second.warnings);
    };
    assert_eq!(warning.rule, id("plain", &first));
    assert!(warning.text.starts_with("it is never used"));
    assert_eq!(again.rule, id("again", &second));
    let shown = overview(&run, "a", json!({})).warnings.into_iter();
    let shown: Vec<_> = shown.flat_map(|warning| warning.rules).collect();
    assert_eq!(shown, [warning.rule.clone(), again.rule.clone()]);
    let shown = serde_json::to_value(warning).unwrap();
    let removed = change(&run, "a", "remove_rule", json!({ "rule": shown["rule"] }));
    assert!(removed.is_done, "{removed:?}");
    assert_eq!(names(&run), ["general", "again"]);
}

const PLAIN: &str = "select plain\n  (load32 $a)\n  LW rd=$dst imm=0 ra=$a";
const ROTATE_8: &str = "rewrite rotate_8\n  (rotl $a 8)\n  (or (shl $a 8) (shru $a 24))";
const ROTATE: &str = "rewrite rotate\n  (rotl $a $b)\n  \
                      (or (shl $a (and $b 31)) (shru (shru $a 1) (xor (and $b 31) 31)))";
const GENERAL: &str = "select general\n  (load32 (add $a #c))\n  LW rd=$dst imm=c ra=$a";

/// The warnings in `work_list`, by the names of their rules.
fn warned(run: &Run) -> Vec<String> {
    let warnings = overview(run, "a", json!({})).warnings.into_iter();
    let rules = warnings.flat_map(|warning| warning.rules);
    rules.map(|rule| rule.name).collect()
}

fn remove(run: &Run, rule: &RuleId) -> Changed {
    change(run, "a", "remove_rule", json!({ "rule": rule }))
}

/// Q622: nobody knows whether these two end. They are accepted, and the agent hears it once.
/// Every later `work_list` says it too.
#[test]
fn rewrites_that_nobody_can_follow_get_a_warning() {
    let run = start_alone(model("toymin"), &folder("unfollowed"));
    let [one, two] = [("one", 1), ("two", 2)].map(|(name, number)| {
        format!(
            "rewrite {name}\n  (sub (xor $a $b) $c)\n  \
             (sub (xor (xor $a {number}) (xor $b {number})) $c)"
        )
    });
    let both = add(&run, "a", &[&one, &two]);
    let ids = ["one", "two"].map(|name| id(name, &both));
    let warned_about: Vec<_> = both.warnings.iter().map(|w| w.rule.clone()).collect();
    assert_eq!(warned_about, ids);
    let text = &both.warnings[0].text;
    assert!(text.starts_with("the tool gave up"), "{text}");
    let shown = || overview(&run, "a", json!({})).warnings;
    let all = shown();
    let [shared] = &all[..] else {
        panic!("{all:?}");
    };
    assert_eq!(shared.rules, ids);
    assert_eq!(shared.text, format!("for each of these rules: {text}"));

    // Nothing else is hidden by them, and nobody hears it again.
    let same = "rewrite same\n  (rotl $a #c)\n  (rotl $a #c)";
    let refused = submit(&run, "a", &[same]);
    assert!(!refused.is_done, "{refused:?}");
    assert!(refused.refused[0].contains("leads back to itself"));
    let other = "rewrite other\n  (rotl $a #c)\n  if c > 31\n  (rotl $a #(c & 31))";
    for rule in [other, ADD] {
        let added = add(&run, "a", &[rule]);
        let is_again = |warning: &RuleWarning| warning.text == *text;
        assert!(!added.warnings.iter().any(is_again), "{added:?}");
        assert!(shown().contains(shared));
    }
    // A rule with the same name is another one.
    let select = SUB.replace("select sub", "select two");
    assert!(replace(&run, "a", &[&ids[1]], &[&select]).is_done);
    let all = shown();
    let left: Vec<_> = all.iter().filter(|one| one.text == *text).collect();
    assert!(left.len() == 1 && left[0].rules == ids[..1], "{all:?}");
}

/// Q348: agents tried to remove rules with a warning, and the tool refused, because an address
/// with a large offset needs them.
#[test]
fn a_rule_that_an_entry_needs_gets_no_warning() {
    let model = model("toymin");
    let folder = folder("needed");
    let run = start_alone(model, &folder);
    let plain = id("plain", &add(&run, "a", &[PLAIN, ADD, CONSTANT]));
    let hides = add(&run, "a", &[GENERAL]);
    assert_eq!(hides.warnings, []);
    assert_eq!(warned(&run), [""; 0]);
    // The list itself has the warning, so the check is what leaves it out.
    let list = run.work_list().unwrap();
    assert!(list.warnings.iter().any(|warning| warning.rule == "plain"));
    assert!(!remove(&run, &plain).is_done);
    // A change that has nothing to do with it does not ask again.
    add(&run, "a", &[SUB]);
    assert_eq!(warned(&run), [""; 0]);
    drop(run);
    let run = resume(model, &folder);
    assert_eq!(warned(&run), [""; 0]);
}

/// LLVM replaces `rotl` if no rule covers it for any registers (Q592).
#[test]
fn a_rule_for_one_constant_gets_a_warning_until_one_covers_all_registers() {
    let start = |name: &str| {
        let model = model("toymin");
        let run = start_alone(model, &folder(name));
        let all: Vec<_> = known(model).into_iter().map(|(text, _)| text).collect();
        let texts: Vec<_> = all.iter().map(|text| &**text).collect();
        for part in texts.chunks(settings().submission_rules) {
            assert!(add(&run, "a", part).is_done);
        }
        run
    };
    let run = start("one-constant");
    let text = |changed: &Changed| {
        let [warning] = &changed.warnings[..] else {
            panic!("{changed:?}");
        };
        warning.text.clone()
    };
    let first = add(&run, "a", &[ROTATE_8]);
    assert!(first.is_done);
    assert_eq!(first.warnings[0].rule, id("rotate_8", &first));
    let why = text(&first);
    assert!(why.starts_with("it is never used: LLVM replaces `rotl` with other operations"));
    assert!(why.contains("`(rotl $a $b)` for any registers"), "{why}");
    let is_warned = |run: &Run| warned(run).contains(&"rotate_8".into());
    assert!(is_warned(&run));
    let general = add(&run, "a", &[ROTATE]);
    assert!(general.is_done, "{general:?}");
    assert_eq!(general.warnings, []);
    assert!(!is_warned(&run));
    // Nobody hears of a rule whose operation the same submission covers.
    let run = start("one-constant-together");
    assert_eq!(add(&run, "a", &[ROTATE_8, ROTATE]).warnings, []);
}

/// Q598: there can be very many rules of the search for products by one constant.
#[test]
fn work_list_joins_the_warnings_with_the_same_reason() {
    let run = start_alone(model("toymin"), &folder("same-reason"));
    let sixteen = ROTATE_8.replace('8', "16").replace("24", "16");
    let double = "rewrite double\n  (mul $a 2)\n  (shl $a 1)";
    let added = add(&run, "a", &[ROTATE_8, double, &sixteen]);
    // The answer about a submission has one for each rule.
    let [eight, double, sixteen] = &added.warnings[..] else {
        panic!("{added:?}");
    };
    assert_eq!(eight.text, sixteen.text);
    let shared = format!("for each of these rules: {}", eight.text);
    let shown = serde_json::to_value(overview(&run, "a", json!({})).warnings).unwrap();
    let expected = json!([
        { "rules": [eight.rule, sixteen.rule], "text": shared },
        { "rules": [double.rule], "text": double.text },
    ]);
    assert_eq!(shown, expected);
}

/// It is about an operation that only a `rewrite` makes, for an entry that needs both.
#[test]
fn a_rule_that_a_rewrite_needs_gets_no_warning() {
    const MINUS: &str = "select minus\n  (mul $a -1)\n  LUI rd=$z imm=0\n  SUB rd=$dst ra=$z rb=$a";
    const DIFFERENCE: &str = "rewrite difference\n  (sub $a $b)\n  (add $a (mul $b -1))";
    let run = start_alone(model("toymin"), &folder("rewrite-needs"));
    let minus = add(&run, "a", &[ADD, MINUS]);
    assert_eq!(minus.warnings[0].rule, id("minus", &minus));
    let difference = add(&run, "a", &[DIFFERENCE]);
    assert!(difference.is_done, "{difference:?}");
    assert_eq!(difference.warnings, []);
    assert_eq!(warned(&run), [""; 0]);
    let refused = remove(&run, &id("minus", &minus));
    assert!(!refused.is_done && refused.refused[0].contains("would no longer be covered"));
}

/// Q590: without time for the check, the warning comes, and the rule still cannot go.
#[test]
fn without_time_a_warning_comes_without_a_check() {
    let model = model("toymin");
    let mut settings = Settings::new(LIMIT);
    settings.needed_limit = Duration::ZERO;
    let run = Run::start(model, &folder("no-time"), RUN, settings).unwrap();
    assign_all(&run, "a");
    let plain = id("plain", &add(&run, "a", &[PLAIN, ADD, CONSTANT]));
    assert_eq!(add(&run, "a", &[GENERAL]).warnings[0].rule, plain);
    assert_eq!(warned(&run), ["plain"]);
    assert!(!remove(&run, &plain).is_done);
}

/// It does not say that the rule is needed, so the warning is there as before.
#[test]
fn an_older_log_shows_every_warning() {
    let model = model("toymin");
    let folder = folder("older-warnings");
    let run = start_alone(model, &folder);
    let plain = id("plain", &add(&run, "a", &[PLAIN, ADD, CONSTANT]));
    add(&run, "a", &[GENERAL]);
    drop(run);
    let mut lines = lines(&folder);
    let count = lines.len();
    lines.retain(|line| !matches!(line.event, Event::NeededRules { .. }));
    assert_eq!(lines.len(), count - 1);
    // Only the change itself and the last answer come after it, and no line names these.
    for (number, line) in lines.iter_mut().enumerate() {
        line.number = number as u64;
    }
    let text = lines
        .iter()
        .map(|line| serde_json::to_string(line).unwrap() + "\n");
    fs::write(log(&folder), text.collect::<String>()).unwrap();
    let run = resume(model, &folder);
    assert_eq!(warned(&run), ["plain"]);
    assert!(!remove(&run, &plain).is_done);
}

/// Each of two equal rules can go, but not both. Only new warnings are checked, so the second
/// one stays. That does no harm, because `remove_rule` asks again.
#[test]
fn two_rules_are_unneeded_only_one_by_one() {
    let run = start_alone(model("toymin"), &folder("one-by-one"));
    let plain = id("plain", &add(&run, "a", &[PLAIN, ADD, CONSTANT]));
    let again = add(&run, "a", &[&PLAIN.replace("plain", "again"), GENERAL]);
    assert_eq!(warned(&run), ["plain", "again"]);
    let again = id("again", &again);
    let removed = remove(&run, &again);
    assert!(removed.is_done);
    assert_eq!(removed.warnings, []);
    assert_eq!(warned(&run), ["plain"]);
    let refused = remove(&run, &plain);
    assert!(!refused.is_done && refused.refused[0].contains("would no longer be covered"));
    assert_eq!(names(&run), ["plain", "add", "constant", "general"]);
}

/// The other way round: nobody hears that a rule is not needed any more, but it can go.
#[test]
fn an_outdated_result_only_hides_a_warning() {
    let run = start_alone(model("toymin"), &folder("outdated"));
    let plain = id("plain", &add(&run, "a", &[PLAIN]));
    assert_eq!(add(&run, "a", &[GENERAL]).warnings, []);
    let again = add(&run, "a", &[&PLAIN.replace("plain", "again")]);
    assert_eq!(again.warnings[0].rule, id("again", &again));
    assert_eq!(warned(&run), ["again"]);
    assert!(remove(&run, &plain).is_done);
}

#[test]
fn shows_what_is_missing_and_what_was_tried() {
    let model = model("toymin");
    let folder = folder("list");
    let run = start(model, &folder);
    run.assign("a", &["`or`".into()]).unwrap();
    assign_all(&run, "b");
    let all = overview(&run, "a", json!({}));
    assert_eq!(
        (all.yours, all.covered, all.all),
        (vec!["`or`".to_owned()], 0, all.missing.len())
    );
    let core = overview(&run, "a", json!({ "section": "core" }));
    assert!(
        core.missing
            .iter()
            .all(|entry| entry.section == Section::Core)
    );
    assert!(!core.missing.is_empty() && core.all < all.all);

    submit(&run, "a", &[WRONG]);
    add(&run, "b", &[ADD]);
    assert!(overview(&run, "a", json!({})).covered > 0);
    // Also those of another agent, and after a restart.
    drop(run);
    let run = resume(model, &folder);
    let tried = entry(&run, "`or`");
    assert_eq!((tried.rules.len(), tried.attempts.len()), (0, 1));
    assert_eq!(tried.attempts[0].rules, WRONG);
    let answer = tried.attempts[0].answer.clone().unwrap();
    assert!(
        answer["rules"][0]["problem"]["wrong"].is_string(),
        "{answer}"
    );
    let tried = entry(&run, "`add` at any distance from `r13`");
    assert_eq!((tried.rules.len(), tried.attempts.len()), (1, 1));
    assert!(
        run.call_json("a", "work_list", &json!({ "entry": "add" }))
            .is_err()
    );

    const FRAME: &str = "`add` at any distance from `r13`";
    assert_eq!(entry(&run, FRAME).entry.section, Section::Frame);
    run.assign("a", &["`or`", FRAME].map(String::from)).unwrap();
    let report = |arguments| run.call_json("a", "report_problem", &arguments);
    for (arguments, is_right) in [
        (json!({ "kind": "harness", "text": "unclear" }), true),
        (
            json!({ "kind": "specification", "entry": "`add`", "text": "odd" }),
            true,
        ),
        (
            json!({ "kind": "specification", "entry": "`x`", "text": "odd" }),
            false,
        ),
        (json!({ "kind": "other", "text": "odd" }), false),
        (json!({ "kind": "giving_up", "text": "too hard" }), false),
        (
            json!({ "kind": "giving_up", "entry": "`add`", "text": "too hard" }),
            false,
        ),
        (
            json!({ "kind": "giving_up", "entry": "`or`", "text": "too hard" }),
            true,
        ),
        (
            json!({ "kind": "too_many_values", "text": "needs 4" }),
            false,
        ),
        (
            json!({ "kind": "too_many_values", "entry": "`add`", "text": "needs 4" }),
            false,
        ),
        (
            json!({ "kind": "too_many_values", "entry": FRAME, "text": "needs 4" }),
            true,
        ),
    ] {
        assert_eq!(report(arguments.clone()).is_ok(), is_right, "{arguments}");
    }
    // Other entries have no limit for new values. The refused report gives up nothing.
    let refused = json!({ "kind": "too_many_values", "entry": "`or`", "text": "needs 4" });
    let error = report(refused).unwrap_err();
    assert!(
        error.contains("`frame`") && error.contains("`giving_up`"),
        "{error}"
    );
    let given_up = [
        ("`or`", "too hard"),
        // The report of the run says that it is because of this limit.
        (FRAME, "too many new values at once: needs 4"),
    ];
    let given_up = given_up.map(|(entry, why)| (entry.to_owned(), why.to_owned()));
    assert_eq!(run.given_up().unwrap(), given_up);
    drop(run);
    assert_eq!(resume(model, &folder).given_up().unwrap(), given_up);
}

/// The proof helper does not exist yet, so the test writes its steps into the log.
#[test]
fn nobody_sees_the_steps_of_the_proof_helper() {
    let model = model("toymin");
    let folder = folder("hidden");
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    drop(run);
    let text = fs::read_to_string(log(&folder)).unwrap();
    let hidden = text.replace("\"hidden_steps\":[]", "\"hidden_steps\":[\"SECRET\"]");
    assert_ne!(text, hidden);
    fs::write(log(&folder), hidden).unwrap();
    let run = resume(model, &folder);
    let mut calls = vec![
        ("work_list", json!({})),
        ("work_list", json!({ "facts": true })),
        ("find_instructions", json!({})),
        ("check", json!({ "rules": ADD })),
        ("submit_rule", json!({ "rules": ADD })),
        (
            "remove_rule",
            json!({ "rule": { "name": "add", "number": 0 } }),
        ),
        ("report_problem", json!({ "kind": "general", "text": "?" })),
        ("steps", json!({})),
    ];
    for entry in &run.work_list().unwrap().entries {
        calls.push(("work_list", json!({ "entry": entry.name })));
    }
    for (tool, arguments) in calls {
        let answer = run.call_json("a", tool, &arguments);
        let answer = serde_json::to_string(&answer).unwrap();
        assert!(!answer.contains("SECRET"), "{tool}: {answer}");
    }
}

/// Q215: every kind of answer, also errors. [`lines`] checks the answers of all other tests,
/// too.
#[test]
fn no_agent_sees_a_time_or_a_method() {
    const TWICE: &str = "select twice\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                         CADD rd=$t -> $dst rs1=r0";
    let folder = folder("times");
    let mut seen = BTreeSet::new();
    let mut ask = |run: &Run, tool: &str, arguments: Value| {
        let answer = run.call_json("a", tool, &arguments);
        // A new kind of answer must be asked for here.
        seen.insert(match &answer {
            Ok(Answer::WorkList(_)) => "work list",
            Ok(Answer::Entry(_)) => "entry",
            Ok(Answer::Facts(_)) => "facts",
            Ok(Answer::Instructions(_)) => "instructions",
            Ok(Answer::Check(_)) => "check",
            Ok(Answer::Ran(_)) => "ran",
            Ok(Answer::Change(changed)) if changed.is_done => "change",
            Ok(Answer::Change(_)) => "refusal",
            Ok(Answer::Compiled(_)) => "compiled",
            Ok(Answer::Function(_)) => "function",
            Ok(Answer::Building(_)) => "building",
            Ok(Answer::Report(_)) => "report",
            // `optimization.rs` checks these.
            Ok(
                Answer::Submissions(_)
                | Answer::Submission(_)
                | Answer::WholeSubmission(_)
                | Answer::Areas(_)
                | Answer::Rules(_)
                | Answer::TimeShares(_)
                | Answer::PatternCycles(_)
                | Answer::Notes(_)
                | Answer::Note(_)
                | Answer::AllNotes(_)
                | Answer::Accept(_)
                | Answer::Done(_)
                | Answer::NobodyAnswers(_)
                | Answer::RunOverview(_)
                | Answer::LeaderNews(_)
                | Answer::RoundEnded(_)
                | Answer::WithNews(_),
            ) => panic!("an answer of an optimization: {answer:?}"),
            Err(_) => "error",
        });
        let answer = json!(answer).to_string();
        assert_eq!(time_in(&answer), None, "{tool} {arguments}: {answer}");
        answer
    };

    // No proof has time, then no question about the stack pointer, then none about the list.
    let mut late = settings();
    late.proof_limit = Duration::ZERO;
    let run = Run::start(model("toymin"), &folder.join("proof"), RUN, late).unwrap();
    assign_all(&run, "a");
    for tool in ["check", "submit_rule"] {
        let answer = ask(&run, tool, json!({ "rules": ADD }));
        assert!(answer.contains("the time was not enough"), "{answer}");
    }
    let answer = ask(&run, "work_list", json!({ "entry": "`add`" }));
    assert!(answer.contains("the time was not enough"), "{answer}");
    ask(&run, "work_list", json!({ "facts": true }));
    // The log still has the limit.
    let Event::Answered { questions, .. } = &lines(&folder.join("proof"))[3].event else {
        panic!("the answer to `check`");
    };
    let open = questions.proofs[0].solver.open.as_ref().unwrap();
    assert!(open.contains("0ns"), "{open}");

    let mut late = settings();
    late.stack_pointer_limit = Duration::ZERO;
    let run = Run::start(model("toymixed"), &folder.join("sp"), RUN, late).unwrap();
    assign_all(&run, "a");
    for tool in ["check", "submit_rule"] {
        let answer = ask(
            &run,
            tool,
            json!({ "rules": format!("{TWICE}\n{COPY_FOR_CADD}") }),
        );
        assert!(answer.contains("no answer in time"), "{answer}");
    }

    let given = json!({ "instructions": "ADDI rd=$b rs1=$a imm=1", "values": { "$a": 1 } });
    ask(&run, "check", json!({ "run": given }));

    let slow = model_within("toymin", Duration::ZERO);
    let run = start_alone(slow, &folder.join("list"));
    let answer = ask(&run, "submit_rule", json!({ "rules": CONSTANT }));
    assert!(
        answer.contains("the time for one question ran out. The question"),
        "{answer}"
    );

    let StandIn { compiler, .. } = StandIn::new(rv32im(), &folder.join("stand-in"));
    let run = start(rv32im(), &folder.join("compile")).with_compiler(compiler);
    for arguments in [
        json!({ "program": "?" }),
        json!({ "program": PROGRAM }),
        json!({ "program": PROGRAM, "wait": true }),
        json!({ "program": PROGRAM, "function": "main" }),
    ] {
        ask(&run, "compile", arguments);
    }

    let model = model("toymin");
    let run = start_alone(model, &folder.join("rest"));
    let report = |kind: &str| json!({ "kind": kind, "entry": "`or`", "text": "?" });
    for (tool, arguments) in [
        ("find_instructions", json!({})),
        ("find_instructions", json!({ "name": "nothing" })),
        ("check", json!({ "rules": format!("{ADD}\n{WRONG}") })),
        ("check", json!({ "rules": "?" })),
        ("submit_rule", json!({ "rules": WRONG })),
        ("submit_rule", json!({ "rules": ADD })),
        ("submit_rule", json!({ "rules": ADD })),
        (
            "remove_rule",
            json!({ "rule": { "name": "add", "number": 0 } }),
        ),
        ("submit_rule", json!({})),
        ("log", json!({})),
        ("report_problem", report("general")),
        ("report_problem", report("giving_up")),
        ("report_problem", report("too_many_values")),
        ("report_problem", report("?")),
        ("work_list", json!({})),
        ("work_list", json!({ "entry": "?" })),
    ] {
        ask(&run, tool, arguments);
    }
    for entry in &run.work_list().unwrap().entries {
        ask(&run, "work_list", json!({ "entry": entry.name }));
    }
    run.finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    ask(&run, "submit_rule", json!({ "rules": SUB }));
    let all = [
        "building",
        "change",
        "check",
        "compiled",
        "entry",
        "error",
        "facts",
        "function",
        "instructions",
        "ran",
        "refusal",
        "report",
        "work list",
    ];
    assert_eq!(seen, BTreeSet::from(all));

    // What an agent reads before its first call.
    let descriptions = json!(harness::tools::descriptions()).to_string();
    assert_eq!(time_in(&descriptions), None);
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../prompts");
    let folders = ["selection", "selection/compile", "shared", "optimization"]
        .map(|folder| fs::read_dir(prompts.join(folder)).unwrap());
    let files = folders
        .into_iter()
        .flatten()
        .map(|file| file.unwrap().path());
    for file in files.filter(|path| path.is_file()) {
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(time_in(&text), None, "{}", file.display());
    }
}

#[test]
fn a_run_belongs_to_one_isa_and_one_program() {
    let model = model("toymin");
    let folder = folder("one");
    for name in ["", "..", "a/b", "/tmp", "a b", "a.b"] {
        assert!(
            Run::start(model, &folder, name, settings()).is_err(),
            "{name}"
        );
    }
    assert!(Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).is_err());
    assert!(!folder.exists());
    let run = start_alone(model, &folder);
    add(&run, "a", &[ADD]);
    let error = Run::resume(model, &folder, RUN, &folder.join("rules"), settings())
        .err()
        .unwrap();
    assert!(error.contains("another program uses this run"), "{error}");
    drop(run);
    let error = Run::start(model, &folder, RUN, settings()).err().unwrap();
    assert!(error.contains("has already started"), "{error}");
    let other = common::model("toymixed");
    let error = Run::resume(other, &folder, RUN, &folder.join("rules"), settings())
        .err()
        .unwrap();
    assert!(error.contains("is for toymin, not toymixed"), "{error}");
}

#[test]
fn the_log_has_the_reason_of_every_refusal() {
    let model = model("toymin");
    let folder = folder("reasons");
    let run = start_alone(model, &folder);
    run.assign("b", &["`or`".into()]).unwrap();
    let expect = |agent: &str, tool: &str, arguments: Value, expected: &[Reason]| {
        let _ = run.call_json(agent, tool, &arguments);
        assert_eq!(reasons(&folder), expected, "{tool} {arguments}");
    };
    let submit = |rules: &[&str], replaces: &[RuleId], expected: &[Reason]| {
        let arguments = json!({ "rules": rules.join("\n"), "replaces": replaces });
        expect("a", "submit_rule", arguments, expected);
    };
    use Reason::*;
    expect("a", "submit_rule", json!({ "rule": ADD }), &[Arguments]);
    expect("a", "remove_rule", json!({}), &[Arguments]);
    // These could not change anything.
    expect("a", "work_list", json!({ "rule": ADD }), &[]);
    expect("a", "work_list", json!({ "entry": "?" }), &[]);
    expect("a", "check", json!({ "rules": WRONG }), &[]);
    expect("a", "check", json!({ "rules": "select" }), &[]);
    submit(&["select sub"], &[], &[Format]);
    submit(&["; nothing"], &[], &[Format]);
    submit(&[SUB, WRONG], &[], &[Wrong]);
    submit(&[CONSTANT], &[], &[]);
    // The compiler calculates `abs` from `sub` and `xor`.
    submit(&[ABS], &[], &[Breaks]);
    expect("b", "submit_rule", json!({ "rules": SUB }), &[NotYours]);

    submit(&[ADD], &[], &[]);
    let add = entry(&run, "`add`").rules.remove(0).id;
    let old = RuleId {
        number: 0,
        ..add.clone()
    };
    let other = RuleId {
        name: "other".into(),
        ..add.clone()
    };
    submit(&[ADD], &[], &[Names]);
    submit(&[ADD], &[add.clone(), add.clone()], &[Names]);
    submit(&[ADD], std::slice::from_ref(&old), &[Outdated]);
    submit(&[SUB], std::slice::from_ref(&add), &[Uncovers]);
    expect("a", "remove_rule", json!({ "rule": other }), &[NoSuchRule]);
    expect("a", "remove_rule", json!({ "rule": add }), &[Uncovers]);
    let several = json!({ "rules": SUB, "replaces": [add, other] });
    expect("b", "submit_rule", several, &[NotYours, NoSuchRule]);
    run.finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    submit(&[SUB], &[], &[Ended]);
    drop(run);
    resume(model, &folder);
}

/// What the generator says about all rules together. A missing copy has its own kind.
#[test]
fn the_log_says_if_a_copy_is_missing() {
    let folder = folder("copies");
    let run = start_alone(model("toyshort"), &folder);
    let sum = "select branch_sum\n  (branch (eq (add $a $b) $a) @l)\n  \
               ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb=$a\n  BEQ target=@l";
    let changed = submit(&run, "a", &[sum]);
    assert!(changed.refused[0].contains("no rule copies"), "{changed:?}");
    assert_eq!(reasons(&folder), [Reason::MissingCopy]);
    let copy = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a";
    let same_name = sum.replace("branch_sum", "Branch_sum");
    let changed = submit(&run, "a", &[copy, sum, &same_name]);
    assert!(changed.refused[0].contains("is also named"), "{changed:?}");
    assert_eq!(reasons(&folder), [Reason::RuleSet]);
    add(&run, "a", &[copy, sum]);
    assert_eq!(reasons(&folder), []);
}

/// Each call and its answer are there, with what only the log says.
#[test]
fn the_log_has_everything() {
    let model = model("toymin");
    let folder = folder("log");
    let run = start_alone(model, &folder);
    let answer = add(&run, "a", &[ADD]);
    let _ = run.call_json("b", "submit", &json!({ "text": 5 }));
    let arguments = harness::tools::CheckArguments {
        rules: Some("?".into()),
        run: None,
    };
    let error = run.call("b", Call::Check(arguments)).unwrap_err();
    let lines = fs::read_to_string(log(&folder)).unwrap();
    let lines: Vec<Value> = lines
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let events: Vec<_> = lines.iter().map(|line| &line["event"]).collect();
    assert_eq!(events.len(), 8);
    assert_eq!(events[0]["started"]["isa"], "toymin");
    assert_eq!(events[2]["called"]["call"]["arguments"]["rules"], ADD);
    assert_eq!(
        (
            &events[2]["called"]["agent"],
            &events[3]["changed"]["added"]
        ),
        (&json!("a"), &json!([ADD]))
    );
    let answered = &events[4]["answered"];
    assert_eq!(
        (&answered["call"], &answered["answer"]["Ok"]),
        (&json!(2), &json!(answer))
    );
    let proof = &answered["proofs"][0];
    assert!(proof["milliseconds"].is_u64() && proof["tested"].as_str().unwrap().contains("passed"));
    let solver = &proof["solver"];
    assert_eq!(solver["method"], "bits");
    assert!(solver["bits_milliseconds"].is_u64() && solver["whole_numbers_milliseconds"].is_null());
    assert_eq!(answered["stack_pointer"], json!([]));
    let malformed = &events[5]["malformed"];
    assert_eq!(malformed["arguments"], r#"{"text":5}"#);
    assert!(malformed["error"].as_str().unwrap().contains("`submit`"));
    assert_eq!(events[7]["answered"]["answer"]["Err"], error);
}

#[test]
fn the_runner_finds_its_own_events_again_and_no_agent_sees_them() {
    let model = model("toymin");
    let folder = folder("runner_events");
    let run = start_alone(model, &folder);
    let events = [
        RunnerEvent::Began {
            version: "secret".into(),
            model: "secret".into(),
            cache: "secret".into(),
            variables: vec!["secret".into()],
            settings: None,
        },
        RunnerEvent::Failed {
            agent: "a".into(),
            reason: "secret".into(),
        },
        RunnerEvent::Unpaused,
    ];
    run.record_runner(events[0].clone()).unwrap();
    add(&run, "a", &[ADD]);
    run.record_runner(events[1].clone()).unwrap();
    let message = RunnerEvent::Message {
        agent: "a".into(),
        message: "secret".into(),
    };
    run.record_runner(message).unwrap();
    drop(run);
    let run = resume(model, &folder);
    run.record_runner(events[2].clone()).unwrap();
    assert_eq!(run.runner_events().unwrap(), events);
    let name = &run.work_list().unwrap().entries[0].name;
    for arguments in [json!({}), json!({ "entry": name })] {
        let answer = run.call_json("a", "work_list", &arguments);
        let answer = serde_json::to_string(&answer.unwrap()).unwrap();
        assert!(!answer.contains("secret"), "{answer}");
    }
}
