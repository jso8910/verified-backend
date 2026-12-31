//! The search at the start of a run. Nearly all tests begin with a saved result with few
//! rules, because a real search takes long.
use std::{
    collections::BTreeSet,
    env, fs,
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use harness::{
    LargerRules, Run, Settings,
    log::{Event, LeftOut, Line, SearchChecked, Searched, word},
};
use model::TargetModel;
use rules::{
    RuleSet,
    work_list::{SearchState, State},
};
use search::{Compared, Found, Undecided, Unread};
use serde_json::{Value, json};

mod common;
#[path = "common/saved.rs"]
mod saved;
#[path = "common/times.rs"]
mod times;
use common::{LIMIT, folder, model, versions};
use saved::{EIGHT_TIMES, LBU, RULES, RUN, found, larger, save};
use times::time_in;

type Target = &'static TargetModel<'static>;

/// Any public ISA.
fn target(name: &str) -> Target {
    let (machine, abi) = match name {
        "arm7tdmi" => (isa_arm::machine(), isa_arm::abi::aapcs32()),
        "lanai" => (isa_lanai::machine(), isa_lanai::abi::abi()),
        "or1k" => (isa_or1k::machine(), isa_or1k::abi::abi()),
        "rv32im" => (isa_riscv::machine(), isa_riscv::abi::ilp32()),
        _ => return model(name),
    };
    let (machine, abi) = Box::leak(Box::new((machine, abi)));
    Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()))
}

/// What agents get after the search in `VB_FOUND`, a `search.json`. It may be from another
/// version of the tool, because this only counts. An agent gets at most `VB_GROUP` entries.
#[test]
#[ignore = "a measurement"]
fn measure_groups() {
    let text = fs::read_to_string(env::var("VB_FOUND").unwrap()).unwrap();
    let mut found: Found = serde_json::from_str(&text).unwrap();
    let most = env::var("VB_GROUP").unwrap().parse().unwrap();
    let (name, model) = (found.isa.clone(), target(&found.isa));
    found.versions = search::Versions::current();
    let folder = folder(&format!("groups-{name}"));
    save(&folder, &found);
    let run = Run::start(model, &folder, RUN, Settings::new(LIMIT)).unwrap();
    run.search(LIMIT).unwrap();
    let optional = run.optional_for_agents().unwrap();
    let list = run.work_list().unwrap();
    let errors = list.errors().collect();
    let entries = list.entries.iter();
    let optional: Vec<_> = entries.filter(|e| optional.contains(&e.name)).collect();
    println!("{name}: {:?}", run.search_summary().unwrap().unwrap());
    let mut agents = 0;
    for (what, entries) in [("error", errors), ("optional", optional)] {
        for group in harness::groups(entries, most) {
            agents += 1;
            let agent = agents.to_string();
            run.assign(&agent, &group).unwrap();
            let answer = run.call_json(&agent, "work_list", &json!({})).unwrap();
            let length = json!(answer).to_string().len();
            println!(
                "{name}: {} of {what}, {length} bytes: {group:?}",
                group.len()
            );
        }
    }
}

/// How long a run takes with the rules of `VB_RULES`, a rule file for the ISA `VB_ISA`.
#[test]
#[ignore = "a measurement"]
fn measure() {
    let name = env::var("VB_ISA").unwrap();
    let text = fs::read_to_string(env::var("VB_RULES").unwrap()).unwrap();
    let model = target(&name);
    let folder = folder(&format!("measure-{name}"));
    let found = found(model, &text);
    println!("{name}: {} rules", found.rules().count());
    save(&folder, &found);
    let settings = || Settings::new(LIMIT);
    let time =
        |what: &str, start: Instant| println!("{what}: {:.1} s", start.elapsed().as_secs_f64());
    let start = Instant::now();
    let run = Run::start(model, &folder, RUN, settings()).unwrap();
    time("start", start);
    let start = Instant::now();
    run.search(LIMIT).unwrap();
    time("search", start);
    println!(
        "{} rules in the run",
        RuleSet::parse(model, &run.rules().unwrap())
            .unwrap()
            .rules
            .len()
    );
    drop(run);
    let start = Instant::now();
    let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).unwrap();
    time("continue", start);
    let start = Instant::now();
    let missing = run
        .finish(&folder.join("rules"), &versions(run.model()))
        .unwrap();
    time("finish", start);
    println!("missing: {missing:?}");
}

/// The names of [`RULES`].
const NAMES: [&str; 4] = ["add", "sub", "and", "xor"];
const COPY: &str = "select copy\n  (copy $a)\n  MOV rd=$dst rs=$a";
/// For toyshort. The compiler needs a rule for copies before it can use it.
const NEEDS_COPY: &str = "select branch_sum\n  (branch (eq (add $a $b) $a) @l)\n  \
                          ADD rd=$a -> $t rs=$b\n  CMP rs=$t rb=$a\n  BEQ target=@l";

fn settings() -> Settings {
    Settings::new(LIMIT)
}

fn start(model: Target, folder: &Path) -> Run<'static> {
    Run::start(model, folder, RUN, settings()).unwrap()
}

fn resume(model: Target, folder: &Path) -> Run<'static> {
    Run::resume(model, folder, RUN, &folder.join("rules"), settings()).unwrap()
}

fn log(folder: &Path) -> std::path::PathBuf {
    folder.join(RUN).join("log.jsonl")
}

