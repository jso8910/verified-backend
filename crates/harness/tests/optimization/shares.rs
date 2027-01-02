//! Which share of the cycles belongs to each rule, with the stand-in for LLVM of
//! `common/measured.rs`. `marked/` has the same programs with marks.
use std::time::Instant;

use super::{
    accepting::accept,
    leading::LEADING,
    measuring::{
        BRANCH, OTHERS, RUNS, Stop, Test, both, during_a_measurement, expected, finish, marked,
        program, wait_for,
    },
    *,
};

const PATTERN: &str = "pattern_cycles";

/// What no agent may read. The rules and our texts have none of these words.
const NAMES: [&str; 6] = ["first", "second", "third", "fourth", "program.c", "group/"];

const UNKNOWN: &str = "It is not known yet which share";
const FAILED: &str = "There are no shares and no numbers of uses now";

fn test(name: &str) -> Test {
    let mut test = Test::new(&format!("shares-{name}"));
    test.options.shows_shares = true;
    fs::create_dir_all(test.stand_in.place.join("marked/with")).unwrap();
    test
}

/// Also checks that no answer and no error names a program or a group.
pub fn ask(run: &Optimization, agent: &str, tool: &str, arguments: Value) -> Result<Value, String> {
    let answer = call(run, agent, tool, arguments);
    let text = json!(answer).to_string();
    for name in NAMES {
        assert!(!text.contains(name), "{tool}: {name}: {text}");
    }
    answer
}

fn shares(run: &Optimization) -> Value {
    let answer = ask(run, "a", "time_shares", json!({})).unwrap();
    assert_eq!(ask(run, "o", "time_shares", json!({})).unwrap(), answer);
    // Both tools use the same measurement.
    let pattern = pattern(run, "(add _ _)").unwrap();
    assert_eq!(pattern["measured"], answer["measured"]);
    answer
}

/// The agent and the orchestrator get the same answer.
fn pattern(run: &Optimization, pattern: &str) -> Result<Value, String> {
    let [of_agent, other] =
        ["a", "o"].map(|agent| ask(run, agent, PATTERN, json!({ "pattern": pattern })));
    assert_eq!(of_agent, other);
    of_agent
}

/// None if nothing is known.
fn lines_of(answer: &Value) -> Vec<String> {
    let lines = answer.get("rules").cloned().unwrap_or_else(|| json!([]));
    serde_json::from_value(lines).unwrap()
}

/// Asks only once, because workers can end a measurement between two questions.
fn are_known(run: &Optimization) -> bool {
    let answer = ask(run, "a", "time_shares", json!({})).unwrap();
    !lines_of(&answer).is_empty()
}

/// What `list_rules` says about this rule.
fn listed(run: &Optimization, rule: &str) -> Option<Value> {
    let answer = ask(run, "a", "list_rules", json!({ "others": true })).unwrap();
    let mut rules = answer["rules"].as_array().unwrap().iter();
    rules.find(|found| found["id"]["name"] == rule).cloned()
}

fn uses_of(run: &Optimization, rule: &str) -> String {
    let listed = listed(run, rule).unwrap();
    listed["uses"].as_str().unwrap().to_owned()
}

/// What both tools say about this rule, which must be the same.
fn share_of(run: &Optimization, rule: &str) -> Option<String> {
    let start = format!("{rule}: ");
    let lines = lines_of(&shares(run));
    let line = lines.iter().find_map(|line| line.strip_prefix(&start));
    let listed = listed(run, rule);
    let share = listed.as_ref().and_then(|listed| listed["share"].as_str());
    assert_eq!(share, line);
    line.map(str::to_owned)
}

/// There is not a single number, in neither tool.
fn has_no_numbers(run: &Optimization, why: &str) {
    let answer = shares(run);
    let measured = answer["measured"].as_str().unwrap();
    assert!(measured.starts_with(why), "{answer}");
    assert_eq!(answer, json!({ "measured": measured, "left_out": 0 }));
    let of_a_pattern = pattern(run, "(add _ _)").unwrap();
    assert_eq!(of_a_pattern, json!({ "measured": measured }));
    let listed = ask(run, "a", "list_rules", json!({ "others": true })).unwrap();
    for field in ["\"share\"", "\"uses\""] {
        assert!(!listed.to_string().contains(field), "{listed}");
    }
    assert!(listed["note"].as_str().unwrap().contains(why), "{listed}");
}

fn start(test: &Test) -> Optimization<'static> {
    let run = test.start();
    run.lead_with(LEADING);
    run.begin("o", None).unwrap();
    run
}

fn work_until_nothing_is_left(run: &Optimization) {
    while run.work().unwrap() {}
}

/// 10 cycles in each program. The one without a group has other marks.
#[test]
fn every_cycle_belongs_to_a_rule_or_to_none() {
    let test = test("all");
    let marks: [&[(usize, &str)]; 3] = [
        &[
            (0, "add"),
            (1, "add"),
            (2, "add"),
            (3, "add"),
            (4, "add:copy"),
            (5, "sub:spill"),
            // Never runs.
            (11, "xor"),
        ],
        &[(0, "sub"), (12, "add")],
        &[(0, "xor"), (1, "xor:copy")],
    ];
    for (index, marks) in marks.into_iter().enumerate() {
        let file = format!("with/add-{index}-O2");
        test.stand_in.write(&file, program(RUNS, OTHERS, 0));
        let file = format!("marked/{file}");
        test.stand_in.write(&file, marked(RUNS, OTHERS, 0, marks));
    }
    let run = start(&test);
    has_no_numbers(&run, UNKNOWN);
    work_until_nothing_is_left(&run);

    let answer = shares(&run);
    assert_eq!(
        answer["measured"],
        "Measured with the rules that are accepted now"
    );
    let lines = lines_of(&answer);
    assert_eq!(
        lines[..2],
        [
            "add: 25.0% of the cycles, in 1 of 2 groups",
            "sub: 10.0% of the cycles, in 2 of 2 groups",
        ]
    );
    // All others, by their names, and then the rules that write no instruction.
    // `xor` runs only in the program without a group.
    let none = "0% of the cycles, because none of its instructions ran in a group";
    let count = lines.iter().filter(|line| line.ends_with(none)).count();
    let (without, rest) = lines[2..].split_at(count);
    assert!(without.iter().all(|line| line.ends_with(none)));
    assert!(without.is_sorted() && rest.is_sorted(), "{lines:?}");
    let rewrite = "wrote no instruction itself";
    assert!(!rest.is_empty() && rest.iter().all(|line| line.contains(rewrite)));
    assert!(lines.contains(&format!("xor: {none}")), "{lines:?}");
    // With those of the two rules, this is 100%, and the next line is a part of them.
    let others = answer["others"].as_array().unwrap();
    assert_eq!(others.len(), 2, "{answer}");
    assert!(others[0].as_str().unwrap().starts_with("65.0% of the"));
    assert!(others[1].as_str().unwrap().starts_with("10.0% of the"));
    assert_eq!(answer.get("note"), None);
    for rule in ["add", "sub", "xor"] {
        assert!(share_of(&run, rule).is_some());
    }
    assert_eq!(test.failures(), [""; 0]);
    // Nobody measures the same again.
    assert!(!run.work().unwrap());

    // It is in no file, so it is measured again after a restart.
    drop(run);
    let run = test.resume();
    has_no_numbers(&run, UNKNOWN);
    work_until_nothing_is_left(&run);
    assert_eq!(shares(&run), answer);
}

