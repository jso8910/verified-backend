//! Before the agents begin, the tool tries the rules of the start without those of one operation
//! at a time. `toymin` has three such operations, in this order: `eq`, `ltu` and `lts`.
use std::{num::NonZero, sync::atomic::AtomicUsize};

use harness::log::{Measurement, ProgramResult, TriedWithout, WithoutRules};

use super::{
    leading::{LEADING, place, wanted},
    measuring::{
        OTHERS, RUNS, Test, both, during_a_measurement, expected, finish, program, wait_for,
    },
    shares::ask,
    *,
};

const ONE: NonZero<usize> = NonZero::<usize>::MIN;
const TWO: NonZero<usize> = NonZero::new(2).unwrap();
const LTS: &str = "select lts\n  (lts $a $b)\n  SLT rd=$dst ra=$a rb=$b";

/// With the rules of every operation, and a file for each program that the linker of the stand-in
/// makes instead of `program`: how many instructions it runs more, and how many it has more
/// that never run. So a rule is bad if its file is larger.
fn test(name: &str, files: &[(&str, usize, usize)]) -> Test {
    let mut test = Test::with_all_rules(&format!("start-rules-{name}"));
    test.options.keeps_start_rules = false;
    for (file, runs, others) in files {
        let program = program(RUNS + runs, OTHERS + others, 0);
        test.stand_in.write(&format!("with/{file}"), program);
    }
    test
}

/// Both are bad, and `lts` is worse. The third number is after that.
const TWO_BAD: [(&str, usize, usize); 3] = [("ltu+lts", 3, 0), ("lts", 2, 0), ("ltu", 1, 0)];

fn try_all(run: &Optimization, at_once: NonZero<usize>) {
    assert_eq!(run.try_start_rules(at_once, || false), Ok(true));
}

fn tried(folder: &Path) -> Vec<TriedWithout> {
    let all = happened(folder).into_iter();
    let all = all.filter_map(|happened| match happened {
        OptimizationEvent::TriedWithout(tried) => Some(*tried),
        _ => None,
    });
    all.collect()
}

/// What each line of the tries says, without the line of a start or what depends on the time.
fn said(folder: &Path) -> Vec<String> {
    let lines = lines(folder);
    let said = lines.iter().filter_map(|line| match &line.event {
        Event::Changed(change) => {
            let Event::Optimization(OptimizationEvent::TriedWithout(tried)) =
                &lines[change.call() as usize].event
            else {
                panic!("line {} removes nothing that was tried", line.number);
            };
            assert!(change.added().is_empty());
            Some(format!("without {}", tried.rules.join(", ")))
        }
        Event::Optimization(OptimizationEvent::TriedWithout(tried)) => {
            let result = match &tried.result {
                WithoutRules::Needed(why) => format!("needed: {}", why.join("; ")),
                WithoutRules::Measured(Measurement::Compared(compared)) => {
                    let numbers = |result: &ProgramResult| match result {
                        ProgramResult::Numbers { cycles, bytes, .. } => format!("{cycles}/{bytes}"),
                        ProgramResult::Failed { problem, .. } => format!("{problem:?}"),
                    };
                    let [old, new] = &compared.programs[0].levels[0];
                    format!("{} -> {}", numbers(old), numbers(new))
                }
                WithoutRules::Measured(other) => format!("{other:?}"),
            };
            Some(format!("{}: {result}", tried.rules.join(", ")))
        }
        Event::Optimization(OptimizationEvent::StartRulesTried) => Some("end".into()),
        _ => None,
    });
    said.collect()
}

/// The names of the accepted rules, as an agent sees them.
fn names(run: &Optimization, agent: &str) -> BTreeSet<String> {
    let all = call(run, agent, "list_rules", json!({ "others": true })).unwrap();
    let rules = all["rules"].as_array().unwrap().iter();
    rules
        .map(|rule| rule["id"]["name"].as_str().unwrap().into())
        .collect()
}