fn lines(folder: &Path) -> Vec<Line> {
    let text = fs::read_to_string(log(folder)).unwrap();
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn searched(folder: &Path) -> Vec<Searched> {
    let events = lines(folder).into_iter().map(|line| line.event);
    let searched = events.filter_map(|event| match event {
        Event::Searched(searched) => Some(searched),
        _ => None,
    });
    searched.collect()
}

fn checked(folder: &Path) -> SearchChecked {
    let mut events = lines(folder).into_iter().rev().map(|line| line.event);
    let checked = events.find_map(|event| match event {
        Event::SearchChecked(checked) => Some(checked),
        _ => None,
    });
    checked.unwrap()
}

/// How many rules are proved and how many candidates are undecided, for one operation and
/// for larger patterns.
fn numbers(searched: &Searched) -> [(usize, usize); 2] {
    [searched.operations, searched.larger.unwrap()].map(|count| (count.proved, count.undecided))
}

/// The names of the rules, in their order.
fn names(run: &Run) -> Vec<String> {
    let set = RuleSet::parse(run.model(), &run.rules().unwrap()).unwrap();
    set.rules.into_iter().map(|rule| rule.name).collect()
}

/// The search of a run for toyshort that has saved these rules, also for larger patterns.
fn search_toyshort(folder: &Path, rules: &[&str]) -> Run<'static> {
    search_with(model("toyshort"), folder, rules, settings())
}

fn search_with(model: Target, folder: &Path, rules: &[&str], settings: Settings) -> Run<'static> {
    let mut found = found(model, "");
    found.compared[0].proved = rules.iter().map(|&rule| rule.into()).collect();
    save(folder, &found);
    let run = Run::start(model, folder, RUN, settings).unwrap();
    run.search(LIMIT).unwrap();
    run
}

#[test]
fn takes_the_proved_rules() {
    let model = model("toymin");
    let folder = folder("search-takes");
    let run = start(model, &folder);
    let state = |run: &Run, name: &str| {
        let list = run.work_list().unwrap();
        let entry = list.entries.iter().find(|entry| entry.name == name);
        let entry = entry.unwrap();
        (entry.state, entry.search.clone().unwrap().state)
    };
    assert_eq!(
        state(&run, "`add`"),
        (State::Open, SearchState::NotSearched)
    );
    save(&folder, &found(model, RULES));
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run), NAMES);
    assert_eq!(state(&run, "`add`"), (State::Covered, SearchState::Found));
    assert_eq!(state(&run, "`or`"), (State::Open, SearchState::NothingFits));

    // The number of the rules is the line of the search, so the log shows their origin.
    let lines = lines(&folder);
    let [started, searched, checked, changed] = &lines[..] else {
        panic!("{lines:?}");
    };
    assert!(matches!(started.event, Event::Started { .. }));
    assert!(matches!(&searched.event, Event::Searched(s) if numbers(s) == [(4, 0), (0, 0)]));
    let Event::SearchChecked(checked) = &checked.event else {
        panic!("{checked:?}");
    };
    assert_eq!(
        (checked.questions.proofs.len(), checked.left_out.len()),
        (4, 0)
    );
    // Nobody else says what the rules cover.
    let list = run.work_list().unwrap();
    let states = list.entries.iter();
    let states = states.map(|entry| (entry.name.clone(), word(&entry.state)));
    assert_eq!(checked.states, Some(states.collect()));
    assert_eq!(checked.states.as_ref().unwrap()["`add`"], "covered");
    assert!(matches!(&changed.event, Event::Changed(c) if c.call() == searched.number));

    // Once is enough, also after a stop. The list still says what was found.
    let before = fs::read(log(&folder)).unwrap();
    run.search(LIMIT).unwrap();
    assert_eq!(fs::read(log(&folder)).unwrap(), before);
    drop(run);
    let run = resume(model, &folder);
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run), NAMES);
    assert_eq!(state(&run, "`or`"), (State::Open, SearchState::NothingFits));
    // No call waits for an answer.
    let events: Vec<_> = self::lines(&folder).into_iter().skip(4).collect();
    assert!(
        matches!(
            &events[..],
            [Line {
                event: Event::Continued { .. },
                ..
            }]
        ),
        "{events:?}"
    );
}

/// With the same rules as without a stop.
#[test]
fn a_search_continues_wherever_it_was_cut_off() {
    let model = model("toymin");
    let folder = folder("search-cut");
    save(&folder, &found(model, RULES));
    let run = start(model, &folder);
    run.search(LIMIT).unwrap();
    drop(run);
    let all = fs::read(log(&folder)).unwrap();
    let ends = (1..=all.len()).filter(|end| all[end - 1] == b'\n');
    let cuts: BTreeSet<_> = ends.flat_map(|end| [end - 1, end, end + 40]).collect();
    let mut again = 0;
    for cut in cuts.into_iter().filter(|cut| *cut <= all.len()) {
        fs::write(log(&folder), &all[..cut]).unwrap();
        let complete = all[..cut].iter().filter(|byte| **byte == b'\n').count();
        let run = match complete {
            0 => start(model, &folder),
            _ => resume(model, &folder),
        };
        assert_eq!(names(&run).len(), if complete == 4 { 4 } else { 0 });
        run.search(LIMIT).unwrap();
        assert_eq!(names(&run), NAMES, "cut at {cut}");
        // The same result is in the log only once.
        assert_eq!(searched(&folder).len(), 1, "cut at {cut}");
        again += usize::from(complete < 4);
        drop(run);
        assert_eq!(names(&resume(model, &folder)), NAMES);
    }
    assert!(again > 4);
}

