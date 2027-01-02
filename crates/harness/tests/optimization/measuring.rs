//! Submissions are measured with a stand-in for LLVM, as `common/measured.rs` says.
use std::{sync::mpsc, time::Instant};

use emit::trial::described_file;
use harness::log::{ComparedRules, Measurement, ProgramProblem, ProgramResult};
use isa_spec::cost::CostTable;
use toy_isas::toymin;

use super::{
    accepting::{accept_and_work, together},
    *,
};

#[path = "../common/measured.rs"]
mod measured;
pub use measured::compiler::machine_number;
use measured::compiler::{PROGRAM, StandIn};
pub use measured::{OTHERS, RUNS, marked, program};

/// Proved, and it needs an instruction that LLVM has to know first.
pub const BRANCH: &str = "select branch_same\n  (branch (eq (add $a $c) (add $b $c)) @l)\n  \
                      MOV rd=$t ra=$a\n  BEQ ra=$t rb=$b target=@l";
pub const SMALLER: &str =
    "select smaller\n  (xor (add $a 5) (add $a 5))\n  XOR rd=$dst ra=$a rb=$a";

pub struct Test {
    model: Target,
    pub folder: PathBuf,
    pub stand_in: StandIn,
    pub options: Options,
}

impl Test {
    /// Without areas, so that every rule is in scope.
    pub fn new(name: &str) -> Self {
        Self::at(small_base(&format!("measuring-{name}")))
    }

    /// The same with all rules, for a test of starting with them.
    pub fn with_all_rules(name: &str) -> Self {
        Self::at(base(&format!("measuring-{name}")))
    }

    fn at(folder: PathBuf) -> Self {
        let model = model("toymin");
        let (stand_in, measuring) = measured::measuring(model, &folder);
        let options = Options {
            has_areas: false,
            measuring: Some(measuring),
            ..options()
        };
        Self {
            model,
            folder,
            stand_in,
            options,
        }
    }

    pub fn try_start(&self) -> Result<Optimization<'static>, String> {
        try_start(self.model, &self.folder, (RUN, NAME), self.options.clone())
    }

    /// With the agents `a` and `b`, which have a note `idea`.
    pub fn start(&self) -> Optimization<'static> {
        let run = self.try_start().unwrap();
        for agent in ["a", "b"] {
            run.begin(agent, Some("all")).unwrap();
            note(&run, agent, "idea", "text");
        }
        run
    }

    pub fn resume(&self) -> Optimization<'static> {
        resume(self.model, &self.folder, self.options.clone()).unwrap()
    }

    /// The results in the log, each with the line of its submission.
    pub fn results(&self) -> Vec<(u64, Measurement)> {
        let results = happened(&self.folder).into_iter();
        let results = results.filter_map(|happened| match happened {
            OptimizationEvent::Measured { submission, result } => Some((submission, result)),
            _ => None,
        });
        results.collect()
    }

    pub fn compared(&self) -> Vec<ComparedRules> {
        let results = self.results().into_iter();
        let results = results.map(|(_, result)| match result {
            Measurement::Compared(compared) => *compared,
            other => panic!("{other:?}"),
        });
        results.collect()
    }

    pub fn failures(&self) -> Vec<String> {
        let lines = lines(&self.folder).into_iter();
        let failures = lines.filter_map(|line| match line.event {
            Event::CompilerFailed { why, .. } => Some(why),
            _ => None,
        });
        failures.collect()
    }
}

pub fn wait_for(what: &str, is_done: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < LIMIT, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Does this while a measurement waits because of `hold-measured` or `hold-shares`. If the
/// state is locked, the measurement goes on after 10 seconds, so that the test fails instead
/// of hanging.
pub fn during_a_measurement<T: Send>(test: &Test, what: impl FnOnce() -> T + Send) -> T {
    let (send, done) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || send.send(what()));
        let done = done.recv_timeout(Duration::from_secs(10));
        if done.is_err() {
            // Only one of them can be there, and the reason below must not get lost.
            for hold in ["hold-measured", "hold-shares"] {
                let _ = fs::remove_file(test.stand_in.place.join(hold));
            }
        }
        done.expect("the state is locked during a measurement")
    })
}

/// Lets the workers of a test end, also if the test fails.
pub struct Stop<'a>(pub &'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Works until nothing is left, also after a build of LLVM.
pub fn finish(run: &Optimization, agent: &str, submission: u64) -> Value {
    let is_end = || {
        while run.work().unwrap() {}
        let state = show(run, agent, submission)["state"].clone();
        ["measured", "not_measured", "refused"].contains(&state.as_str().unwrap())
    };
    wait_for("a result", is_end);
    show(run, agent, submission)
}

pub fn numbers(result: &ProgramResult) -> (u64, u64) {
    match result {
        ProgramResult::Numbers { cycles, bytes, .. } => (*cycles, *bytes),
        other => panic!("{other:?}"),
    }
}