/// The program without a group does not count, and a rule can have a share without a place.
#[test]
fn a_rule_has_the_places_where_it_is_used() {
    let test = test("uses");
    let marks: [&[(usize, &str)]; 3] = [
        &[(0, "$uses:add:2"), (5, "$uses:add:1"), (1, "xor")],
        &[(0, "$uses:add:4"), (0, "$uses:sub:1")],
        &[(0, "$uses:add:100"), (0, "$uses:shl:1")],
    ];
    for (index, marks) in marks.into_iter().enumerate() {
        let file = format!("with/add-{index}-O2");
        test.stand_in.write(&file, program(RUNS, OTHERS, 0));
        let file = format!("marked/{file}");
        test.stand_in.write(&file, marked(RUNS, OTHERS, 0, marks));
    }
    let run = start(&test);
    has_no_numbers(&run, UNKNOWN);
    work_until_nothing_is_left(&run);
    assert_eq!(uses_of(&run, "add"), "7 places in 2 of 2 groups");
    assert_eq!(uses_of(&run, "sub"), "1 place in 1 of 2 groups");
    for rule in ["shl", "xor"] {
        assert_eq!(uses_of(&run, rule), "0 places in 0 of 2 groups");
    }
    assert_eq!(
        share_of(&run, "xor").unwrap(),
        "5.0% of the cycles, in 1 of 2 groups"
    );
    let listed = ask(&run, "a", "list_rules", json!({ "others": true })).unwrap();
    let note = listed["note"].as_str().unwrap();
    assert!(note.contains("`uses` counts the places"), "{note}");
    assert_eq!(test.failures(), [""; 0]);
}

/// 10 cycles in each program, and the last one has no group.
#[test]
fn a_pattern_has_the_cycles_of_its_places() {
    let test = test("patterns");
    let marks: [&[(usize, &str)]; 3] = [
        &[
            (0, "$operation:0:one:(add $_ $_)"),
            (0, "$operation:1:many:(shl $_ 2)"),
            (0, "$operation:2:one:(add $1 $0)"),
            (0, "$covers:0:0"),
            (0, "$covers:1:1"),
            (0, "$covers:2:2"),
            (0, "add@0"),
            (1, "shl@1"),
            (2, "add@2"),
            (3, "add@2"),
            (4, "sub"),
        ],
        &[
            (0, "$operation:0:one:(add $_ $_)"),
            (0, "$covers:0:0"),
            (0, "add@0"),
        ],
        &[
            (0, "$operation:0:one:(mul $_ $_)"),
            (0, "$covers:0:0"),
            (0, "sub@0"),
        ],
    ];
    for (index, marks) in marks.into_iter().enumerate() {
        let file = format!("with/add-{index}-O2");
        test.stand_in.write(&file, program(RUNS, OTHERS, 0));
        let file = format!("marked/{file}");
        test.stand_in.write(&file, marked(RUNS, OTHERS, 0, marks));
    }
    let run = start(&test);
    has_no_numbers(&run, UNKNOWN);
    work_until_nothing_is_left(&run);
    assert_eq!(test.failures(), [""; 0]);

    let now = "Measured with the rules that are accepted now";
    let most = "This is the most that a rule for this pattern could save, not what it will save";
    assert_eq!(
        pattern(&run, "(add _ _)").unwrap(),
        json!({
            "measured": now,
            "share": "20.0% of the cycles, in 2 of 2 groups",
            "note": most,
        })
    );
    assert_eq!(
        pattern(&run, "(add _ (shl _ #_))").unwrap(),
        json!({
            "measured": now,
            "share": "15.0% of the cycles, in 1 of 2 groups",
            "needed_elsewhere": "5.0% of the cycles, in 1 of 2 groups",
            "note": most,
        })
    );
    // One is only in the program without a group, and one is nowhere.
    for text in ["(mul _ _)", "(add (sub (shl (xor _ _) _) _) _)"] {
        let answer = pattern(&run, text).unwrap();
        assert_eq!(answer["share"], "0%", "{answer}");
        let note = answer["note"].as_str().unwrap();
        assert!(note.contains("replaces the pattern before"), "{note}");
        assert_eq!(answer.as_object().unwrap().len(), 3, "{answer}");
    }
    for (text, error) in [
        (
            "(add (sub (shl (xor (mul _ _) _) _) _) _)",
            "The pattern has 5 operations inside each other, and at most 4 are possible",
        ),
        ("(add $a _)", "`$a` is not allowed"),
        ("(add _ 3)", "`3` is not allowed"),
        ("(plus _ _)", "unknown operation `plus`"),
        ("_", "must be an operation"),
    ] {
        let found = pattern(&run, text).unwrap_err();
        assert!(found.contains(error), "{text}: {found}");
    }
}