const KILLED: &str = "VB_TEST_KILLED_SEARCH";

/// Not a test of its own: the process that the next test kills.
#[test]
fn search_that_is_killed() {
    if let Some(folder) = env::var_os(KILLED) {
        resume(model("toymin"), Path::new(&folder))
            .search(LIMIT)
            .unwrap();
    }
}

fn spawn(folder: &Path) -> Child {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["search_that_is_killed", "--exact"]);
    command.env(KILLED, folder).spawn().unwrap()
}

#[test]
fn a_search_continues_after_it_was_killed() {
    let model = model("toymin");
    let folder = folder("search-killed");
    drop(start(model, &folder));
    let kill = |mut child: Child| {
        child.kill().unwrap();
        child.wait().unwrap();
    };
    // While it really searches. Nothing of that is saved.
    let child = spawn(&folder);
    while lines(&folder).len() < 2 {
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(300));
    kill(child);
    assert_eq!(searched(&folder), []);
    assert!(!folder.join(RUN).join("search.json").exists());

    // While it proves the rules, and around the last lines.
    save(&folder, &found(model, RULES));
    for wait in [0, 5, 20, 50, 100, 200, 400] {
        let count = lines(&folder).len();
        let mut child = spawn(&folder);
        while lines(&folder).len() <= count && child.try_wait().unwrap().is_none() {
            thread::sleep(Duration::from_micros(300));
        }
        thread::sleep(Duration::from_millis(wait));
        kill(child);
        let run = resume(model, &folder);
        // All or none.
        assert!([0, 4].contains(&names(&run).len()), "{:?}", names(&run));
        assert!(searched(&folder).len() <= 1);
    }
    let run = resume(model, &folder);
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run), NAMES);
}

/// The search has proved it, so somebody or something is badly wrong.
#[test]
fn a_wrong_rule_ends_the_run() {
    let model = model("toymin");
    let folder = folder("search-wrong");
    let wrong = "select or\n  (or $a $b)\n  XOR rd=$dst ra=$a rb=$b";
    save(&folder, &found(model, &format!("{RULES}\n{wrong}")));
    let run = start(model, &folder);
    let error = run.search(LIMIT).unwrap_err();
    assert!(
        error.starts_with("SERIOUS MISTAKE: the rule `or`"),
        "{error}"
    );
    assert_eq!(run.rules().unwrap_err(), error);
    assert_eq!(run.search(LIMIT).unwrap_err(), error);
    drop(run);
    let last = lines(&folder).pop().unwrap().event;
    assert!(matches!(last, Event::Contradicted(all) if all[0].rule.contains("XOR")));
    assert_eq!(
        Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).err(),
        Some(error)
    );
}

#[test]
fn a_timeout_adds_no_rule() {
    let model = model("toymin");
    let folder = folder("search-timeout");
    save(&folder, &found(model, RULES));
    let run = Run::start(model, &folder, RUN, Settings::new(Duration::ZERO)).unwrap();
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run), [""; 0]);
    let left_out = checked(&folder).left_out;
    assert_eq!(left_out.len(), 4);
    for (LeftOut { rule, reason }, name) in left_out.iter().zip(NAMES) {
        assert!(rule.starts_with(&format!("select {name}\n")), "{rule}");
        assert!(reason.starts_with("unknown: "), "{reason}");
    }
    let report = run.search_report().unwrap();
    assert!(report.contains("4 found for"), "{report}");
    assert!(report.contains("0 were taken and 4 left out"), "{report}");
    assert!(left_out.iter().all(|left| report.contains(&left.reason)));
}

/// Such a rule is taken, and only the report says that something is not known.
#[test]
fn the_report_counts_late_answers_about_the_stack_pointer() {
    // It writes its result twice, so there is something to ask.
    let twice = "select twice\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                 CADD rd=$t -> $dst rs1=r0";
    let copy = "select copy\n  (copy $a)\n  CMV rd=$dst rs1=$a";
    for (limit, late) in [(LIMIT, 0), (Duration::ZERO, 1)] {
        let mut settings = settings();
        settings.stack_pointer_limit = limit;
        let folder = folder(&format!("search-late-{late}"));
        let run = search_with(model("toymixed"), &folder, &[twice, copy], settings);
        assert_eq!(names(&run), ["twice", "copy"]);
        let report = run.search_report().unwrap();
        let line = format!("the results of {late} of the taken rules may be in the stack pointer");
        assert!(report.contains(&line), "{report}");
    }
}