#[test]
fn the_largest_gain_goes_first_and_then_all_others_are_tried_again() {
    let test = test("largest", &TWO_BAD);
    let run = test.try_start().unwrap();
    let error = run.begin("a", Some("all")).unwrap_err();
    assert!(error.contains("rules of the start"), "{error}");
    try_all(&run, ONE);
    let expected_lines = [
        "eq_zero, eq: 13/68 -> 13/68",
        "ltu: 13/68 -> 12/64",
        "lts: 13/68 -> 11/60",
        "without lts",
        "eq_zero, eq: 11/60 -> 11/60",
        "ltu: 11/60 -> 10/56",
        "without ltu",
        "eq_zero, eq: 10/56 -> 10/56",
        "end",
    ];
    assert_eq!(said(&test.folder), expected_lines);
    // LLVM can replace these too, but the log says which ones have no rule any more.
    let all = tried(&test.folder);
    assert_eq!(all[2].entries, ["`lts`"]);
    assert_eq!(all[2].uncovered, ["`les`", "`gts`", "`ges`"]);
    // What is open without `lts` is no news any more.
    assert_eq!(all[4].uncovered, all[1].uncovered);
    let versions: Vec<_> = all.iter().map(|tried| tried.version).collect();
    assert_eq!(versions, [0, 0, 0, 1, 1, 2]);
    // There is nothing left to do, also after a restart.
    try_all(&run, ONE);
    drop(run);
    let run = test.resume();
    try_all(&run, ONE);
    assert_eq!(said(&test.folder), expected_lines);
    run.begin("a", Some("all")).unwrap();
    let names = names(&run, "a");
    assert!(names.contains("eq") && names.contains("branch_lts"));
    assert!(!names.contains("lts") && !names.contains("ltu"));
}