/// Then the compiler or the tool is wrong, so no number can be trusted.
#[test]
fn a_wrong_operation_leaves_no_numbers() {
    let test = test("wrong-operation");
    let marks = [
        (0, "$operation:0:one:(plus $_ $_)"),
        (0, "$covers:0:0"),
        (0, "add@0"),
    ];
    let wrong = marked(RUNS, OTHERS, 0, &marks);
    test.stand_in.write("marked/program", wrong);
    let run = start(&test);
    work_until_nothing_is_left(&run);
    has_no_numbers(&run, FAILED);
    let [failure] = &test.failures()[..] else {
        panic!("one failure");
    };
    assert!(failure.contains("unknown operation `plus`"), "{failure}");
}

/// A rule with the name of an old one, and one that is gone.
#[test]
fn an_old_share_is_never_that_of_a_new_rule() {
    let test = test("old");
    let marks = [
        (0, "shl_constant"),
        (1, "add"),
        (0, "$uses:add:3"),
        (0, "$uses:shl_constant:5"),
    ];
    let first = marked(RUNS, OTHERS, 0, &marks);
    test.stand_in.write("marked/program", first);
    let marks = [(0, "shl_constant"), (1, "add_sub")];
    let second = marked(RUNS - 5, OTHERS + 5, 0, &marks);
    test.stand_in.write("marked/with/add_sub", second);
    test.stand_in
        .write("with/renamed", program(RUNS - 6, OTHERS + 6, 0));
    let third = marked(RUNS - 6, OTHERS + 6, 0, &[(0, "renamed")]);
    test.stand_in.write("marked/with/renamed", third);

    let run = start(&test);
    let old = id(&run, "a", "shl_constant");
    let listed = call(&run, "a", "list_rules", json!({ "others": true })).unwrap();
    let mut rules = listed["rules"].as_array().unwrap().iter();
    let text = rules.find(|rule| rule["id"] == old).unwrap()["text"].clone();
    let (head, rest) = text.as_str().unwrap().split_once('\n').unwrap();
    let again = format!("{head}\n  {COMMENT}\n{rest}\n\n{ADD_SUB}");
    submit(&run, "a", &again, json!([old])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    work_until_nothing_is_left(&run);
    let tenth = "10.0% of the cycles, in 2 of 2 groups";
    assert_eq!(share_of(&run, "shl_constant").unwrap(), tenth);
    assert_eq!(share_of(&run, "add_sub"), None);

    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    let new = "not known yet, because the rule is newer than the measurement";
    for rule in ["shl_constant", "add_sub"] {
        assert_eq!(share_of(&run, rule).unwrap(), new);
        assert_eq!(uses_of(&run, rule), new);
    }
    assert_eq!(share_of(&run, "add").unwrap(), tenth);
    assert_eq!(uses_of(&run, "add"), "6 places in 2 of 2 groups");
    let answer = shares(&run);
    let age = "Measured before the last accepted change";
    assert_eq!(answer["measured"], age);
    let gone = "10.0% of the cycles belonged to rules that were replaced or removed since then";
    assert_eq!(answer["others"][0], gone);
    let listed = ask(&run, "a", "list_rules", json!({})).unwrap();
    assert!(listed["note"].as_str().unwrap().starts_with(age));

    work_until_nothing_is_left(&run);
    let fifth = "20.0% of the cycles, in 2 of 2 groups";
    for rule in ["shl_constant", "add_sub"] {
        assert_eq!(share_of(&run, rule).unwrap(), fifth);
    }
    assert_eq!(shares(&run)["others"].as_array().unwrap().len(), 2);

    // The rule is removed, and another one comes.
    let old = id(&run, "a", "add_sub");
    let renamed = ADD_SUB.replace("add_sub", "renamed");
    submit(&run, "a", &renamed, json!([old])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    assert_eq!(accept(&run, "a", 2).unwrap()["is_accepted"], true);
    assert_eq!(share_of(&run, "add_sub"), None);
    assert_eq!(share_of(&run, "renamed").unwrap(), new);
    assert_eq!(share_of(&run, "shl_constant").unwrap(), fifth);
    let gone = gone.replace("10.0%", "20.0%");
    assert_eq!(shares(&run)["others"][0], json!(gone));
    work_until_nothing_is_left(&run);
    let quarter = "25.0% of the cycles, in 2 of 2 groups";
    assert_eq!(share_of(&run, "renamed").unwrap(), quarter);
    assert_eq!(test.failures(), [""; 0]);
}

/// Never a part of the numbers, and no old ones either.
#[test]
fn a_failure_leaves_no_numbers() {
    let test = test("failed");
    let run = start(&test);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    submit(&run, "b", DOUBLE, json!([])).unwrap();
    for agent in ["a", "b"] {
        assert_eq!(finish(&run, agent, 1)["state"], "measured");
    }
    work_until_nothing_is_left(&run);
    assert!(!lines_of(&shares(&run)).is_empty());

    // The tool fails for one program, and then it works.
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    test.stand_in.write("killed-shares-1-O2", "");
    assert!(run.work().unwrap());
    has_no_numbers(&run, UNKNOWN);
    test.stand_in.remove("killed-shares-1-O2");
    work_until_nothing_is_left(&run);
    assert!(!lines_of(&shares(&run)).is_empty());
    let [failure] = &test.failures()[..] else {
        panic!("one failure");
    };
    // Only the log has the name.
    assert!(failure.contains("second"), "{failure}");

    // It fails again and again.
    drop(run);
    let run = test.resume();
    test.stand_in.write("killed-shares-1-O2", "");
    work_until_nothing_is_left(&run);
    has_no_numbers(&run, FAILED);
    assert_eq!(test.failures().len(), 3);
    // Nobody tries it for the same rules now.
    test.stand_in.remove("killed-shares-1-O2");
    assert!(!run.work().unwrap());
    has_no_numbers(&run, FAILED);

    // A mistake of the compiler is the same each time, so it is tried once.
    drop(run);
    let run = test.resume();
    let wrong = marked(RUNS - 5, OTHERS + 5, 0, &[(0, "nobody")]);
    test.stand_in.write("marked/with/add_sub", wrong);
    work_until_nothing_is_left(&run);
    has_no_numbers(&run, FAILED);
    let failures = test.failures();
    assert_eq!(failures.len(), 4);
    assert!(failures[3].contains("`nobody`"), "{failures:?}");

    // It works with the next accepted rules.
    test.stand_in
        .write("marked/with/add_sub", program(RUNS - 5, OTHERS + 5, 0));
    let old = id(&run, "a", "add_sub");
    test.stand_in
        .write("with/renamed", program(RUNS - 6, OTHERS + 6, 0));
    let renamed = ADD_SUB.replace("add_sub", "renamed");
    submit(&run, "a", &renamed, json!([old])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    has_no_numbers(&run, FAILED);
    assert_eq!(accept(&run, "a", 2).unwrap()["is_accepted"], true);
    // Until then, the text says that it failed, also after the first try with these rules.
    test.stand_in.write("killed-shares-1-O2", "");
    assert!(run.work().unwrap());
    assert_eq!(test.failures().len(), 5);
    has_no_numbers(&run, FAILED);
    test.stand_in.remove("killed-shares-1-O2");
    work_until_nothing_is_left(&run);
    assert!(!lines_of(&shares(&run)).is_empty());
}

/// How often each program was compiled for the shares, without and with marks.
fn compiled(test: &Test) -> [usize; 3] {
    // Before the first one, there is no file.
    let files = fs::read_to_string(test.stand_in.place.join("shared")).unwrap_or_default();
    let count = |index| {
        let name = format!("/{index}-O2");
        files.lines().filter(|file| file.contains(&name)).count()
    };
    [0, 1, 2].map(count)
}

/// What has finished is kept as long as the accepted rules and the build of LLVM are the same.
#[test]
fn only_missing_programs_run_again() {
    let test = test("again");
    let run = start(&test);
    test.stand_in.write("killed-shares-1-O2", "");
    assert!(run.work().unwrap());
    assert_eq!(compiled(&test), [2, 1, 2]);
    has_no_numbers(&run, UNKNOWN);
    test.stand_in.remove("killed-shares-1-O2");
    work_until_nothing_is_left(&run);
    assert_eq!(compiled(&test), [2, 3, 2]);
    assert!(!lines_of(&shares(&run)).is_empty());

    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    work_until_nothing_is_left(&run);
    assert_eq!(compiled(&test), [4, 5, 4]);
}

/// The accepted rules stay the same, but another build could compile a program differently.
#[test]
fn all_programs_run_again_after_a_new_build() {
    let test = test("new-build");
    let run = start(&test);
    test.stand_in.write("killed-shares-1-O2", "");
    assert!(run.work().unwrap());
    assert_eq!(compiled(&test), [2, 1, 2]);
    let builds = test.stand_in.builds().len();
    // Its measurement comes before the next try of the shares.
    submit(&run, "a", BRANCH, json!([])).unwrap();
    wait_for("the result", || {
        run.work().unwrap();
        show(&run, "a", 1)["state"] == "measured"
    });
    assert_eq!(test.stand_in.builds().len(), builds + 1);
    assert_eq!(compiled(&test), [2, 1, 2]);
    test.stand_in.remove("killed-shares-1-O2");
    work_until_nothing_is_left(&run);
    assert_eq!(compiled(&test), [4, 3, 4]);
    assert!(!lines_of(&shares(&run)).is_empty());
    assert_eq!(test.failures().len(), 1);
}

/// They would be those of older rules, and measured again at once.
#[test]
fn other_accepted_rules_end_the_measurement() {
    let test = test("changed");
    let run = start(&test);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    wait_for("the result", || {
        // Ends before the shares begin.
        run.work().unwrap();
        show(&run, "a", 1)["state"] == "measured"
    });
    assert!(!are_known(&run));
    test.stand_in.write("hold-shares", "");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the shares", || {
            test.stand_in.place.join("sharing").exists()
        });
        let accepted = during_a_measurement(&test, || accept(&run, "a", 1).unwrap());
        assert_eq!(accepted["is_accepted"], true);
        test.stand_in.remove("hold-shares");
    });
    has_no_numbers(&run, UNKNOWN);
    work_until_nothing_is_left(&run);
    let answer = shares(&run);
    assert_eq!(
        answer["measured"],
        "Measured with the rules that are accepted now"
    );
    assert_eq!(test.failures(), [""; 0]);
}