/// Q308: the answers in the search count too. The line after them can be missing, if the
/// program was killed, and an old log has only the names.
#[test]
fn an_answer_that_contradicts_the_search_ends_the_run() {
    // It writes its result twice, so there is something to ask.
    let twice = "select twice\n  (add $a #c)\n  ADDI rd=$t rs1=$a imm=c\n  \
                 CADD rd=$t -> $dst rs1=r0";
    let copy = "select copy\n  (copy $a)\n  CMV rd=$dst rs1=$a";
    let model = model("toymixed");
    let folder = folder("search-contradicts");
    drop(search_with(model, &folder, &[twice, copy], settings()));
    let honest = fs::read_to_string(log(&folder)).unwrap();
    for (is_old, is_killed) in [(false, false), (true, false), (false, true)] {
        let mut lines: Vec<Value> = honest
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        if is_killed {
            assert!(lines.pop().unwrap()["event"].get("changed").is_some());
        }
        let checked = lines
            .iter_mut()
            .find_map(|line| line["event"].get_mut("search_checked"));
        let [answer] = &mut checked.unwrap()["stack_pointer"].as_array_mut().unwrap()[..] else {
            panic!("{honest}");
        };
        answer["answer"] = match answer["answer"].as_str().unwrap() {
            "yes" => "no".into(),
            "no" => "yes".into(),
            other => panic!("{other}"),
        };
        if is_old {
            answer.as_object_mut().unwrap().remove("text").unwrap();
        }
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(log(&folder), lines).unwrap();
        let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings());
        // Without the last line, the run has no rules yet, and the search proves them again.
        assert_eq!(run.is_ok(), is_killed);
        let error = run.and_then(|run| run.search(LIMIT)).unwrap_err();
        for part in ["SERIOUS MISTAKE", "`twice`", "is in line 3 of the log"] {
            assert!(error.contains(part), "{error}");
        }
    }
}

/// Q355: also if the search has proved a rule, or a proof of the search found it wrong, and
/// an agent asks about the same rule.
#[test]
fn a_proof_of_the_search_is_compared_too() {
    let add = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
    let model = model("toymin");
    let folder = folder("search-proved");
    drop(search_with(model, &folder, &[add], settings()));
    let honest = fs::read_to_string(log(&folder)).unwrap();
    let is_wrong = add.replace("  ADD rd", "  SUB rd");
    for is_old in [false, true] {
        let mut lines: Vec<Value> = honest
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        // The run does not have the rule any more.
        let checked = lines
            .iter_mut()
            .find_map(|line| line["event"].get_mut("search_checked"));
        let proof = &mut checked.unwrap()["proofs"][0];
        proof["text"] = is_wrong.clone().into();
        if is_old {
            let proof = proof.as_object_mut().unwrap();
            assert!(proof.remove("text").is_some() && proof.remove("answer").is_some());
        }
        let changed = lines
            .iter_mut()
            .find_map(|line| line["event"].get_mut("changed"));
        let changed = changed.unwrap();
        changed["added"][0] = is_wrong.clone().into();
        let removed = json!({ "changed": {
            "call": changed["call"],
            "removed": [changed["added"][0].as_str().unwrap().split_whitespace().nth(1)],
            "added": [],
        } });
        let number = lines.len();
        lines.push(json!({ "number": number, "milliseconds": 0, "event": removed }));
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(log(&folder), lines).unwrap();
        let run = Run::resume(model, &folder, RUN, &folder.join("rules"), settings()).unwrap();
        run.assign("a", &[]).unwrap();
        let error = run.call_json("a", "check", &json!({ "rules": is_wrong }));
        let error = error.unwrap_err();
        assert!(
            error.contains("`proved` before, and now `wrong: "),
            "{error}"
        );
        assert!(error.contains("is in line 3 of the log"), "{error}");
    }
}

/// Also if the rule that it needs comes later.
#[test]
fn a_rule_that_needs_another_one_is_taken() {
    let folder = folder("search-copy");
    let run = search_toyshort(&folder, &[NEEDS_COPY, COPY]);
    assert_eq!(names(&run), ["branch_sum", "copy"]);
    assert_eq!(checked(&folder).left_out, []);
}

#[test]
fn only_refused_rules_are_left_out() {
    let folder = folder("search-refused");
    let or = "select or\n  (or $a $b)\n  OR rd=$a -> $dst rs=$b";
    // Without its copy, one is refused. Two names differ only in upper case. One name is
    // there twice.
    let same_name = NEEDS_COPY.replace("branch_sum", "Branch_sum");
    let run = search_toyshort(&folder, &[NEEDS_COPY, or]);
    assert_eq!(names(&run), [""; 0]);
    let left_out = checked(&folder).left_out;
    assert!(
        left_out
            .iter()
            .all(|left| left.reason.contains("no rule copies")),
        "{left_out:?}"
    );
    drop(run);

    let folder = common::folder("search-names");
    let run = search_toyshort(&folder, &[COPY, or, NEEDS_COPY, or, &same_name]);
    assert_eq!(names(&run), ["copy", "or", "branch_sum"]);
    let left_out = checked(&folder).left_out;
    let reasons: Vec<_> = left_out.iter().map(|left| &*left.reason).collect();
    assert_eq!(left_out.len(), 2, "{left_out:?}");
    assert!(reasons[0].contains("has the same name"), "{reasons:?}");
    assert!(reasons[1].contains("is also named"), "{reasons:?}");
}

#[test]
fn a_run_with_only_the_search_ends_with_a_report() {
    let model = model("toymin");
    let folder = folder("search-only");
    save(&folder, &found(model, RULES));
    let run = start(model, &folder);
    assert!(run.search_report().is_err());
    let rules = folder.join("rules");
    let missing = run
        .finish_search(LIMIT, &rules, &versions(run.model()))
        .unwrap();
    let written = fs::read_to_string(rules.join("toymin").join(RUN).join("toymin.rules")).unwrap();
    assert_eq!(written, run.rules().unwrap());
    let report = run.search_report().unwrap();
    for part in [
        "Only single instructions and sequences of two were tried",
        "60 seconds for each candidate of the search, 600 seconds for all proofs of one pattern",
        "4 were taken and 0 left out",
        "- `or` (required, open): no rule applies. Nothing that was tried fits",
        "Found, but left out: none",
        "Not decided: none",
        "Not compared: none",
        "with one instruction: 0 found for 0 patterns",
        "Larger patterns with a proved rule: none",
        "Instructions without a larger pattern: none",
    ] {
        assert!(report.contains(part), "{part}\n{report}");
    }
    assert!(!missing.is_empty());
    // An optional entry can be broken, and then the compiler fails for it too.
    let errors =
        ["(required, open)", "(optional, broken)"].map(|kind| report.matches(kind).count());
    assert_eq!(errors.iter().sum::<usize>(), missing.len(), "{report}");
    drop(run);
    // Printing it again changes nothing.
    let run = resume(model, &folder);
    run.finish_search(LIMIT, &rules, &versions(run.model()))
        .unwrap();
    assert_eq!(run.search_report().unwrap(), report);
}