/// The line of a try has a small number, and so has the first call. And a removed rule is a
/// rule like any other one.
#[test]
fn a_removed_rule_can_be_submitted_again_and_is_measured() {
    let test = test("again", &TWO_BAD);
    let run = test.try_start().unwrap();
    try_all(&run, TWO);
    run.begin("a", Some("all")).unwrap();
    note(&run, "a", "idea", "text");
    submit(&run, "a", LTS, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    let compared = test.compared();
    assert_eq!(compared[0].version, 2);
    let old = expected(RUNS, OTHERS);
    assert_eq!(both(&compared[0]), [old, expected(RUNS + 2, OTHERS)]);
    assert_eq!(both(&compared[1]), [old, expected(RUNS - 5, OTHERS + 5)]);
}

/// Without a removal, the version of the rules is still that of the tries.
#[test]
fn nothing_gets_better() {
    let test = test("nothing", &[]);
    let run = test.try_start().unwrap();
    try_all(&run, TWO);
    let mut said = said(&test.folder);
    assert_eq!(said.pop().unwrap(), "end");
    said.sort();
    let same = ["eq_zero, eq", "lts", "ltu"].map(|rules| format!("{rules}: 10/56 -> 10/56"));
    assert_eq!(said, same);
    run.begin("a", Some("all")).unwrap();
    let listed = call(&run, "a", "list_rules", json!({ "others": true })).unwrap();
    assert!(listed.get(REMOVED).is_none(), "{listed}");
    note(&run, "a", "idea", "text");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    finish(&run, "a", 1);
    let new = expected(RUNS - 5, OTHERS + 5);
    assert_eq!(
        both(&test.compared()[0]),
        [expected(RUNS, OTHERS), new],
        "the first submission gets a compiler of its own"
    );
}

/// Where agents find the removed rules.
const REMOVED: &str = "removed_before_the_agents";

/// Without `lts`, both means get better. Without one of the others, each program fails. Agents
/// hear nothing of that, and no name of a program.
#[test]
fn agents_hear_only_what_was_removed() {
    let cases = [
        ("WrongResult", program(1, 0, 3)),
        ("TooLong", program(1010, 0, 0)),
    ];
    for (problem, failing) in cases {
        let files = [("eq+lts", 5, 0), ("eq+ltu", 0, 0)];
        let mut test = test(&format!("heard-{problem}"), &files);
        test.stand_in.write("program", failing);
        test.options.has_areas = true;
        let run = test.try_start().unwrap();
        try_all(&run, ONE);
        let last = [
            "without lts".to_owned(),
            format!("eq_zero, eq: 10/56 -> {problem}"),
            format!("ltu: 10/56 -> {problem}"),
            "end".into(),
        ];
        assert!(said(&test.folder).ends_with(&last), "{problem}");
        run.lead_with(LEADING);
        run.begin("o", None).unwrap();
        let areas = [("orders", "(lts _ _)", "a"), ("sums", "(add _ _)", "b")];
        for (group, (area, entry, agent)) in areas.into_iter().enumerate() {
            call(&run, "o", "start_agent", wanted(area, &[entry])).unwrap();
            place(&run, group, area, agent);
        }
        let check = |run: &Optimization| {
            let lts = json!({ "pattern": "(lts _ _)" });
            let add = json!({ "pattern": "(add _ _)" });
            let asked = [
                ("o", "overview", json!({}), true),
                ("o", "overview", json!({ "agent": "a" }), false),
                ("o", "list_rules", json!({}), true),
                ("o", "list_rules", lts.clone(), true),
                ("o", "list_rules", add.clone(), false),
                ("o", "list_rules", json!({ "after": "eq" }), false),
                ("a", "list_rules", json!({}), true),
                ("a", "list_rules", add, false),
                // It is outside of this area.
                ("b", "list_rules", json!({}), false),
                ("b", "list_rules", json!({ "others": true }), true),
                ("b", "list_rules", lts, true),
            ];
            for (agent, tool, arguments, is_shown) in asked {
                // This also looks for names of programs.
                let answer = ask(run, agent, tool, arguments.clone()).unwrap();
                let removed = answer.get(REMOVED);
                assert_eq!(removed.is_some(), is_shown, "{agent} {tool} {arguments}");
                let Some(removed) = removed else {
                    continue;
                };
                let lts = json!([{
                    "operation": "`lts`", "rules": ["lts"],
                    "cycles_at_O2": 0.666667, "bytes_at_Os": 0.736842,
                }]);
                assert_eq!(removed["operations"], lts);
                let fields: BTreeSet<_> = removed.as_object().unwrap().keys().collect();
                assert!(fields.into_iter().eq(["note", "operations"]), "{removed}");
                for word in ["eq", "ltu", "wrong", "fail"] {
                    let text = removed.to_string();
                    assert!(!text.contains(word), "{word}: {text}");
                }
            }
        };
        check(&run);
        drop(run);
        let run = test.resume();
        run.lead_with(LEADING);
        check(&run);
    }
}

/// The gain would be the largest one each time.
#[test]
fn rules_stay_if_something_fails_or_only_one_mean_gets_better() {
    let cases = [
        ("wrong", program(1, 0, 3), "WrongResult"),
        ("long", program(1010, 0, 0), "TooLong"),
        ("cycles", program(RUNS, OTHERS + 5, 0), "10/76"),
        ("bytes", program(RUNS + 5, 0, 0), "15/60"),
    ];
    for (name, without, result) in cases {
        let test = test(name, &[("lts", 5, 0)]);
        test.stand_in.write("program", without);
        let run = test.try_start().unwrap();
        try_all(&run, TWO);
        let said = said(&test.folder);
        assert_eq!(said.len(), 4, "{said:?}");
        let line = format!("lts: 15/76 -> {result}");
        assert!(said.contains(&line), "{said:?}");
        let all = tried(&test.folder);
        let wrong: Vec<_> = all.iter().flat_map(TriedWithout::wrong_results).collect();
        match name {
            "wrong" => {
                assert_eq!(wrong.len(), 6);
                assert_eq!(wrong[0], "first at -O2 without the rules of `lts`");
            }
            _ => assert_eq!(wrong, [""; 0]),
        }
        run.begin("a", Some("all")).unwrap();
        assert!(names(&run, "a").contains("lts"));
    }
}

/// A second measurement could hide the wrong result of another program.
#[test]
fn a_wrong_result_is_not_measured_again_if_the_tool_fails_too() {
    let test = test("wrong-and-killed", &[("lts", 5, 0)]);
    test.stand_in.write("program", program(1, 0, 3));
    let run = test.try_start().unwrap();
    fs::create_dir(test.stand_in.place.join("killed-without")).unwrap();
    test.stand_in.write("killed-without/lts-1-O2", "1");
    try_all(&run, ONE);
    let all = tried(&test.folder);
    assert_eq!(all.len(), 3);
    let lts = all.iter().find(|tried| tried.rules == ["lts"]).unwrap();
    assert!(
        matches!(
            &lts.result,
            WithoutRules::Measured(Measurement::ToolFailed { .. })
        ),
        "{:?}",
        lts.result
    );
    let wrong = lts.wrong_results();
    assert_eq!(wrong[0], "first at -O2 without the rules of `lts`");
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    run.begin("a", Some("all")).unwrap();
    assert!(names(&run, "a").contains("lts"));
}

/// A required entry is covered by a `rewrite` that needs the operation.
#[test]
fn rules_that_a_required_entry_needs_are_not_measured() {
    let mut test = test("needed", &[("lts", 5, 0)]);
    let old = "select branch_lts\n  (branch (lts $a $b) @l)\n";
    let rewrite = "rewrite branch_lts\n  (branch (lts $a $b) @l)\n  \
                   (branch (eq (xor (lts $a $b) 1) 0) @l)";
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    let rest = text.split(old).nth(1).expect("the rule has changed");
    let old = format!("{old}{}", rest.split("\n\n").next().unwrap());
    let more = [LTS];
    let finished = base::finish_with("start-rules-rewrite", &[(&old, rewrite)], &more);
    test.folder = base::copy(&finished, "start-rules-rewritten");
    let run = test.try_start().unwrap();
    try_all(&run, ONE);
    let said = said(&test.folder);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].starts_with("lts: needed: no rule covers"),
        "{said:?}"
    );
    assert!(said[0].contains("branch"), "{said:?}");
    run.begin("a", Some("all")).unwrap();
}