/// Shares are known, and then the accepted rules themselves make the measurement fail.
#[test]
fn a_failure_because_of_the_rules_hides_older_shares() {
    let test = test("failed-rules");
    // It wrote no instruction.
    let wrong = marked(RUNS - 5, OTHERS + 5, 0, &[(0, "$uses:nobody:1")]);
    test.stand_in.write("marked/with/add_sub", wrong);
    let run = start(&test);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    work_until_nothing_is_left(&run);
    assert!(!lines_of(&shares(&run)).is_empty());
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    work_until_nothing_is_left(&run);
    has_no_numbers(&run, FAILED);
    assert_eq!(test.failures().len(), 1);
}

/// Both use the same accepted rules at the same time, in folders of their own. The shares give
/// way as soon as they can, because the submission needs another build of LLVM.
#[test]
fn a_submission_ends_the_measurement() {
    let test = test("both");
    // If the measurement went on until its end, this would be a failure in the log.
    let wrong = marked(RUNS, OTHERS, 0, &[(0, "nobody")]);
    test.stand_in.write("marked/program", wrong);
    let run = start(&test);
    test.stand_in.write("hold-shares", "");
    let stop = AtomicBool::new(false);
    let is_stopped = || stop.load(Ordering::Relaxed);
    let sharing = || test.stand_in.place.join("sharing").exists();
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        for _ in 0..2 {
            scope.spawn(|| run.keep_working(is_stopped).unwrap());
        }
        wait_for("the shares", sharing);
        // The programs without marks come before the others, and have a folder of their own too.
        let files = fs::read_to_string(test.stand_in.place.join("sharing")).unwrap();
        assert!(!files.is_empty());
        assert!(
            files.lines().all(|file| file.contains("/shares/normal/")),
            "{files}"
        );
        during_a_measurement(&test, || submit(&run, "a", ADD_SUB, json!([])).unwrap());
        // The proof and the measurement can take longer than that on a busy computer.
        let result = || show(&run, "a", 1);
        wait_for("the result", || result()["state"] == "measured");
        let shown = result();
        assert_eq!(shown["measured"]["failed"], json!([]), "{shown}");
        let new = expected(RUNS - 5, OTHERS + 5);
        assert_eq!(both(&test.compared()[0]), [expected(RUNS, OTHERS), new]);

        let builds = test.stand_in.builds().len();
        submit(&run, "a", BRANCH, json!([])).unwrap();
        wait_for("the proof", || {
            show(&run, "a", 2)["state"] == "waits_for_measurement"
        });
        // The files of the shares are still in use.
        assert_eq!(test.stand_in.builds().len(), builds);
        has_no_numbers(&run, UNKNOWN);
        test.stand_in.write("hold", "");
        test.stand_in.remove("hold-shares");
        // It can only begin when nothing uses the old one. Until it ends, the submission waits,
        // so the shares do not start again.
        wait_for("the build", || test.stand_in.builds().len() == builds + 1);
        assert_eq!(test.failures(), [""; 0]);
        let right = marked(RUNS, OTHERS, 0, &[(0, "add")]);
        test.stand_in.write("marked/program", right);
        test.stand_in.remove("hold");
        wait_for("the other result", || {
            show(&run, "a", 2)["state"] == "measured"
        });
        assert_eq!(test.stand_in.builds().len(), builds + 1);
        wait_for("the shares", || are_known(&run));
        assert!(share_of(&run, "add").unwrap().starts_with("10.0%"));
    });
    // To stop is no failure.
    assert_eq!(test.failures(), [""; 0]);
}