/// The report must not say more than was tried, also for larger patterns.
#[test]
fn the_report_says_what_was_not_tried() {
    let model = model("toymin");
    let folder = folder("search-gaps");
    let late = "select late\n  (load8u (add $a #c))\n  LBU rd=$dst imm=c ra=$a\n";
    let mut found = found(model, RULES);
    found.larger = vec![Compared {
        pattern: "(load8u (add $a #c))".into(),
        proved: vec![],
        undecided: vec![Undecided {
            rule: late.into(),
            reason: "too late".into(),
        }],
    }];
    found.unread = vec![Unread {
        instruction: "NOP".into(),
        reason: "it has no result".into(),
    }];
    found.never_applied = 3;
    found.not_searched = vec!["(or $a $b)".into()];
    found.not_compared = vec!["(shl $a $b)".into()];
    found.cannot_run = vec!["TRAP: it\nstops".into()];
    found.left_out = vec!["ROT: more constants".into()];
    save(&folder, &found);
    let run = start(model, &folder);
    run.finish_search(LIMIT, &folder.join("rules"), &versions(run.model()))
        .unwrap();
    assert_eq!(names(&run), NAMES);
    let [searched] = &searched(&folder)[..] else {
        panic!("the search is in the log once");
    };
    assert_eq!(numbers(searched), [(4, 0), (0, 1)]);
    let report = run.search_report().unwrap();
    for part in [
        "one operation: 4 found for",
        "4 were taken and 0 left out",
        "- `or` (required, open): no rule applies. Not searched; the time was over for (or $a $b)\n",
        "- `shl` (required, open): no rule applies. Nothing that was compared fits, but not \
         everything was compared\n",
        "Not compared:\n- 3 sequences were not compared",
        "it is not known that nothing fits these: (shl $a $b)\n",
        "- Not searched for sequences, because the time was over: (or $a $b)\n",
        "- Not compared to the end: TRAP: it stops\n",
        "- Not compared to the end: ROT: more constants\n",
        "one instruction: 0 found for 1 patterns. 1 candidates were not decided",
        "Not decided:\n- too late\n    select late\n",
        "Instructions without a larger pattern:\n- Not read as a pattern, because it has no \
         result: NOP\n",
    ] {
        assert!(report.contains(part), "{part}\n{report}");
    }
    assert!(!report.contains("Nothing that was tried fits"), "{report}");
    drop(run);

    // Without the file, the report says that it does not know this.
    fs::remove_file(folder.join(RUN).join("search.json")).unwrap();
    let report = resume(model, &folder).search_report().unwrap();
    assert!(
        report.contains("not decided, not compared or not read"),
        "{report}"
    );
    assert!(!report.contains("Not compared:"), "{report}");
}

/// Q310. They go the same way as all others, and come last.
#[test]
fn takes_larger_patterns_too() {
    let model = model("toymin");
    let folder = folder("search-larger");
    let mut found = found(model, RULES);
    // Two rules cannot have one name, wherever they are.
    let same_name = LBU.replace("select lbu", "select add");
    found.larger = vec![
        larger("(load8u (add $a #c))", LBU),
        larger("(load8u (add $a #c))", &same_name),
    ];
    save(&folder, &found);
    let run = start(model, &folder);
    let state = || {
        let list = run.work_list().unwrap();
        let entry = list.entries.iter().find(|entry| entry.name == "`load8u`");
        entry.unwrap().state
    };
    assert_eq!(state(), State::Open);
    run.finish_search(LIMIT, &folder.join("rules"), &versions(run.model()))
        .unwrap();
    // The compiler can use the larger pattern for every address.
    assert_eq!(state(), State::Covered);
    let expected: Vec<_> = NAMES.into_iter().chain(["lbu"]).collect();
    assert_eq!(names(&run), expected);
    let checked = checked(&folder);
    // Nothing is asked about the second rule with the same name.
    assert_eq!(checked.questions.proofs.len(), 5);
    let [left_out] = &checked.left_out[..] else {
        panic!("{:?}", checked.left_out);
    };
    assert!(
        left_out.reason.contains("has the same name"),
        "{left_out:?}"
    );
    assert_eq!(numbers(&searched(&folder)[0]), [(4, 0), (2, 0)]);
    let summary = run.search_summary().unwrap().unwrap();
    assert_eq!((summary.found, summary.left_out), (6, 1));
    let report = run.search_report().unwrap();
    for part in [
        "with one instruction: 2 found for 2 patterns",
        "5 were taken and 1 left out",
        "Larger patterns with a proved rule:\n- (load8u (add $a #c))\n",
    ] {
        assert!(report.contains(part), "{part}\n{report}");
    }

    // The run is proved again when it continues, also these.
    drop(run);
    let run = resume(model, &folder);
    assert_eq!(names(&run), expected);
}