/// The cycles and bytes of every program and level, which are all the same here.
pub fn both(compared: &ComparedRules) -> [(u64, u64); 2] {
    let levels = compared.programs.iter().flat_map(|program| &program.levels);
    let all: BTreeSet<_> = levels.map(|sides| sides.each_ref().map(numbers)).collect();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}

/// The programs of a set of rules, as [`program`] makes them. All instructions have 4 bytes.
pub fn expected(runs: usize, others: usize) -> (u64, u64) {
    ((runs + 3) as u64, 4 * (runs + 3 + others) as u64)
}

pub const OLD: (usize, usize) = (RUNS, OTHERS);

#[test]
fn a_result_has_every_program() {
    let test = Test::new("results");
    let run = test.start();
    let Event::Optimizes(first) = &lines(&test.folder)[0].event else {
        panic!("no first line");
    };
    let programs = ["first group/first", "second group/second", "third"];
    assert_eq!(first.programs.as_ref().unwrap(), &programs);
    let start = first.numbers.iter();
    let start: Vec<_> = start.map(|levels| levels.each_ref().map(numbers)).collect();
    assert_eq!(start, [[expected(OLD.0, OLD.1); 2]; 3]);
    // Only the costs are left, because the programs are measured.
    let [costs] = &first.not_checked[..] else {
        panic!("{:?}", first.not_checked);
    };
    assert!(costs.starts_with("the costs of `rewrite` rules"), "{costs}");

    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert!(run.work().unwrap());
    assert_eq!(show(&run, "a", 1)["state"], "waits_for_measurement");
    assert!(news(&run, "a").is_empty());
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");

    let measured = &shown["measured"];
    let (old, new) = (expected(OLD.0, OLD.1), expected(RUNS - 5, OTHERS + 5));
    assert_eq!(new.1, old.1);
    let ratio = ((new.0 as f64 / old.0 as f64) * 1e6).round() / 1e6;
    assert_eq!(
        measured["totals"][2],
        json!({
            "of": "all groups", "cycles_at_O2": ratio, "bytes_at_Os": 1.0,
            "cycles_at_Os": ratio, "bytes_at_O2": 1.0,
        })
    );
    assert_eq!(measured["totals"].as_array().unwrap().len(), 3);
    assert_eq!(measured["groups"][1]["of"], "second group");
    assert_eq!(
        measured["programs"][2],
        json!({
            "program": "third", "cycles_at_O2": [old.0, new.0], "bytes_at_Os": [old.1, new.1],
            "cycles_at_Os": [old.0, new.0], "bytes_at_O2": [old.1, new.1],
        })
    );
    assert_eq!(measured["programs"][0]["group"], "first group");
    let changed = json!({ "changed": 3, "of": 3, "in_groups": 2 });
    assert_eq!(measured["changed_files_at_O2"], changed);
    assert_eq!(measured["notes"], json!([]));

    let [compared] = &test.compared()[..] else {
        panic!("one result");
    };
    assert_eq!(compared.version, 0);
    assert_eq!(both(compared), [old, new]);
    // Nothing in the file of the results has a name.
    let results = fs::read_to_string(log(&test.folder).with_file_name("measured.txt")).unwrap();
    assert!(results.lines().count() > 2, "{results}");
    for name in ["first", "second", "third", "program", "add_sub"] {
        assert!(!results.contains(name), "{results}");
    }
    assert_eq!(test.failures(), [""; 0]);
}

/// Several wait at the same time, from two agents. Each one is measured alone, and against the
/// accepted rules.
#[test]
fn no_submission_is_measured_with_another_one() {
    let test = Test::new("alone");
    let run = test.start();
    // It changes no program.
    let or = OR_SAME.replace("or_or", "unused");
    for (agent, rule) in [
        ("a", ADD_SUB),
        ("a", SUB_ADD),
        ("b", DOUBLE),
        ("b", SMALLER),
    ] {
        submit(&run, agent, rule, json!([])).unwrap();
    }
    let error = submit(&run, "a", &or, json!([])).unwrap_err();
    assert!(error.contains("proved or measured"), "{error}");
    // All of them are proved before the first one is measured.
    test.stand_in.write("hold-measured", "");
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let _stop = Stop(&stop);
        for _ in 0..2 {
            scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        }
        let count = |wanted: &str| {
            let all = ["a", "b"].map(|agent| [1, 2].map(|number| show(&run, agent, number)));
            let all = all.concat().into_iter();
            all.filter(|shown| shown["state"] == wanted).count()
        };
        wait_for("the proofs", || {
            during_a_measurement(&test, || {
                count("being_measured") == 1 && count("waits_for_measurement") == 3
            })
        });
        test.stand_in.remove("hold-measured");
        wait_for("the results", || count("measured") == 4);
    });
    let old = expected(OLD.0, OLD.1);
    let compared = test.compared();
    let all: BTreeSet<_> = compared.iter().map(both).collect();
    let new = [
        expected(RUNS - 5, OTHERS + 5),
        expected(RUNS + 2, OTHERS),
        expected(RUNS - 1, OTHERS + 1),
        expected(RUNS, 0),
    ];
    assert_eq!(all, BTreeSet::from(new.map(|new| [old, new])));
    // Slower, and only smaller.
    let slower = &show(&run, "a", 2)["measured"]["totals"][2];
    assert!(slower["cycles_at_O2"].as_f64().unwrap() > 1.0, "{slower}");
    assert!(slower["bytes_at_Os"].as_f64().unwrap() > 1.0, "{slower}");
    let smaller = &show(&run, "b", 2)["measured"]["totals"][2];
    assert_eq!(smaller["cycles_at_O2"], 1.0, "{smaller}");
    assert!(smaller["bytes_at_Os"].as_f64().unwrap() < 1.0, "{smaller}");

    submit(&run, "a", &or, json!([])).unwrap();
    let measured = &finish(&run, "a", 3)["measured"];
    assert_eq!(measured["changed_files_at_Os"]["changed"], 0);
    let note = measured["notes"][0].as_str().unwrap();
    assert!(note.contains("No compiled program changed"), "{note}");
    // The accepted rules were compiled and run once, before the start.
    let compared = test.compared();
    assert!(compared.iter().all(|one| one.milliseconds.accepted == 0));
    // Several threads can run the same new file at once, so only the last one is exact.
    assert_eq!(compared.last().unwrap().ran, 0);
}