/// The library functions come before all programs, and no build of LLVM starts meanwhile.
#[test]
fn a_submission_does_not_wait_for_the_whole_library() {
    let test = test("library");
    let run = start(&test);
    test.stand_in.write("hold-shares-library", "");
    let stop = AtomicBool::new(false);
    let compiled = || {
        let files = fs::read_to_string(test.stand_in.place.join("shared-library"));
        files.unwrap_or_default().lines().count()
    };
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        for _ in 0..2 {
            scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        }
        wait_for("the library", || compiled() > 0);
        let builds = test.stand_in.builds().len();
        submit(&run, "a", BRANCH, json!([])).unwrap();
        wait_for("the proof", || {
            show(&run, "a", 1)["state"] == "waits_for_measurement"
        });
        assert_eq!(test.stand_in.builds().len(), builds);
        // While LLVM is being built, the shares do not start again.
        test.stand_in.write("hold", "");
        test.stand_in.remove("hold-shares-library");
        wait_for("the build", || test.stand_in.builds().len() == builds + 1);
        // Only those that had begun, on four threads.
        let before = compiled();
        assert!(before <= 4, "{before}");
        has_no_numbers(&run, UNKNOWN);
        test.stand_in.remove("hold");
        wait_for("the result", || show(&run, "a", 1)["state"] == "measured");
        wait_for("the shares", || are_known(&run));
        assert!(compiled() > before + 4, "the whole library");
    });
    assert_eq!(test.failures(), [""; 0]);
}

/// A second worker finds nothing to do while the first one measures the shares.
#[test]
fn only_one_measurement_runs_at_a_time() {
    let test = test("one");
    let run = start(&test);
    test.stand_in.write("hold-shares", "");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the shares", || {
            test.stand_in.place.join("sharing").exists()
        });
        let has_worked = during_a_measurement(&test, || run.work().unwrap());
        test.stand_in.remove("hold-shares");
        assert!(!has_worked);
    });
    assert!(!lines_of(&shares(&run)).is_empty());
}

/// Otherwise they would take the computer's time from the measurement of a submission.
#[test]
fn the_shares_wait_while_a_submission_is_measured() {
    let test = test("beside");
    let run = start(&test);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("hold-measured", "");
    thread::scope(|scope| {
        scope.spawn(|| finish(&run, "a", 1));
        wait_for("the measurement", || {
            test.stand_in.place.join("measuring").exists()
        });
        let has_worked = during_a_measurement(&test, || run.work().unwrap());
        test.stand_in.remove("hold-measured");
        assert!(!has_worked);
    });
    work_until_nothing_is_left(&run);
    assert!(!lines_of(&shares(&run)).is_empty());
}

/// Nobody stops the worker here. After `end_run` alone, the shares go on, and the final
/// report can show them.
#[test]
fn the_end_of_the_run_ends_the_measurement() {
    let test = test("end-of-run");
    // If the measurement went on until its end, this would be a failure in the log.
    let wrong = marked(RUNS, OTHERS, 0, &[(0, "nobody")]);
    test.stand_in.write("marked/program", wrong);
    let run = start(&test);
    test.stand_in.write("hold-shares", "");
    let finished = test.folder.join("rules");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the shares", || {
            test.stand_in.place.join("sharing").exists()
        });
        scope.spawn(|| run.finish(&finished, &versions(model("toymin"))).unwrap());
        // After this line, it waits until nobody uses the build of LLVM, and deletes it.
        let is_ending = |line: &Line| matches!(line.event, Event::Ending);
        let has_ended = || lines(&test.folder).iter().any(is_ending);
        wait_for("the end", has_ended);
        test.stand_in.remove("hold-shares");
    });
    assert_eq!(test.failures(), [""; 0]);
}

/// They would otherwise keep the whole program from ending.
#[test]
fn the_end_of_the_work_ends_the_measurement() {
    let test = test("end");
    let run = start(&test);
    test.stand_in.write("hold-shares", "");
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        wait_for("the shares", || {
            test.stand_in.place.join("sharing").exists()
        });
        stop.store(true, Ordering::Relaxed);
        test.stand_in.remove("hold-shares");
    });
    has_no_numbers(&run, UNKNOWN);
    assert_eq!(test.failures(), [""; 0]);
}

/// What an agent sees about this submission. The field is checked for names and code.
fn changed_shares(run: &Optimization, number: u64) -> Option<Vec<String>> {
    let shown = show(run, "a", number)["measured"].clone();
    assert!(shown["totals"].is_array(), "{shown}");
    let asked = json!({ "agent": "a", "submission": number });
    let other = call(run, "o", "overview", asked).unwrap();
    let changes = shown.get("changed_shares")?;
    assert!(other.to_string().contains(&changes.to_string()), "{other}");
    let text = changes.to_string();
    for name in NAMES.iter().chain(&["$", "(", "rd="]) {
        assert!(!text.contains(name), "{name}: {text}");
    }
    let note = changes["note"].as_str().unwrap();
    assert!(note.starts_with("The submission makes the programs slower"));
    Some(lines_of(changes))
}