/// Q321. The run waits only if there are more than the limit, and nothing is lost then.
#[test]
fn very_many_larger_patterns_need_a_choice() {
    let model = model("toymin");
    let mut found = found(model, RULES);
    let more = LBU.replace("select lbu", "select more");
    found.larger = vec![
        larger("(load8u (add $a #c))", LBU),
        larger("(load8u (add $a #c))", &more),
    ];
    let with = |larger_rules| Settings {
        larger_rules,
        ..settings()
    };
    let all: Vec<_> = NAMES.into_iter().chain(["lbu", "more"]).collect();

    let folder = folder("search-larger-few");
    save(&folder, &found);
    let run = Run::start(model, &folder, RUN, with(LargerRules::UpTo(2))).unwrap();
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run), all);
    let report = run.search_report().unwrap();
    assert!(!report.contains("whoever ran this chose"), "{report}");

    for (choice, expected) in [
        (LargerRules::Take, &all[..]),
        (LargerRules::LeaveOut, &NAMES[..]),
    ] {
        let folder = common::folder("search-larger-many");
        save(&folder, &found);
        let few = || with(LargerRules::UpTo(1));
        let resume =
            |settings| Run::resume(model, &folder, RUN, &folder.join("rules"), settings).unwrap();
        let run = Run::start(model, &folder, RUN, few()).unwrap();
        let error = run.search(LIMIT).unwrap_err();
        assert!(error.contains("found 2 rules for larger"), "{error}");
        assert!(error.contains("more than 1 are only"), "{error}");
        // Nobody can overlook it: it still waits when it continues without a choice.
        drop(run);
        let run = resume(few());
        assert_eq!(run.search(LIMIT).unwrap_err(), error);
        assert_eq!(names(&run), Vec::<String>::new());
        assert_eq!(run.search_summary().unwrap(), None);
        drop(run);

        let run = resume(with(choice));
        run.search(LIMIT).unwrap();
        assert_eq!(names(&run), expected);
        // The search did not run again.
        assert_eq!(searched(&folder).len(), 1);
        let left_out = all.len() - expected.len();
        let checked = checked(&folder);
        assert_eq!(
            (checked.left_out.len(), checked.larger_left_out),
            (0, left_out)
        );
        let summary = run.search_summary().unwrap().unwrap();
        assert_eq!((summary.found, summary.left_out), (6, left_out));
        let report = run.search_report().unwrap();
        let line = "all 2 rules for larger patterns were left out, because whoever ran this chose";
        assert_eq!(report.contains(line), left_out == 2, "{report}");
        // It has the rules now, so nobody has to choose again.
        drop(run);
        let run = resume(few());
        run.search(LIMIT).unwrap();
        assert_eq!(names(&run), expected);
    }
}

/// The only real search here, so it takes longer than all others together. The larger
/// patterns must not make the compiler fail at an entry that another rule covers.
#[test]
fn a_real_search_covers_every_required_entry() {
    let model = model("toyshort");
    let folder = folder("search-real");
    let run = start(model, &folder);
    let missing = run.finish_search(LIMIT, &folder.join("rules"), &versions(run.model()));
    assert_eq!(missing, Ok(vec![]));
    let list = run.work_list().unwrap();
    let required = list.entries.iter().filter(|entry| entry.is_required);
    let states: Vec<_> = required.map(|entry| entry.state).collect();
    assert_eq!(states, [State::Covered; 54]);
    assert!(numbers(&searched(&folder)[0])[1].0 > 0);
    let found = Found::read(
        &fs::read_to_string(folder.join(RUN).join("search.json")).unwrap(),
        "toyshort",
    );
    let found = found.unwrap().unwrap();
    let left_out = checked(&folder).left_out;
    let taken = names(&run);
    for text in found.rules() {
        let rule = &RuleSet::parse(model, text).unwrap().rules[0];
        let is_taken = taken.contains(&rule.name);
        assert!(is_taken || left_out.iter().any(|left| left.rule == text));
    }
}

/// A wrong one ends the run, and one that is late is left out and named.
#[test]
fn larger_patterns_get_the_same_checks() {
    let model = model("toymin");
    let wrong = LBU.replace("imm=c ra", "imm=0 ra");
    let folder = folder("search-larger-wrong");
    let mut found = found(model, RULES);
    found.larger = vec![larger("(load8u (add $a #c))", &wrong)];
    save(&folder, &found);
    let error = start(model, &folder).search(LIMIT).unwrap_err();
    assert!(
        error.starts_with("SERIOUS MISTAKE: the rule `lbu`"),
        "{error}"
    );

    let folder = common::folder("search-larger-late");
    found.larger = vec![larger("(load8u (add $a #c))", LBU)];
    save(&folder, &found);
    let run = Run::start(model, &folder, RUN, Settings::new(Duration::ZERO)).unwrap();
    run.search(LIMIT).unwrap();
    let left_out = checked(&folder).left_out;
    assert_eq!(left_out.len(), 5);
    assert_eq!(left_out[4].rule, LBU);
    assert!(run.search_report().unwrap().contains("select lbu\n"));
}