#[test]
fn a_failure_is_never_left_out() {
    let test = Test::new("failures");
    let wrong = program(RUNS, OTHERS, 3);
    test.stand_in.write("with/or_or-1-O2", wrong);
    // More than the limit of 1000 steps. The code must end before the data of [`Elf`].
    let long = program(1010, 0, 0);
    test.stand_in.write("with/or_or-2-Os", long);
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured");
    let measured = &shown["measured"];
    let failed = measured["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 2, "{failed:?}");
    let start = "second at -O2, with this submission: it gave a wrong result";
    assert!(failed[0].as_str().unwrap().starts_with(start), "{failed:?}");
    let too_long = "third at -Os, with this submission: it was stopped because it ran too long";
    assert_eq!(failed[1], too_long);
    // No total at any level, and the other numbers are still there.
    assert_eq!(measured["totals"], json!([]));
    // A failed program always has its numbers, and the unchanged one only its name (Q528).
    let programs = &measured["programs"];
    assert_eq!(programs.as_array().unwrap().len(), 2, "{programs}");
    assert_eq!(programs[0]["program"], "second");
    assert_eq!(programs[0]["cycles_at_O2"][1], Value::Null);
    assert!(programs[0]["cycles_at_Os"][1].is_number());
    assert_eq!(programs[1]["program"], "third");
    let unchanged = json!({ "first group": ["first"] });
    assert_eq!(measured["unchanged_programs"], unchanged);
    assert_eq!(
        test.compared()[0].wrong_results(),
        ["second at -O2 with the submission"]
    );
    // Unlike after `compile`, the run goes on.
    assert_eq!(run.wrong_program(), None);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    let shown = finish(&run, "a", 2);
    let measured = &shown["measured"];
    assert_eq!(measured["failed"], json!([]));
    assert_eq!(measured["programs"].as_array().unwrap().len(), 3);
    assert_eq!(measured["unchanged_programs"], Value::Null);
}

/// One changed number of the four is enough.
#[test]
fn a_program_with_other_cycles_has_changed() {
    let test = Test::new("one-number");
    let slower = program(RUNS + 1, OTHERS - 1, 0);
    test.stand_in.write("with/or_or-2-Os", slower);
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    let shown = finish(&run, "a", 1);
    let measured = &shown["measured"];
    let programs = measured["programs"].as_array().unwrap();
    assert_eq!(programs.len(), 1, "{measured}");
    assert_eq!(programs[0]["program"], "third");
    let cycles =
        [(RUNS, OTHERS), (RUNS + 1, OTHERS - 1)].map(|(runs, others)| expected(runs, others).0);
    assert_eq!(programs[0]["cycles_at_Os"], json!(cycles));
    assert_eq!(programs[0]["bytes_at_Os"][0], programs[0]["bytes_at_Os"][1]);
}

#[test]
fn unchanged_programs_have_only_names() {
    let test = Test::new("unchanged");
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured");
    let measured = &shown["measured"];
    assert_eq!(measured["programs"], json!([]));
    let unchanged = json!({
        "first group": ["first"], "second group": ["second"], "without a group": ["third"],
    });
    assert_eq!(measured["unchanged_programs"], unchanged);
    // The log still has all numbers.
    assert_eq!(test.compared()[0].programs.len(), 3);
}

#[test]
fn does_not_start_if_a_program_fails() {
    let test = Test::new("no-start");
    let right = fs::read(test.stand_in.place.join("program")).unwrap();
    test.stand_in.write("program", program(RUNS, OTHERS, 1));
    let error = test.try_start().err().unwrap();
    assert!(error.contains("all programs pass"), "{error}");
    for name in ["first at -O2", "second at -Os", "third at -Os"] {
        assert!(error.contains(name), "{error}");
    }
    assert!(lines(&test.folder).is_empty());

    // A program that somebody stopped says nothing about the rules, and is no result.
    test.stand_in.write("program", right);
    test.stand_in.write("killed", "");
    let error = test.try_start().err().unwrap();
    assert!(error.contains("a measurement was stopped"), "{error}");
    test.stand_in.remove("killed");
    test.stand_in.write("no-build", "no space");
    fs::remove_dir_all(&test.options.measuring.as_ref().unwrap().compiler.build).unwrap();
    let error = test.try_start().err().unwrap();
    assert!(
        error.contains("no compiler for the measurements"),
        "{error}"
    );
    test.stand_in.remove("no-build");
    // Nothing is left of all that.
    drop(test.start());

    let without = Options {
        measuring: None,
        ..test.options.clone()
    };
    let error = resume(test.model, &test.folder, without).err().unwrap();
    assert!(error.contains("this cannot change"), "{error}");
    let mut fewer = test.options.clone();
    fewer.measuring.as_mut().unwrap().list.others.clear();
    let error = resume(test.model, &test.folder, fewer).err().unwrap();
    assert!(error.contains("this cannot change"), "{error}");
    test.resume();
}

/// Both sides then come from the new build.
#[test]
fn a_new_instruction_needs_another_build() {
    let test = Test::new("builds");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    finish(&run, "a", 1);
    assert_eq!(test.stand_in.builds().len(), 1);
    submit(&run, "a", BRANCH, json!([])).unwrap();
    test.stand_in.write("hold", "");
    wait_for("the build", || {
        while run.work().unwrap() {}
        test.stand_in.builds().len() == 2
    });
    // The others go on in the meantime.
    assert_eq!(show(&run, "a", 2)["state"], "waits_for_measurement");
    submit(&run, "b", DOUBLE, json!([])).unwrap();
    wait_for("the proof", || {
        run.work().unwrap();
        show(&run, "b", 1)["state"] == "waits_for_measurement"
    });
    test.stand_in.remove("hold");
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    assert_eq!(finish(&run, "b", 1)["state"], "measured");
    // The build with the instruction of the second submission is enough for the third one.
    assert_eq!(test.stand_in.builds().len(), 2);

    let compared = test.compared();
    let new = [
        expected(RUNS - 5, OTHERS + 5),
        expected(RUNS - 3, OTHERS),
        expected(RUNS - 1, OTHERS + 1),
    ];
    assert_eq!(
        compared.iter().map(both).collect::<Vec<_>>(),
        new.map(|new| [expected(OLD.0, OLD.1), new])
    );
    // What was measured with the first build does not count for the second one, and what was
    // measured with that one does.
    let again = compared.iter().map(|one| one.milliseconds.accepted > 0);
    assert_eq!(again.collect::<Vec<_>>(), [false, true, false]);
}

/// The author hears it, and the next submission has the old compiler again.
#[test]
fn a_build_that_fails_is_not_the_end() {
    let test = Test::new("no-build");
    let run = test.start();
    submit(&run, "a", BRANCH, json!([])).unwrap();
    test.stand_in.write("no-build", "error in /a/secret/path");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "not_measured", "{shown}");
    let why = shown["not_measured"].as_str().unwrap();
    assert!(why.contains("could not be built"), "{why}");
    assert!(!shown.to_string().contains("secret"), "{shown}");
    let failures = test.failures();
    assert!(
        failures.len() == 1 && failures[0].contains("secret"),
        "{failures:?}"
    );

    test.stand_in.remove("no-build");
    submit(&run, "b", DOUBLE, json!([])).unwrap();
    assert_eq!(finish(&run, "b", 1)["state"], "measured");
    assert_eq!(test.failures().len(), 1);
}