fn submit_and_measure(run: &Optimization, number: u64, rules: &str, replaces: Value) {
    submit(run, "a", rules, replaces).unwrap();
    assert_eq!(finish(run, "a", number)["state"], "measured");
}

/// One rule for each of the 10 cycles of the accepted rules, and one of its own for each of the
/// 12 cycles with the submission.
#[test]
fn a_slower_submission_shows_the_largest_changes() {
    let test = test("slower");
    let run = start(&test);
    let listed = call(&run, "a", "list_rules", json!({ "others": true })).unwrap();
    let rules = listed["rules"].as_array().unwrap().iter();
    let names = rules.map(|rule| rule["id"]["name"].as_str().unwrap());
    let mut names: Vec<_> = names.take(RUNS + 3).collect();
    let marks: Vec<_> = names.iter().copied().enumerate().collect();
    test.stand_in
        .write("marked/program", marked(RUNS, OTHERS, 0, &marks));
    let marks: Vec<_> = (0..RUNS + 5).map(|index| (index, "sub_add")).collect();
    test.stand_in
        .write("marked/with/sub_add", marked(RUNS + 2, OTHERS, 0, &marks));
    submit_and_measure(&run, 1, SUB_ADD, json!([]));
    let shown = changed_shares(&run, 1).unwrap();
    // The new one changes most, and the others by the same, so their names decide. One of these
    // 11 has no place.
    names.sort_unstable();
    let old = names[..9]
        .iter()
        .map(|name| format!("{name}: 10.0% with the accepted rules, 0% with the submission"));
    let new = "sub_add: 0% with the accepted rules, 100.0% with the submission".to_owned();
    assert_eq!(shown, Vec::from_iter([new].into_iter().chain(old)));
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], false);
    // The table is no new answer, and is not measured again.
    assert_eq!(changed_shares(&run, 1).as_ref(), Some(&shown));
    assert_eq!(compiled(&test), [4; 3]);

    // The programs with the accepted rules are still there for the shares in the background,
    // and those of the submission never replace them.
    work_until_nothing_is_left(&run);
    assert!(share_of(&run, names[0]).unwrap().starts_with("10.0%"));
    assert_eq!(share_of(&run, "sub_add"), None);
    assert_eq!(compiled(&test), [4; 3]);

    // The table is in the log, and not measured again after a restart.
    drop(run);
    let run = test.resume();
    run.lead_with(LEADING);
    // The result only counts after this program has proved the rules too.
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(changed_shares(&run, 1), Some(shown));
    assert_eq!(test.failures(), [""; 0]);
    assert_eq!(test.results().len(), 1);
}

/// The line says that it is another rule. A rule with the same share is not in the list.
#[test]
fn a_replaced_rule_has_one_line() {
    let test = test("same-name");
    let marks = |name| {
        [
            (0, name),
            (1, "add"),
            (2, "add"),
            (3, "add"),
            (4, "add"),
            (5, "add"),
        ]
    };
    let old = marked(RUNS, OTHERS, 0, &marks("shl_constant")[..]);
    test.stand_in.write("marked/program", old);
    let mut with = marks("shl_constant").to_vec();
    with.extend([(6, "add"), (7, "shl_constant")]);
    test.stand_in
        .write("marked/with/sub_add", marked(RUNS + 2, OTHERS, 0, &with));
    let run = start(&test);
    let old = id(&run, "a", "shl_constant");
    let same_name = ADD_SUB.replace("add_sub", "shl_constant");
    submit_and_measure(&run, 1, &format!("{same_name}\n\n{SUB_ADD}"), json!([old]));
    let line = "shl_constant: 10.0% with the accepted rules, 16.7% with the submission, \
                which replaces this rule";
    assert_eq!(changed_shares(&run, 1).unwrap(), [line]);
    assert_eq!(test.failures(), [""; 0]);
}

/// Otherwise a missing table would look like an error.
#[test]
fn the_answer_says_that_no_share_changed() {
    let test = test("no-change");
    let run = start(&test);
    // No instruction has a mark, so the share of each rule is 0 on both sides.
    submit_and_measure(&run, 1, SUB_ADD, json!([]));
    assert_eq!(changed_shares(&run, 1).unwrap(), [""; 0]);
    let note = &show(&run, "a", 1)["measured"]["changed_shares"];
    let expected = "The submission makes the programs slower, but no rule's share of the \
                    benchmark's cycles at -O2 changed by 0.1 percentage points or more. Rules of \
                    the kinds `rewrite` and `combine` write no instruction, so this does not \
                    show what they do";
    assert_eq!(note, &json!({ "note": expected }));
    assert_eq!(test.failures(), [""; 0]);
}

/// Then the answer is as it was without the table, and nobody measures marks.
#[test]
fn only_a_slower_submission_shows_changed_shares() {
    let test = test("not-slower");
    let run = start(&test);
    // Those of the accepted rules, in the background.
    work_until_nothing_is_left(&run);
    assert_eq!(compiled(&test), [2; 3]);
    submit_and_measure(&run, 1, ADD_SUB, json!([]));
    assert_eq!(changed_shares(&run, 1), None);
    // The cycles stay the same.
    let larger = program(RUNS, OTHERS + 5, 0);
    test.stand_in.write("with/double", larger);
    submit_and_measure(&run, 2, DOUBLE, json!([]));
    assert_eq!(changed_shares(&run, 2), None);
    // Two programs are slower, and the third one never ends in time.
    test.stand_in
        .write("with/sub_add-2-O2", program(1010, 0, 0));
    submit_and_measure(&run, 3, SUB_ADD, json!([]));
    assert_eq!(changed_shares(&run, 3), None);
    test.stand_in.remove("with/sub_add-2-O2");
    assert_eq!(compiled(&test), [2; 3]);
    assert_eq!(test.failures(), [""; 0]);
}