/// The lines come in the order in which the measurements end.
#[test]
fn the_work_list_decides_between_two_with_the_same_gain() {
    let files = [("ltu+lts", 3, 0), ("lts", 1, 0), ("ltu", 1, 0)];
    let test = test("same", &files);
    let run = test.try_start().unwrap();
    try_all(&run, ONE);
    drop(run);
    let wanted = said(&test.folder);
    assert_eq!(wanted[3], "without ltu");
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let all: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let is_change = |line: &Value| line["event"].get("changed").is_some();
    let first = all.iter().position(is_change).unwrap();
    let mut swapped = all[..first].to_vec();
    let (ltu, lts) = (first - 2, first - 1);
    swapped[ltu]["event"] = all[lts]["event"].clone();
    swapped[lts]["event"] = all[ltu]["event"].clone();
    let swapped: Vec<_> = swapped.iter().map(|line| format!("{line}\n")).collect();
    fs::write(log(&test.folder), swapped.concat()).unwrap();
    try_all(&test.resume(), TWO);
    assert_eq!(said(&test.folder)[3], "without ltu");
}

/// After a line of a measurement, after the last one of a round, after a change, and before
/// the end.
#[test]
fn goes_on_wherever_it_was_killed() {
    let test = test("killed", &TWO_BAD);
    let run = test.try_start().unwrap();
    try_all(&run, ONE);
    drop(run);
    let wanted = said(&test.folder);
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let all: Vec<_> = text.lines().collect();
    let lines = lines(&test.folder);
    let position = |from: usize, is_it: fn(&Event) -> bool| {
        let place = lines[from..].iter().position(|line| is_it(&line.event));
        from + place.unwrap()
    };
    let first = position(0, |event| {
        matches!(
            event,
            Event::Optimization(OptimizationEvent::TriedWithout(_))
        )
    });
    let change = position(first, |event| matches!(event, Event::Changed(_)));
    for count in [first, change - 1, change, all.len() - 2].map(|last| last + 1) {
        fs::write(log(&test.folder), all[..count].join("\n") + "\n").unwrap();
        let run = test.resume();
        assert_eq!(run.has_start_rules_to_try(), Ok(true), "{count}");
        try_all(&run, ONE);
        assert_eq!(said(&test.folder), wanted, "{count}");
        run.begin("a", Some("all")).unwrap();
        assert!(!names(&run, "a").contains("ltu"), "{count}");
    }
}