/// A program that was stopped is no result, and the author does not see a wrong number.
#[test]
fn a_killed_compiler_gives_no_result() {
    let test = Test::new("killed-compiler");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("killed", "");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "not_measured", "{shown}");
    assert_eq!(shown.get("measured"), None);
    let why = shown["not_measured"].as_str().unwrap();
    assert!(why.contains("Your rules are not the reason"), "{why}");
    // The tool has tried it twice.
    let failures = test.failures();
    assert_eq!(failures.len(), 2, "{failures:?}");
    let is_killed = |why: &String| why.contains("signal: 9");
    assert!(failures.iter().all(is_killed), "{failures:?}");
    assert!(matches!(
        test.results()[..],
        [(_, Measurement::ToolFailed { .. })]
    ));
    test.stand_in.remove("killed");
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
}

/// Q422: a short problem costs the author nothing, and does not become a result.
#[test]
fn a_failed_measurement_comes_once_more() {
    let test = Test::new("once-more");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("killed", "");
    wait_for("the first failure", || {
        run.work().unwrap();
        !test.failures().is_empty()
    });
    assert_eq!(test.results().len(), 0);
    assert_eq!(show(&run, "a", 1)["state"], "waits_for_measurement");
    test.stand_in.remove("killed");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    assert_eq!((test.failures().len(), test.results().len()), (1, 1));
}

