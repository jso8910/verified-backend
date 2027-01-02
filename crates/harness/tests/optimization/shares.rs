//! Which share of the cycles belongs to each rule, with the stand-in for LLVM of
//! `common/measured.rs`. `marked/` has the same programs with marks.
use super::{
    accepting::accept,
    leading::LEADING,
    measuring::{
        BRANCH, OTHERS, RUNS, Stop, Test, both, during_a_measurement, expected, finish, marked,
        program, wait_for,
    },
    *,
};

/// What no agent may read. The rules and our texts have none of these words.
const NAMES: [&str; 6] = ["first", "second", "third", "fourth", "program.c", "group/"];

const UNKNOWN: &str = "It is not known yet which share";
const FAILED: &str = "There are no shares now";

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
    answer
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

/// What both tools say about this rule, which must be the same.
fn share_of(run: &Optimization, rule: &str) -> Option<String> {
    let start = format!("{rule}: ");
    let lines = lines_of(&shares(run));
    let line = lines.iter().find_map(|line| line.strip_prefix(&start));
    let listed = ask(run, "a", "list_rules", json!({ "others": true })).unwrap();
    let mut rules = listed["rules"].as_array().unwrap().iter();
    let found = rules.find(|listed| listed["id"]["name"] == rule);
    assert_eq!(found.and_then(|found| found["share"].as_str()), line);
    line.map(str::to_owned)
}

/// There is not a single number, in neither tool.
fn has_no_numbers(run: &Optimization, why: &str) {
    let answer = shares(run);
    let measured = answer["measured"].as_str().unwrap();
    assert!(measured.starts_with(why), "{answer}");
    assert_eq!(answer, json!({ "measured": measured, "left_out": 0 }));
    let listed = ask(run, "a", "list_rules", json!({ "others": true })).unwrap();
    assert!(!listed.to_string().contains("\"share\""), "{listed}");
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

/// A rule with the name of an old one, and one that is gone.
#[test]
fn an_old_share_is_never_that_of_a_new_rule() {
    let test = test("old");
    let first = marked(RUNS, OTHERS, 0, &[(0, "shl_constant"), (1, "add")]);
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
    }
    assert_eq!(share_of(&run, "add").unwrap(), tenth);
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
    let files = fs::read_to_string(test.stand_in.place.join("shared")).unwrap();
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
    let wrong = marked(RUNS - 5, OTHERS + 5, 0, &[(0, "nobody")]);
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
}

/// The agent of the final report does not have `time_shares`, so its list must not name it.
#[test]
fn the_final_report_hears_of_no_missing_tool() {
    let test = test("reporter");
    let run = start(&test);
    work_until_nothing_is_left(&run);
    let note = |run: &Optimization, agent: &str| {
        let listed = ask(run, agent, "list_rules", json!({ "others": true }));
        let note = listed.unwrap()["note"].clone();
        note.as_str().unwrap().to_owned()
    };
    assert!(note(&run, "a").contains("time_shares"));
    call(&run, "o", "end_run", json!({ "note": "n" })).unwrap();
    run.begin_report("r").unwrap();
    let age = "Measured with the rules that are accepted now";
    let listed = ask(&run, "r", "list_rules", json!({})).unwrap();
    assert_eq!(listed["note"], age);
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
        let unknown = ask(&run, agent, "time_shares", json!({})).unwrap_err();
        let other = ask(&run, agent, "nonsense", json!({})).unwrap_err();
        assert_eq!(unknown, other.replace("nonsense", "time_shares"));
        assert!(!other.contains("time_shares"), "{other}");
        let listed = ask(&run, agent, "list_rules", json!({})).unwrap();
        assert!(!listed.to_string().contains("share"), "{listed}");
    }
    assert!(!has_measured(&test));
}