#[test]
fn stops_between_two_measurements() {
    let test = test("stopped", &TWO_BAD);
    let run = test.try_start().unwrap();
    let asked = AtomicUsize::new(0);
    let is_stopped = || asked.fetch_add(1, Ordering::Relaxed) >= 2;
    assert_eq!(run.try_start_rules(ONE, is_stopped), Ok(false));
    assert_eq!(said(&test.folder).len(), 2);
    assert!(run.begin("a", Some("all")).is_err());
    drop(run);
    try_all(&test.resume(), ONE);
    assert_eq!(said(&test.folder).len(), 9);
}

/// The second try would take as long as the first one.
#[test]
fn stops_before_a_second_try() {
    let test = test("stopped-after-a-failure", &TWO_BAD);
    let run = test.try_start().unwrap();
    fs::create_dir(test.stand_in.place.join("killed-without")).unwrap();
    test.stand_in.write("killed-without/lts-0-O2", "1");
    let is_stopped = || !test.failures().is_empty();
    assert_eq!(run.try_start_rules(ONE, is_stopped), Ok(false));
    assert_eq!(test.failures().len(), 1);
    assert_eq!(said(&test.folder).len(), 2);
    drop(run);
    try_all(&test.resume(), ONE);
    assert_eq!(said(&test.folder).len(), 9);
}

/// Only an optimization whose first line says so ever tries the rules.
#[test]
fn an_old_log_has_no_tries() {
    let test = test("old", &TWO_BAD);
    drop(test.try_start().unwrap());
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let field = "\"tries_start_rules\":true,";
    assert!(text.contains(field));
    fs::write(log(&test.folder), text.replace(field, "")).unwrap();
    let run = test.resume();
    assert_eq!(run.has_start_rules_to_try(), Ok(false));
    try_all(&run, ONE);
    assert_eq!(said(&test.folder), [""; 0]);
    run.begin("a", Some("all")).unwrap();
}

#[test]
fn the_option_must_fit_the_start() {
    let mut test = test("option", &TWO_BAD);
    test.options.keeps_start_rules = true;
    let run = test.try_start().unwrap();
    assert_eq!(run.has_start_rules_to_try(), Ok(false));
    drop(run);
    // It may be missing, and changes nothing then.
    test.options.keeps_start_rules = false;
    let run = test.resume();
    assert_eq!(run.has_start_rules_to_try(), Ok(false));
    drop(run);
    let folder = log(&test.folder);
    fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    drop(test.try_start().unwrap());
    test.options.keeps_start_rules = true;
    let options = test.options.clone();
    let error = try_resume(model("toymin"), &test.folder, (RUN, NAME), options);
    let error = error.map(drop).unwrap_err();
    assert!(error.contains("without --keep-start-rules"), "{error}");
}

/// Somebody kills the compiler of one of two measurements that run at the same time. That says
/// nothing about the rules, so it comes once more.
#[test]
fn a_killed_compiler_is_no_failure_of_the_rules() {
    let test = test("tool", &TWO_BAD);
    let run = test.try_start().unwrap();
    let once = "killed-without/lts-0-O2";
    fs::create_dir(test.stand_in.place.join("killed-without")).unwrap();
    test.stand_in.write(once, "1");
    // The first two are `eq` and `ltu`, so `lts` runs beside one of them.
    test.stand_in.write("hold-measured", "");
    let ended = thread::scope(|scope| {
        let ended = scope.spawn(|| run.try_start_rules(TWO, || false));
        wait_for("two measurements at the same time", || {
            let waiting = fs::read_to_string(test.stand_in.place.join("measuring"));
            let waiting = waiting.unwrap_or_default();
            let folders = waiting.lines().map(|file| Path::new(file).parent());
            folders.collect::<BTreeSet<_>>().len() == 2
        });
        during_a_measurement(&test, || assert_eq!(said(&test.folder), [""; 0]));
        test.stand_in.remove("hold-measured");
        ended.join().unwrap()
    });
    assert_eq!(ended, Ok(true));
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    let start = "without the rules of `lts`: a measurement was stopped";
    assert!(failures[0].starts_with(start), "{failures:?}");
    assert_eq!(
        said(&test.folder)
            .iter()
            .filter(|line| line.starts_with("without"))
            .collect::<Vec<_>>(),
        ["without lts", "without ltu"]
    );
}