/// As for `compile`: only what the compiler clearly does not support is about the rules. A
/// crash or any other error is a problem of the tool.
#[test]
fn only_a_clear_error_is_about_the_rules() {
    const UNSUPPORTED: &str = "x.c:1:1: error: a division is not supported";
    let other = CLANG_AT_THE_LIMIT.replace("reached its limit of 1 steps", "has no more memory");
    assert_ne!(other, CLANG_AT_THE_LIMIT);
    let test = Test::new("clear-errors");
    let run = test.start();
    let cases = [
        // The crash counts, and not what Clang said before it.
        (&[("crashed", UNSUPPORTED)][..], Some("signal: 11")),
        // Clang ends in the same way for each internal error.
        (&[("internal-error", &other)], Some("no more memory")),
        (&[("errors", "x.c:1:1: error: no space")], Some("no space")),
        (&[("no-link", "undefined symbol: f")], Some("undefined")),
        (&[("errors", UNSUPPORTED)], None),
        (
            &[
                ("library-errors", UNSUPPORTED),
                ("no-link", "undefined symbol: f"),
            ],
            None,
        ),
    ];
    for (number, (files, tool)) in (1..).zip(cases) {
        let before = test.failures().len();
        submit(&run, "a", ADD_SUB, json!([])).unwrap();
        for (name, text) in files {
            test.stand_in.write(name, text);
        }
        let shown = finish(&run, "a", number);
        for (name, _) in files {
            test.stand_in.remove(name);
        }
        let failures = &test.failures()[before..];
        let (_, result) = test.results().pop().unwrap();
        let Some(reason) = tool else {
            assert_eq!(shown["state"], "measured", "{files:?}");
            assert_eq!(shown["measured"]["failed"].as_array().unwrap().len(), 6);
            assert_eq!(failures, [""; 0], "{files:?}");
            continue;
        };
        assert_eq!(shown["state"], "not_measured", "{files:?}");
        let why = shown["not_measured"].as_str().unwrap();
        assert!(why.contains("Your rules are not the reason"), "{why}");
        assert_eq!(shown.get("failed"), None);
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(
            failures.iter().all(|why| why.contains(reason)),
            "{failures:?}"
        );
        let Measurement::ToolFailed { failures } = result else {
            panic!("{result:?}");
        };
        let is_tool = |problem| problem == ProgramProblem::ToolFailed;
        assert!(failures.len() == 6 && failures.iter().all(|f| is_tool(f.problem)));
    }
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 7)["measured"]["failed"], json!([]));
}

#[test]
fn a_wrong_result_stays_if_another_program_is_stopped() {
    let test = Test::new("wrong-and-killed");
    let wrong = program(RUNS, OTHERS, 3);
    test.stand_in.write("with/or_or-1-O2", wrong);
    test.stand_in.write("with/or_or-0-Os", program(1010, 0, 0));
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    test.stand_in.write("killed-2-Os", "");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "not_measured", "{shown}");
    let failed = shown["failed"].as_array().unwrap();
    let start = "second at -O2, with this submission: it gave a wrong result";
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].as_str().unwrap().starts_with(start), "{failed:?}");
    let [(_, result)] = &test.results()[..] else {
        panic!("one result");
    };
    assert_eq!(
        result.wrong_results(),
        ["second at -O2 with the submission"]
    );
    let Measurement::ToolFailed { failures } = result else {
        panic!("{result:?}");
    };
    let failures = failures.iter().map(|f| (&*f.program, &*f.level, f.problem));
    assert!(failures.eq([
        ("first", "-Os", ProgramProblem::TooLong),
        ("second", "-O2", ProgramProblem::WrongResult),
        ("third", "-Os", ProgramProblem::ToolFailed),
    ]));
}

/// Q422, Q450: the tool does not try again after a wrong result, because it might not come again.
/// Without the wrong result, this submission would be accepted.
#[test]
fn a_wrong_result_that_would_not_come_again_counts() {
    let test = Test::new("wrong-once");
    test.stand_in
        .write("with/or_or", program(RUNS - 1, OTHERS, 0));
    test.stand_in
        .write("with/or_or-1-O2", program(RUNS, OTHERS, 3));
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    test.stand_in.write("killed-2-Os", "");
    wait_for("the first failure", || {
        run.work().unwrap();
        !test.failures().is_empty()
    });
    for name in ["with/or_or-1-O2", "killed-2-Os"] {
        test.stand_in.remove(name);
    }
    assert_eq!(finish(&run, "a", 1)["state"], "not_measured");
    let answer = accept_and_work(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::ProgramFailed]);
    assert_eq!((test.failures().len(), test.results().len()), (1, 1));

    // The same rules are good enough under a new number.
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    assert_eq!(accept_and_work(&run, "a", 2).unwrap()["is_accepted"], true);
}