/// The agent gets its result at once, and only the log says why the table is missing.
#[test]
fn a_failure_of_the_marked_programs_leaves_the_result() {
    for (name, expected) in [("tool", "second"), ("marks", "`nobody`")] {
        let test = test(&format!("changed-{name}"));
        let run = start(&test);
        match name {
            "tool" => test.stand_in.write("killed-shares-1-O2", ""),
            _ => {
                let wrong = marked(RUNS + 2, OTHERS, 0, &[(0, "nobody")]);
                test.stand_in.write("marked/with/sub_add", wrong);
            }
        }
        submit_and_measure(&run, 1, SUB_ADD, json!([]));
        assert_eq!(changed_shares(&run, 1), None, "{name}");
        // The background fails for a reason of its own, and says so with another text.
        let start = "the changed shares of the rules are not known: ";
        let failures = test.failures().into_iter();
        let failures: Vec<_> = failures.filter(|why| why.starts_with(start)).collect();
        let [failure] = &failures[..] else {
            panic!("{name}: {failures:?}");
        };
        assert!(failure.contains(expected), "{failure}");
        for agent in ["a", "o"] {
            let arguments = match agent {
                "a" => ("work_list", json!({ "submission": 1 })),
                _ => ("overview", json!({ "agent": "a", "submission": 1 })),
            };
            let answer = call(&run, agent, arguments.0, arguments.1).unwrap();
            assert!(!answer.to_string().contains("changed shares"), "{answer}");
        }
        assert_eq!(test.results().len(), 1, "{name}");
    }
}

/// The shares in the background and the submission need the same accepted rules. One after the
/// other measures them. If this fails, they overlapped. It could only miss that, on a computer
/// where the submission needs more than 2 seconds to get to its shares.
#[test]
fn the_background_gives_way_to_a_slower_submission() {
    let test = test("changed-both");
    let marks = [(0, "sub_add"), (1, "add")];
    test.stand_in
        .write("marked/with/sub_add", marked(RUNS + 2, OTHERS, 0, &marks));
    let run = start(&test);
    let results = || fs::read_to_string(log(&test.folder).with_file_name("measured.txt")).ok();
    let before = results();
    test.stand_in.write("hold-shares", "");
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        for _ in 0..2 {
            scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        }
        wait_for("the shares", || compiled(&test) == [1; 3]);
        during_a_measurement(&test, || submit(&run, "a", SUB_ADD, json!([])).unwrap());
        // The results of the submission are new in the file.
        wait_for("the normal measurement", || results() != before);
        // Only its shares are missing now, and the other measurement still holds all three
        // programs.
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && compiled(&test) == [1; 3] {
            thread::sleep(Duration::from_millis(20));
        }
        let now = (compiled(&test), show(&run, "a", 1)["state"].clone());
        // First, because a failure would wait for the programs.
        test.stand_in.remove("hold-shares");
        assert_eq!(now, ([1; 3], json!("being_measured")));
        wait_for("the result", || show(&run, "a", 1)["state"] == "measured");
    });
    let lines = [
        "add: 0% with the accepted rules, 8.3% with the submission",
        "sub_add: 0% with the accepted rules, 8.3% with the submission",
    ];
    assert_eq!(changed_shares(&run, 1).unwrap(), lines);
    assert_eq!(test.failures(), [""; 0]);
}

/// As for the normal measurement: the run waits for it, and the result is complete.
#[test]
fn a_stop_does_not_cut_the_changed_shares() {
    let test = test("changed-stop");
    let marks = [(0, "sub_add")];
    test.stand_in
        .write("marked/with/sub_add", marked(RUNS + 2, OTHERS, 0, &marks));
    let run = start(&test);
    submit(&run, "a", SUB_ADD, json!([])).unwrap();
    test.stand_in.write("hold-shares", "");
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        // The submission comes first, so these are its shares.
        wait_for("the shares", || {
            test.stand_in.place.join("sharing").exists()
        });
        assert_eq!(test.results().len(), 0);
        stop.store(true, Ordering::Relaxed);
        test.stand_in.remove("hold-shares");
    });
    let line = "sub_add: 0% with the accepted rules, 8.3% with the submission";
    assert_eq!(changed_shares(&run, 1).unwrap(), [line]);
    assert_eq!(test.failures(), [""; 0]);
}