/// A log from before a run took larger patterns must not look as if there were none.
#[test]
fn an_older_log_says_nothing_about_larger_patterns() {
    let model = model("toymin");
    let folder = folder("search-older");
    let mut found = found(model, RULES);
    save(&folder, &found);
    let run = start(model, &folder);
    run.search(LIMIT).unwrap();
    drop(run);
    let text = fs::read_to_string(log(&folder)).unwrap();
    let mut lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let numbers = lines[1]["event"]["searched"].as_object_mut().unwrap();
    // The other numbers have the same place as before.
    assert_eq!(numbers["proved"], 4);
    numbers.remove("larger").unwrap();
    let write = |lines: &[Value]| {
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(log(&folder), lines).unwrap();
    };
    write(&lines);
    let run = resume(model, &folder);
    let report = run.search_report().unwrap();
    assert!(report.contains("larger patterns: not known"), "{report}");
    assert!(report.contains("one operation: 4 found"), "{report}");
    drop(run);

    // If its rules are not in the run yet, the result counts again, with a new line.
    write(&lines[..2]);
    found.larger = vec![larger("(load8u (add $a #c))", LBU)];
    save(&folder, &found);
    let run = resume(model, &folder);
    run.search(LIMIT).unwrap();
    assert_eq!(names(&run).last().unwrap(), "lbu");
    assert_eq!(searched(&folder).len(), 2);
}