/// The log says which functions compile only without the submission. The agent does not see it.
#[test]
fn broken_library_functions_are_in_the_log() {
    const ERROR: &str = "x.c:1:1: error: a division is not supported";
    let test = Test::new("broken-functions");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("library-errors", ERROR);
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["measured"]["failed"], json!([]), "{shown}");
    assert_eq!(shown["measured"]["notes"], json!([]));
    assert!(!shown.to_string().contains("division"), "{shown}");
    let compared = test.compared().remove(0);
    let broken = &compared.broken_functions;
    assert!(!broken.is_empty());
    assert!(broken.iter().all(|function| function.why.contains(ERROR)));
    let is_note = |note: &String| note.contains("library function");
    assert!(!compared.notes.iter().any(is_note), "{:?}", compared.notes);

    // Here they do not compile with the accepted rules either.
    let test = Test::new("missing-functions");
    test.stand_in.write("library-errors", ERROR);
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    finish(&run, "a", 1);
    let compared = test.compared().remove(0);
    assert_eq!(compared.broken_functions, []);
    let notes = compared.notes.iter().filter(|note| is_note(note));
    assert_eq!(notes.count(), broken.len());
}

/// An agent compiles during a measurement. That does not wait, and changes nothing for the
/// measurement.
#[test]
fn compile_works_during_a_measurement() {
    let test = Test::new("compile");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert!(run.work().unwrap());
    test.stand_in.write("hold-measured", "");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the measurement", || {
            test.stand_in.place.join("measuring").exists()
        });
        let state = during_a_measurement(&test, || show(&run, "a", 1)["state"].clone());
        assert_eq!(state, "being_measured");
        for _ in 0..2 {
            let compiled = call(&run, "b", "compile", json!({ "program": PROGRAM })).unwrap();
            // The compiler of the agents has only the accepted rules.
            let rules = compiled["rules"].as_array().unwrap();
            assert!(rules.len() > 5 && !rules.contains(&json!("add_sub")));
            assert_eq!(compiled["instructions"], RUNS + 3, "{compiled}");
        }
        test.stand_in.remove("hold-measured");
    });
    let old = expected(OLD.0, OLD.1);
    let new = expected(RUNS - 5, OTHERS + 5);
    assert_eq!(both(&test.compared()[0]), [old, new]);
    assert_eq!(test.failures(), [""; 0]);
}

/// The program is killed while it measures. After that, the submission is proved again and
/// measured from the beginning, and results that were ready stay.
#[test]
fn a_measurement_starts_again_after_a_crash() {
    let test = Test::new("crash");
    let run = test.start();
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    finish(&run, "a", 1);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert!(run.work().unwrap());
    test.stand_in.write("hold-measured", "");
    // What is on the disk in the middle of it. The other one never sees the end.
    let after = Test::new("after-crash");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the measurement", || {
            test.stand_in.place.join("measuring").exists()
        });
        let [from, to] = [&test, &after].map(|test| log(&test.folder));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        for name in ["log.jsonl", "measured.txt"] {
            fs::copy(from.with_file_name(name), to.with_file_name(name)).unwrap();
        }
        test.stand_in.remove("hold-measured");
    });
    assert_eq!(after.results().len(), 1);
    let run = after.resume();
    assert_eq!(show(&run, "a", 2)["state"], "being_proved");
    // Without a proof of this program, the numbers of the first one are not shown either.
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "being_proved");
    assert_eq!(shown.get("measured"), None, "{shown}");
    let shown = finish(&run, "a", 2);
    assert_eq!(shown["state"], "measured", "{shown}");
    // The first one was measured before, and that still counts.
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    let compared = after.compared();
    assert_eq!(compared.len(), 2);
    let old = expected(OLD.0, OLD.1);
    let new = expected(RUNS - 5, OTHERS + 5);
    assert_eq!(both(&compared[1]), [old, new]);
}

/// The log keeps both numbers, and a change is accepted because of its cycles. So this machine
/// has an instruction that takes two of them.
#[test]
fn cycles_are_not_instructions() {
    let mut test = Test::new("cycles");
    let (mut machine, abi) = (toymin::machine(), toymin::abi());
    let names = machine.isa.instructions.iter().map(|one| one.name.clone());
    let (slow, others): (Vec<_>, Vec<_>) = names.partition(|name| name == "nop");
    let costs = CostTable::new("slow").row(slow, 2).row(others, 1);
    machine.costs = vec![costs];
    let (machine, abi) = Box::leak(Box::new((machine, abi)));
    test.model = Box::leak(Box::new(TargetModel::derive(machine, abi).unwrap()));
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    let shown = finish(&run, "a", 1);

    let result = |runs: usize, others: usize| ProgramResult::Numbers {
        cycles: (2 * runs + 3) as u64,
        instructions: (runs + 3) as u64,
        bytes: 4 * (runs + 3 + others) as u64,
    };
    let wanted = [result(RUNS, OTHERS), result(RUNS - 5, OTHERS + 5)];
    let compared = test.compared().remove(0);
    assert_eq!(compared.programs.len(), 3);
    for program in &compared.programs {
        assert_eq!(program.levels, [wanted.clone(), wanted.clone()]);
    }
    let cycles = json!([2 * RUNS + 3, 2 * (RUNS - 5) + 3]);
    assert_eq!(shown["measured"]["programs"][0]["cycles_at_O2"], cycles);
}