/// A `combine` rule writes no instruction. The agent of the final report sees the shares only
/// in the list of rules.
#[test]
fn each_kind_of_rule_and_each_role_has_its_answer() {
    let test = test("roles");
    let same = program(RUNS - 5, OTHERS + 5, 0);
    test.stand_in.write("with/cancel", same);
    let run = start(&test);
    let cancel = "combine cancel\n  (add (sub $a $b) $b)\n  $a";
    submit(&run, "a", cancel, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    work_until_nothing_is_left(&run);
    let share = share_of(&run, "cancel").unwrap();
    assert!(share.starts_with("not known. It changes"), "{share}");
    let share = share_of(&run, "sext8").unwrap();
    assert!(share.starts_with("wrote no instruction"), "{share}");
    // Those without a number come last.
    let lines = lines_of(&shares(&run));
    let has_number = |line: &String| line.contains("% of the cycles");
    let count = lines.iter().filter(|line| has_number(line)).count();
    assert!(count < lines.len() && lines[..count].iter().all(has_number));

    call(&run, "o", "end_run", json!({ "note": "n" })).unwrap();
    run.begin_report("r").unwrap();
    let listed = ask(&run, "r", "list_rules", json!({})).unwrap();
    assert!(listed["rules"][0]["share"].is_string(), "{listed}");
    let error = ask(&run, "r", "time_shares", json!({})).unwrap_err();
    let (_, offered) = error.split_once("expected one of").unwrap();
    assert!(!offered.contains("time_shares"), "{error}");
    let arguments = json!({ "pattern": "(add _ _)" });
    let error = ask(&run, "r", PATTERN, arguments).unwrap_err();
    let (_, offered) = error.split_once("expected one of").unwrap();
    assert!(!offered.contains(PATTERN), "{error}");
}

/// The agent of the final report does not have `time_shares`, so its list must not name it.
#[test]
fn the_final_report_hears_of_no_missing_tool() {
    let test = test("reporter");
    let run = start(&test);
    work_until_nothing_is_left(&run);
    let note = |run: &Optimization, agent: &str, arguments: Value| {
        let listed = ask(run, agent, "list_rules", arguments);
        let note = listed.unwrap()["note"].clone();
        note.as_str().unwrap().to_owned()
    };
    let heard = note(&run, "a", json!({ "others": true }));
    assert!(heard.contains("time_shares"));
    call(&run, "o", "end_run", json!({ "note": "n" })).unwrap();
    run.begin_report("r").unwrap();
    let tool = ". `time_shares` shows all rules, starting with the largest share";
    assert_eq!(note(&run, "r", json!({})), heard.replace(tool, ""));
    assert!(!note(&run, "r", json!({})).contains("time_shares"));
    assert!(heard.starts_with("Measured with the rules that are accepted now. "));
    assert!(heard.contains(". `uses` counts the places"), "{heard}");
}

/// The name in the note leads to the next part. The parts together are the whole list.
#[test]
fn a_long_list_has_several_parts() {
    let test = test("parts");
    let all = marked(RUNS, OTHERS, 0, &[(0, "xor"), (1, "sub"), (2, "sub")]);
    test.stand_in.write("marked/program", all);
    let run = start(&test);
    work_until_nothing_is_left(&run);
    let whole = shares(&run);
    assert_eq!(whole["left_out"], 0);
    drop(run);

    let mut settings = settings();
    settings.listed_characters = 300;
    let model = model("toymin");
    let both = (settings, test.options.clone());
    let run = base::try_resume_with(model, &test.folder, (RUN, NAME), both).unwrap();
    work_until_nothing_is_left(&run);
    let (mut seen, mut arguments) = (vec![], json!({}));
    let mut parts = 0;
    loop {
        let part = ask(&run, "a", "time_shares", arguments).unwrap();
        assert!(part["rules"].to_string().len() <= 310, "{part}");
        // Each part says what belongs to no rule.
        assert_eq!(part["others"], whole["others"]);
        seen.extend(lines_of(&part));
        parts += 1;
        assert_eq!(seen.len() as u64 + part["left_out"].as_u64().unwrap(), {
            lines_of(&whole).len() as u64
        });
        let Some(note) = part["note"].as_str() else {
            break;
        };
        let name = note.split('`').nth(1).unwrap();
        arguments = json!({ "after": name });
    }
    assert!(parts > 2);
    assert_eq!(seen, lines_of(&whole));
    let error = ask(&run, "a", "time_shares", json!({ "after": "nobody" })).unwrap_err();
    assert!(error.contains("nobody"), "{error}");
}

/// The stand-in has compiled a program for the shares. `sharing` is only there while it is held.
fn has_measured(test: &Test) -> bool {
    test.stand_in.place.join("shared").exists()
}

/// Nobody can switch it on or off later, and another optimization of the run chooses for itself.
#[test]
fn the_start_decides_for_the_whole_optimization() {
    let mut test = test("start");
    drop(start(&test));
    assert!(!has_measured(&test));
    test.options.shows_shares = false;
    let run = test.resume();
    assert!(run.shows_shares());
    work_until_nothing_is_left(&run);
    assert!(are_known(&run) && has_measured(&test));
    test.stand_in.remove("shared");

    // While the first one is open, and from its rules after it has stopped.
    let names = (RUN, "other");
    let other = try_start(model("toymin"), &test.folder, names, test.options.clone()).unwrap();
    assert!(run.shows_shares() && !other.shows_shares());
    drop((run, other));
    let after = super::from::try_after(&test, NAME, "after").unwrap();
    assert!(!after.shows_shares());
    drop(after);
    test.options.shows_shares = true;
    let after = super::from::try_after(&test, "after", "again").unwrap();
    assert!(after.shows_shares());
    drop(after);

    let resume = |name: &str| {
        let options = test.options.clone();
        try_resume(model("toymin"), &test.folder, (RUN, name), options)
    };
    assert!(resume(NAME).unwrap().shows_shares());
    let error = resume("other").map(drop).unwrap_err();
    assert!(error.contains("other started without --with-shares"));
    // A log from before the option.
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let field = "\"shows_shares\":true,";
    assert!(text.contains(field));
    fs::write(log(&test.folder), text.replace(field, "")).unwrap();
    let error = resume(NAME).map(drop).unwrap_err();
    assert!(error.contains("started without --with-shares"), "{error}");
    test.options.shows_shares = false;
    let run = test.resume();
    assert!(!run.shows_shares());
    work_until_nothing_is_left(&run);
    assert!(!has_measured(&test));
    ask(&run, "a", "time_shares", json!({})).unwrap_err();
}

/// Without the setting, nobody hears of it, and nothing is measured.
#[test]
fn nobody_hears_of_it_if_it_is_switched_off() {
    let mut test = test("off");
    test.options.shows_shares = false;
    let run = start(&test);
    assert!(!run.work().unwrap());
    for agent in ["a", "o"] {
        let other = ask(&run, agent, "nonsense", json!({})).unwrap_err();
        for tool in ["time_shares", PATTERN] {
            let unknown = ask(&run, agent, tool, json!({})).unwrap_err();
            assert_eq!(unknown, other.replace("nonsense", tool));
            assert!(!other.contains(tool), "{other}");
        }
        let listed = ask(&run, agent, "list_rules", json!({})).unwrap();
        for word in ["share", "\"uses\"", "`uses`"] {
            assert!(!listed.to_string().contains(word), "{listed}");
        }
    }
    assert!(!has_measured(&test));
}

/// Q665: the table comes without the option too, but nothing else of the shares.
#[test]
fn a_slower_submission_shows_its_table_without_the_option() {
    let mut test = test("table-alone");
    test.options.shows_shares = false;
    let marks = [(0, "sub_add")];
    test.stand_in
        .write("marked/with/sub_add", marked(RUNS + 2, OTHERS, 0, &marks));
    let run = start(&test);
    work_until_nothing_is_left(&run);
    assert!(!has_measured(&test));
    submit_and_measure(&run, 1, SUB_ADD, json!([]));
    let line = "sub_add: 0% with the accepted rules, 8.3% with the submission";
    assert_eq!(changed_shares(&run, 1).unwrap(), [line]);
    let once = compiled(&test);
    work_until_nothing_is_left(&run);
    assert_eq!(compiled(&test), once);
    for agent in ["a", "o"] {
        let error = ask(&run, agent, "time_shares", json!({})).unwrap_err();
        assert!(!error.contains("share of"), "{error}");
        let listed = ask(&run, agent, "list_rules", json!({})).unwrap();
        assert!(!listed.to_string().contains("share"), "{listed}");
    }
    drop(run);
    let run = test.resume();
    run.lead_with(LEADING);
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(changed_shares(&run, 1).unwrap(), [line]);
    assert_eq!(test.failures(), [""; 0]);
}