/// Only what the decision names: a found rule was left out, certain numbers, no answer, and
/// a search without time.
#[test]
fn some_optional_entries_are_for_agents() {
    let model = model("toymin");
    let folder = folder("search-optional");
    let mut result = found(model, &[RULES, EIGHT_TIMES].join("\n"));
    let mut undecided = |pattern: &str| {
        let compared = result.compared.iter_mut().find(|c| c.pattern == pattern);
        compared.unwrap().undecided.push(Undecided {
            rule: format!("select open\n  {pattern}\n  ADDI rd=$dst ra=$a imm=0"),
            reason: "no answer after 60 seconds".into(),
        });
    };
    // A required one, one for all registers, and one for certain numbers.
    for pattern in ["(or $a $b)", "(rotl $a $b)", "(rotr $a #c)"] {
        undecided(pattern);
    }
    // The second one is only one of two forms (Q326).
    result.not_searched = vec!["(abs $a)".into(), "(divu $a #c)".into()];
    // This is no reason.
    result.not_compared = vec!["(bswap $a)".into()];
    save(&folder, &result);
    let run = start(model, &folder);
    assert_eq!(run.optional_for_agents().unwrap(), BTreeSet::new());
    assert_eq!(run.search_summary().unwrap(), None);
    run.search(LIMIT).unwrap();
    let expected = ["`abs`", "`divu`", "`mul`", "`rotl`", "`rotr`"].map(str::to_owned);
    assert_eq!(run.optional_for_agents().unwrap(), expected.clone().into());
    let summary = run.search_summary().unwrap().unwrap();
    assert_eq!(
        (summary.found, summary.left_out, summary.undecided),
        (5, 0, 3)
    );
    // The rule for `add` also adds to the registers of the frame.
    let in_frame = ["r13", "r14"].map(|name| format!("`add` at any distance from `{name}`"));
    let mut covered = BTreeSet::from(NAMES.map(|name| format!("`{name}`")));
    covered.extend(in_frame);
    assert_eq!(summary.covered, covered);
    let report = run.search_report().unwrap();
    assert!(
        report.contains("; the time was over for (divu $a #c)\n"),
        "{report}"
    );
    // What agents get to know about it has neither the time nor the reason.
    run.assign("a", &expected).unwrap();
    let mut seen = vec![];
    for arguments in [json!({}), json!({ "entry": "`rotl`" })] {
        let answer = run.call_json("a", "work_list", &arguments).unwrap();
        seen.push(json!(answer).to_string());
    }
    for answer in &seen {
        assert_eq!(time_in(answer), None, "{answer}");
        assert!(answer.contains(r#""undecided":["ADDI"]"#), "{answer}");
    }
    assert!(seen[0].contains(r#""only_with_numbers":["SLLI"]"#));
    drop(run);
    let run = resume(model, &folder);
    assert_eq!(run.optional_for_agents().unwrap(), expected.into());
}

/// The same as for one instruction.
#[test]
fn a_sequence_for_certain_numbers_is_a_reason_for_an_agent() {
    let model = model("toymin");
    let folder = folder("search-optional-sequence");
    let three_times = "select mul_slli_add\n  (mul $a #c)\n  if c == 3\n  \
                       SLLI rd=$t ra=$a shamt=1\n  ADD rd=$dst ra=$t rb=$a\n";
    save(&folder, &found(model, three_times));
    let run = start(model, &folder);
    run.search(LIMIT).unwrap();
    let expected = BTreeSet::from(["`mul`".to_owned()]);
    assert_eq!(run.optional_for_agents().unwrap(), expected);
    run.assign("a", &["`mul`".into()]).unwrap();
    let answer = run.call_json("a", "work_list", &json!({})).unwrap();
    assert!(
        json!(answer)
            .to_string()
            .contains(r#""only_with_numbers":["SLLI + ADD"]"#)
    );
}

/// Without time, every rule is left out. Only one of them is for an optional entry.
#[test]
fn an_optional_entry_whose_rule_was_left_out_is_for_agents() {
    let model = model("toymin");
    let folder = folder("search-optional-late");
    let average = "select average\n  (avgflooru $a $b)\n  AND rd=$and ra=$a rb=$b\n  \
                   XOR rd=$xor ra=$a rb=$b\n  SRLI rd=$half ra=$xor shamt=1\n  \
                   ADD rd=$dst ra=$and rb=$half\n";
    let mut settings = settings();
    settings.proof_limit = Duration::ZERO;
    let mut found = found(model, &[RULES, average].join("\n"));
    // A larger pattern is no reason, although this one is for `mul`.
    let twice = "select twice_the_sum\n  (mul (add $a $b) 2)\n  ADD rd=$sum ra=$a rb=$b\n  \
                 ADD rd=$dst ra=$sum rb=$sum\n";
    found.larger = vec![larger("(mul (add $a $b) 2)", twice)];
    save(&folder, &found);
    let run = Run::start(model, &folder, RUN, settings).unwrap();
    run.search(LIMIT).unwrap();
    assert_eq!(checked(&folder).left_out.len(), 6);
    let expected = BTreeSet::from(["`avgflooru`".to_owned()]);
    assert_eq!(run.optional_for_agents().unwrap(), expected);
}

/// Between the search and its proofs. The log must say which file the rules come from.
#[test]
fn a_changed_file_gets_a_new_line() {
    let model = model("toymin");
    let folder = folder("search-changed");
    let add = found(model, RULES.split("\n\n").next().unwrap());
    save(&folder, &add);
    let run = start(model, &folder);
    run.search(LIMIT).unwrap();
    drop(run);
    let all = fs::read_to_string(log(&folder)).unwrap();
    let until_searched: String = all.split_inclusive('\n').take(2).collect();
    let mut value: Value = serde_json::from_str(until_searched.lines().last().unwrap()).unwrap();
    let sub = found(model, RULES.split("\n\n").nth(1).unwrap());
    let same_numbers = Searched::new(&sub, "", None);
    let first = searched(&folder).remove(0);
    assert_eq!(same_numbers.operations, first.operations);
    // An old log has no hash.
    let old = {
        value["event"]["searched"]
            .as_object_mut()
            .unwrap()
            .remove("file")
            .unwrap();
        let start = until_searched.lines().next().unwrap();
        format!("{start}\n{value}\n")
    };
    for (log_before, file, lines_after, expected) in [
        (&until_searched, &add, 1, "add"),
        (&until_searched, &sub, 2, "sub"),
        (&old, &add, 2, "add"),
    ] {
        fs::write(log(&folder), log_before).unwrap();
        save(&folder, file);
        let run = resume(model, &folder);
        run.search(LIMIT).unwrap();
        assert_eq!(names(&run), [expected]);
        assert_eq!(searched(&folder).len(), lines_after);
        let lines = lines(&folder);
        let last = |is: fn(&Event) -> bool| lines.iter().rfind(|line| is(&line.event)).unwrap();
        let line = last(|event| matches!(event, Event::Searched(_))).number;
        let changed = last(|event| matches!(event, Event::Changed(_)));
        assert!(matches!(&changed.event, Event::Changed(c) if c.call() == line));
    }

    // After the change, nothing reads a changed file any more.
    let state = |run: &Run| {
        let list = run.work_list().unwrap();
        let entry = list.entries.iter().find(|entry| entry.name == "`add`");
        entry.unwrap().search.clone().unwrap().state
    };
    assert_eq!(state(&resume(model, &folder)), SearchState::Found);
    save(&folder, &sub);
    let run = resume(model, &folder);
    assert_eq!(state(&run), SearchState::NotSearched);
    assert_eq!(names(&run), ["add"]);
    assert!(run.search_report().unwrap().contains("damaged, changed or"));
}

/// All get the answer that the search is done, and it happens once.
#[test]
fn several_threads_search_once() {
    let model = model("toymin");
    let folder = folder("search-threads");
    save(&folder, &found(model, RULES));
    let run = start(model, &folder);
    thread::scope(|scope| {
        let all = [(); 3].map(|()| scope.spawn(|| run.search(LIMIT)));
        for one in all {
            assert_eq!(one.join().unwrap(), Ok(()));
        }
    });
    assert_eq!(names(&run), NAMES);
    let lines = lines(&folder);
    assert!(
        matches!(
            lines.iter().map(|line| &line.event).collect::<Vec<_>>()[..],
            [
                Event::Started { .. },
                Event::Searched(_),
                Event::SearchChecked(_),
                Event::Changed(_)
            ]
        ),
        "{lines:?}"
    );
}

#[test]
fn the_search_comes_before_agents() {
    let model = model("toymin");
    let folder = folder("search-late");
    save(&folder, &found(model, RULES));
    let run = start(model, &folder);
    run.assign("a", &["`or`".into()]).unwrap();
    let error = run
        .finish_search(LIMIT, &folder.join("rules"), &versions(run.model()))
        .unwrap_err();
    assert!(error.contains("this run has agents"), "{error}");
    let or = "select or\n  (or $a $b)\n  OR rd=$dst ra=$a rb=$b";
    let rules = serde_json::json!({ "rules": or });
    run.call_json("a", "submit_rule", &rules).unwrap();
    let error = run.search(LIMIT).unwrap_err();
    assert!(error.contains("before all other changes"), "{error}");
    assert_eq!(names(&run), ["or"]);
    drop(run);
    // Their change is not that of the search.
    let run = resume(model, &folder);
    let error = run.search(LIMIT).unwrap_err();
    assert!(error.contains("before all other changes"), "{error}");
    assert_eq!(names(&run), ["or"]);
}