/// Otherwise, a wrong result could get lost.
#[test]
fn a_result_after_the_end_of_the_round_is_in_the_log() {
    let test = Test::new("round");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert!(run.work().unwrap());
    test.stand_in.write("hold-measured", "");
    thread::scope(|scope| {
        scope.spawn(|| run.work().unwrap());
        wait_for("the measurement", || {
            test.stand_in.place.join("measuring").exists()
        });
        during_a_measurement(&test, || run.end_round()).unwrap();
        assert!(test.results().is_empty());
        test.stand_in.remove("hold-measured");
    });
    assert_eq!(test.results().len(), 1, "the result is not in the log");
    let new = expected(RUNS - 5, OTHERS + 5);
    assert_eq!(both(&test.compared()[0]), [expected(OLD.0, OLD.1), new]);
}

/// Without that function, a program that needs it would seem to fail because of the rules.
#[test]
fn a_killed_library_function_gives_no_result() {
    let test = Test::new("killed-library");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("killed-library", "");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "not_measured", "{shown}");
    let why = shown["not_measured"].as_str().unwrap();
    assert!(why.contains("Your rules are not the reason"), "{why}");
    let failures = test.failures();
    assert_eq!(failures.len(), 2, "{failures:?}");
    let is_killed = |why: &String| why.contains("signal: 9");
    assert!(failures.iter().all(is_killed), "{failures:?}");

    // The functions of the accepted rules are still there, and those of the others are made.
    test.stand_in.remove("killed-library");
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    let (_, Measurement::Compared(compared)) = test.results().remove(1) else {
        panic!("no numbers");
    };
    assert_eq!(compared.broken_functions, []);
}

const NO_MEMORY: &str = "LLVM ERROR: out of memory";

/// Replaces a rule, so that the stand-in knows the programs with this submission.
fn submit_without_shl(run: &Optimization) {
    let old = id(run, "a", "shl_constant");
    submit(run, "a", ADD_SUB, json!([old])).unwrap();
}

/// Q664: with the accepted rules, this function failed once without memory, and the submission
/// really breaks it. The agent sees only the later result.
#[test]
fn a_library_function_without_memory_hides_no_broken_one() {
    let test = Test::new("library-accepted");
    // No program needs it, so the optimization starts.
    test.stand_in.write("library-once", NO_MEMORY);
    test.stand_in.write("library-lost-without-shl_constant", "");
    let run = test.start();
    submit_without_shl(&run);
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    for part in ["with the accepted rules, the library function", NO_MEMORY] {
        assert!(failures[0].contains(part), "{failures:?}");
    }
    let compared = test.compared();
    assert_eq!((compared.len(), compared[0].broken_functions.len()), (1, 1));
    let answer = accept_and_work(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::LostFunction]);
}

/// Before, this submission was refused because of the function.
#[test]
fn a_library_function_without_memory_is_measured_again() {
    let test = Test::new("library-submission");
    let run = test.start();
    test.stand_in
        .write("library-once-without-shl_constant", NO_MEMORY);
    submit_without_shl(&run);
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    let failures = test.failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].starts_with("the library function"));
    let compared = test.compared();
    assert_eq!(
        (compared.len(), &compared[0].broken_functions),
        (1, &vec![])
    );
}

/// The agent hears that its rules are not the reason, and the next submission gets new functions
/// for both sides.
#[test]
fn a_library_function_that_fails_twice_gives_no_result() {
    for (name, is_at_start) in [("both", true), ("submission", false)] {
        let test = Test::new(&format!("library-twice-{name}"));
        let write = || test.stand_in.write("internal-error-library", NO_MEMORY);
        if is_at_start {
            write();
        }
        let run = test.start();
        write();
        submit(&run, "a", ADD_SUB, json!([])).unwrap();
        let shown = finish(&run, "a", 1);
        assert_eq!(shown["state"], "not_measured", "{name}: {shown}");
        let why = shown["not_measured"].as_str().unwrap();
        assert!(why.contains("Your rules are not the reason"), "{why}");
        assert!(!shown.to_string().contains("memory"), "{shown}");
        let failures = test.failures();
        assert_eq!(failures.len(), 2, "{name}: {failures:?}");
        assert!(failures.iter().all(|why| why.contains(NO_MEMORY)));
        assert!(matches!(
            test.results()[..],
            [(_, Measurement::ToolFailed { .. })]
        ));
        test.stand_in.remove("internal-error-library");
        submit(&run, "a", DOUBLE, json!([])).unwrap();
        assert_eq!(finish(&run, "a", 2)["state"], "measured", "{name}");
        assert_eq!(test.failures().len(), 2, "{name}");
        let (_, Measurement::Compared(compared)) = test.results().remove(1) else {
            panic!("no numbers");
        };
        assert_eq!(compared.broken_functions, []);
        let is_note = |note: &String| note.contains("library function");
        assert!(!compared.notes.iter().any(is_note), "{:?}", compared.notes);
    }
}