/// The rules must not stay only because the tool failed.
#[test]
fn two_failures_of_the_tool_are_an_error() {
    let test = test("twice", &TWO_BAD);
    let run = test.try_start().unwrap();
    fs::create_dir(test.stand_in.place.join("killed-without")).unwrap();
    test.stand_in.write("killed-without/lts-0-O2", "2");
    let error = run.try_start_rules(TWO, || false).unwrap_err();
    for part in ["`lts`", "--continue", "--keep-start-rules"] {
        assert!(error.contains(part), "{error}");
    }
    // The others are in the log, and nothing says that these rules stay.
    let mut before = said(&test.folder);
    before.sort();
    let others = ["eq_zero, eq: 13/68 -> 13/68", "ltu: 13/68 -> 12/64"];
    assert_eq!(before, others);
    assert!(run.begin("a", Some("all")).is_err());
    drop(run);
    try_all(&test.resume(), TWO);
    let said = said(&test.folder);
    assert_eq!(said.len(), 9, "{said:?}");
    assert_eq!(said[2..4], ["lts: 13/68 -> 11/60", "without lts"]);
}

/// Clang ends like this after an internal error, and without enough memory. No program needs the
/// function here, so nothing else fails.
#[test]
fn a_library_function_without_memory_is_no_failure_of_the_rules() {
    let test = test("library", &TWO_BAD);
    let run = test.try_start().unwrap();
    let text = "LLVM ERROR: out of memory";
    test.stand_in.write("library-once-without-lts", text);
    try_all(&run, ONE);
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains(text), "{failures:?}");
    let all = tried(&test.folder);
    assert!(all.iter().all(|tried| match &tried.result {
        WithoutRules::Measured(Measurement::Compared(compared)) =>
            compared.broken_functions.is_empty(),
        _ => false,
    }));
    assert_eq!(said(&test.folder)[3], "without lts");
}

/// The same with all rules. Without `lts`, this function really does not compile, and nobody
/// would notice that it gets lost.
#[test]
fn a_library_function_without_memory_hides_no_lost_function() {
    let test = test("library-accepted", &[("lts", 2, 0)]);
    let text = "LLVM ERROR: out of memory";
    test.stand_in.write("library-once", text);
    test.stand_in.write("library-lost-without-lts", "");
    let run = test.try_start().unwrap();
    try_all(&run, ONE);
    assert!(test.stand_in.place.join("library-first").exists());
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    for part in ["with the accepted rules", text] {
        assert!(failures[0].contains(part), "{failures:?}");
    }
    let said = said(&test.folder);
    assert!(!said.contains(&"without lts".into()), "{said:?}");
    let all = tried(&test.folder);
    let lost = all.iter().map(|tried| match &tried.result {
        WithoutRules::Measured(Measurement::Compared(compared)) => compared.broken_functions.len(),
        other => panic!("{other:?}"),
    });
    assert_eq!(lost.collect::<Vec<_>>(), [0, 0, 1]);
}

/// This says nothing about the rules, also if it happens without them too.
#[test]
fn a_library_function_that_fails_twice_is_an_error() {
    let test = test("library-twice", &TWO_BAD);
    let text = "LLVM ERROR: out of memory";
    test.stand_in.write("internal-error-library", text);
    let run = test.try_start().unwrap();
    let error = run.try_start_rules(ONE, || false).unwrap_err();
    let parts = [
        "with the accepted rules, the library function",
        text,
        "--continue",
        "--keep-start-rules",
    ];
    for part in parts {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(test.failures().len(), 2);
    assert_eq!(said(&test.folder), [""; 0]);
    assert!(run.begin("a", Some("all")).is_err());
    drop(run);
    test.stand_in.remove("internal-error-library");
    try_all(&test.resume(), ONE);
    assert_eq!(said(&test.folder).len(), 9);
}

/// The accepted rules and those without `eq` miss a function, for different reasons.
#[test]
fn both_sides_of_a_removal_get_a_second_try() {
    let test = test("library-both-sides", &TWO_BAD);
    test.stand_in
        .write("library-once", "LLVM ERROR: out of memory");
    test.stand_in.write("killed-library-without-eq", "");
    let run = test.try_start().unwrap();
    let ended = run.try_start_rules(ONE, || false);
    assert_eq!(ended, Ok(true), "{:#?}", test.failures());
}