/// Q450: another measurement could hide it. The next submission gets new functions anyway.
#[test]
fn a_wrong_result_stays_if_a_library_function_has_no_memory() {
    let test = Test::new("library-and-wrong");
    test.stand_in
        .write("with/or_or-1-O2", program(RUNS, OTHERS, 3));
    test.stand_in.write("library-once", NO_MEMORY);
    let run = test.start();
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(
        test.compared()[0].wrong_results(),
        ["second at -O2 with the submission"]
    );
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    assert_eq!(test.compared().len(), 2);
    assert_eq!(test.failures(), [""; 0]);
}

/// Then it can come twice more. A result of an older program, which only has a note about such
/// a function, still counts.
#[test]
fn a_restart_after_a_library_function_without_memory() {
    let test = Test::new("library-restart");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    test.stand_in.write("internal-error-library", NO_MEMORY);
    wait_for("the first failure", || {
        run.work().unwrap();
        !test.failures().is_empty()
    });
    assert_eq!(test.results().len(), 0);
    drop(run);
    test.stand_in.remove("internal-error-library");
    let run = test.resume();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(test.failures().len(), 1);
    drop(run);

    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let all = text.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        let notes = line.pointer_mut("/event/optimization/measured/result/compared/notes");
        if let Some(notes) = notes {
            *notes = json!([format!(
                "the library function f does not compile: {NO_MEMORY}"
            )]);
        }
        format!("{line}\n")
    });
    fs::write(log(&test.folder), all.collect::<String>()).unwrap();
    assert_eq!(test.compared()[0].notes.len(), 1);
    let run = test.resume();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    let answer = accept_and_work(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert_eq!((test.results().len(), test.failures().len()), (1, 1));
}

/// `accept` waits for the new result, and not for the failure before it.
#[test]
fn accepting_measures_again_after_a_library_function_without_memory() {
    let test = Test::new("library-accept");
    let run = test.start();
    for (number, rule) in [(1, DOUBLE), (2, SMALLER)] {
        submit(&run, "a", rule, json!([])).unwrap();
        assert_eq!(finish(&run, "a", number)["state"], "measured");
    }
    together(&test, "double+smaller", 5, 0);
    let answer = accept_and_work(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    drop(run);
    // So the accepted rules are made again.
    test.stand_in.write("library-once", NO_MEMORY);
    let run = test.resume();
    let answer = accept_and_work(&run, "a", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert_eq!(test.failures().len(), 1);
}

/// LLVM keeps the register classes of all earlier submissions. No rule for this ISA needs a new
/// one, so the test adds it to those that LLVM was built with.
#[test]
fn says_if_the_compiler_has_other_registers() {
    let test = Test::new("classes");
    let run = test.start();
    let has_note = |rule: &str, number: u64| {
        submit(&run, "a", rule, json!([])).unwrap();
        let shown = finish(&run, "a", number);
        assert_eq!(shown["state"], "measured", "{shown}");
        let compared = test.compared().pop().unwrap();
        let notes = shown["measured"]["notes"].as_array().unwrap().iter();
        let mut notes = notes.map(|note| note.as_str().unwrap());
        let is_shown =
            notes.any(|note| note.contains("a set of registers that the final one would not have"));
        [compared.has_unneeded_classes, is_shown]
    };
    assert_eq!(has_note(ADD_SUB, 1), [false; 2]);

    let compiler = log(&test.folder).with_file_name("compiler");
    let target = compiler.join("targets").join(&test.model.names.id);
    let path = described_file(&target);
    let mut described: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let classes = described["classes"].as_array_mut().unwrap();
    let mut fewer = classes[0].clone();
    fewer.as_array_mut().unwrap().truncate(3);
    classes.push(fewer);
    fs::write(&path, described.to_string()).unwrap();
    assert_eq!(has_note(DOUBLE, 2), [true; 2]);
    // LLVM was built again with this class, which then stays.
    assert_eq!(test.stand_in.builds().len(), 2);
    assert_eq!(has_note(SMALLER, 3), [true; 2]);
}

/// Both sides miss a function, for different reasons, and each only once.
#[test]
fn both_sides_get_a_second_try_for_a_library_function() {
    let test = Test::new("library-both-sides");
    test.stand_in.write("library-once", NO_MEMORY);
    test.stand_in
        .write("killed-library-without-shl_constant", "");
    let run = test.start();
    submit_without_shl(&run);
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown} {:#?}", test.failures());
}

/// Then there is no comparison, and the function must be made again all the same.
#[test]
fn a_program_that_needs_a_stopped_library_function_gets_a_second_try() {
    let test = Test::new("library-needed");
    let run = test.start();
    test.stand_in.write("library-once", NO_MEMORY);
    test.stand_in.write("library-first", "none");
    test.stand_in.write("needs-first", "");
    submit_without_shl(&run);
    wait_for("the function", || {
        run.work().unwrap();
        !test.failures().is_empty()
    });
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown} {:#?}", test.failures());
}
