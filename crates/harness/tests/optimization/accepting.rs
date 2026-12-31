//! `accept` changes the rules only by what was measured, on the rules that are accepted then.
use std::sync::Barrier;

use harness::rules_after;

use super::{
    measuring::{
        BRANCH, OLD, OTHERS, RUNS, SMALLER, Test, both, expected, finish, program, wait_for,
    },
    *,
};

pub fn accept(run: &Optimization, agent: &str, submission: u64) -> Result<Value, String> {
    call(run, agent, "accept", json!({ "submission": submission }))
}

/// Submits a change and works until it has a result.
pub fn measured(run: &Optimization, agent: &str, rules: &str, replaces: Value) -> u64 {
    measured_in_steps(run, agent, rules, replaces, None)
}

pub fn measured_in_steps(
    run: &Optimization,
    agent: &str,
    rules: &str,
    replaces: Value,
    proofs: Option<&str>,
) -> u64 {
    let answer = match proofs {
        Some(proofs) => submit_in_steps(run, agent, rules, replaces, proofs),
        None => submit(run, agent, rules, replaces),
    };
    let answer = answer.unwrap();
    let number = answer["submission"].as_u64().unwrap();
    let shown = finish(run, agent, number);
    assert_eq!(shown["state"], "measured", "{shown}");
    number
}

/// The same while another thread does the work on the submissions.
pub fn accept_and_work(run: &Optimization, agent: &str, submission: u64) -> Result<Value, String> {
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        let answer = accept(run, agent, submission);
        stop.store(true, Ordering::Relaxed);
        answer
    })
}

/// The names of the rules that the log adds to those of the start, and how often it changed them.
fn accepted(folder: &Path) -> (Vec<String>, usize) {
    let lines = lines(folder);
    let start = rules_after(model("toymin"), &lines[..1]).unwrap();
    let after = rules_after(model("toymin"), &lines).unwrap().into_iter();
    let new = after.filter(|rule| start.iter().all(|old| old.name != rule.name));
    let changes = lines.iter();
    let changes = changes.filter(|line| matches!(line.event, Event::Changed(_)));
    (new.map(|rule| rule.name).collect(), changes.count())
}

/// What the stand-in makes if a program has both rules.
pub fn together(test: &Test, rules: &str, runs: usize, others: usize) {
    let program = program(runs, others, 0);
    test.stand_in.write(&format!("with/{rules}"), program);
}

const DOUBLED: (usize, usize) = (RUNS - 1, OTHERS + 1);
pub const FASTER: (usize, usize) = (RUNS - 5, OTHERS + 5);

#[test]
fn an_accepted_change_counts_for_the_next_ones() {
    let test = Test::new("accepted");
    let run = test.start();
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    let error = accept(&run, "a", 1).unwrap_err();
    assert!(error.contains("not measured yet"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::NotMeasured]);
    finish(&run, "a", 1);
    // It belongs to the other agent.
    let error = accept(&run, "b", 1).unwrap_err();
    assert!(error.contains("no submission 1"), "{error}");
    assert_eq!(accepted(&test.folder), (vec![], 0));

    let answer = accept(&run, "a", 1).unwrap();
    let new = json!([{ "name": "double", "number": 1 }]);
    let costs = answer["not_checked"].as_str().unwrap();
    assert!(
        costs.contains("does not compare the costs of `rewrite` rules"),
        "{answer}"
    );
    assert_eq!(
        answer,
        json!({ "submission": 1, "is_accepted": true, "rules": new, "not_checked": costs })
    );
    assert_eq!(accepted(&test.folder), (vec!["double".into()], 1));
    assert_eq!(id(&run, "b", "double")["number"], 1);
    // The rules of the start count as change 0.
    assert_eq!(id(&run, "b", "add")["number"], 0);
    assert_eq!(show(&run, "a", 1)["state"], "accepted");
    let error = accept(&run, "a", 1).unwrap_err();
    assert!(error.contains("accepted already"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::AcceptedAlready]);
    // Only the answer said so.
    assert_eq!(news(&run, "a"), [""; 0]);

    // The new version of the accepted rules is measured, too.
    together(&test, "double+add_sub", FASTER.0, FASTER.1);
    measured(&run, "b", ADD_SUB, json!([]));
    let [first, second] = &test.compared()[..] else {
        panic!("two results");
    };
    assert_eq!((first.version, second.version), (0, 1));
    assert_eq!(first.milliseconds.accepted, 0);
    assert!(second.milliseconds.accepted > 0);
    let [old, doubled, faster] =
        [OLD, DOUBLED, FASTER].map(|(runs, others)| expected(runs, others));
    assert_eq!(both(first), [old, doubled]);
    assert_eq!(both(second), [doubled, faster]);

    // After a restart, the accepted rules are proved again, and stay the same.
    drop(run);
    let run = test.resume();
    assert_eq!(show(&run, "a", 1)["state"], "accepted");
    assert_eq!(id(&run, "b", "double")["number"], 1);
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["rules"][0]["number"], 2, "{answer}");
    // Nothing changed since its measurement.
    assert_eq!(test.compared().len(), 2);
    let names = ["double", "add_sub"].map(String::from);
    assert_eq!(accepted(&test.folder), (names.into(), 2));
}

/// Each reason that depends on the numbers. Nothing changes the rules.
#[test]
fn a_bad_result_is_refused() {
    let test = Test::new("refused");
    test.stand_in
        .write("with/or_or", program(RUNS, OTHERS + 1, 0));
    // One program that fails at one level is enough, also if it belongs to no group.
    test.stand_in
        .write("with/xor_xor-2-Os", program(1010, OTHERS, 0));
    test.stand_in
        .write("with/xor_xor", program(RUNS - 5, OTHERS, 0));
    let run = test.start();
    let same = "select same\n  (or $a $b)\n  OR rd=$dst ra=$b rb=$a";
    let optional = id(&run, "a", "shl_constant");
    for (index, (rules, replaces, reason, why)) in [
        (SUB_ADD, json!([]), Reason::Slower, "cycles at -O2 is above"),
        (OR_SAME, json!([]), Reason::Larger, "bytes at -Os is above"),
        (XOR_XOR, json!([]), Reason::ProgramFailed, "program failed"),
        (same, json!([]), Reason::NotNoticed, "`same` is new"),
        (
            "",
            json!([optional]),
            Reason::NotNoticed,
            "Without `shl_constant`",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        measured(&run, "a", rules, replaces);
        let answer = accept(&run, "a", index as u64 + 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        assert!(answer["why"].as_str().unwrap().contains(why), "{answer}");
        assert_eq!(reasons(&test.folder).0, [reason]);
    }
    assert_eq!(accepted(&test.folder), (vec![], 0));
    // Without a result because of the tool, there is nothing to decide about.
    test.stand_in.write("killed", "");
    submit(&run, "a", OR_SAME, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 6)["state"], "not_measured");
    test.stand_in.remove("killed");
    let error = accept(&run, "a", 6).unwrap_err();
    assert!(error.contains("has no measurement"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::NotMeasured]);
    // It was refused before it had a result.
    submit(&run, "b", WRONG, json!([])).unwrap();
    let error = accept(&run, "b", 1).unwrap_err();
    assert!(error.contains("submission 1 is refused"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::Wrong]);

    // The mean is better, and one program is not.
    test.stand_in
        .write("with/add_sub-1-O2", program(RUNS + 1, OTHERS, 0));
    measured(&run, "b", ADD_SUB, json!([]));
    let answer = accept(&run, "b", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    let slower = json!([{ "program": "second", "cycles_at_O2": [RUNS + 3, RUNS + 4] }]);
    assert_eq!(answer["slower_programs"], slower);
}

/// Drops everything after the last such line of the log, as if the program had been killed then.
fn kill_after(test: &Test, event: &str) {
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let all: Vec<_> = text.lines().collect();
    let last = all.iter().rposition(|line| line.contains(event)).unwrap();
    fs::write(log(&test.folder), all[..=last].join("\n") + "\n").unwrap();
}

/// Does this with only the first lines of the log, for each of these numbers of lines, as if the
/// program had been killed then.
fn kill_after_each(
    test: &Test,
    counts: std::ops::RangeInclusive<usize>,
    mut act: impl FnMut(usize),
) {
    let text = fs::read_to_string(log(&test.folder)).unwrap();
    let all: Vec<_> = text.lines().collect();
    for count in counts {
        fs::write(log(&test.folder), all[..count].join("\n") + "\n").unwrap();
        act(count);
    }
}

/// `b` has seen the first result of `add_sub`. Then `double` is accepted, and with it, the
/// program with `add_sub` runs so many instructions. The program is killed before that is
/// measured. `a` has another submission with a result, `smaller`.
fn before_the_second_result(name: &str, runs: usize) -> (Test, Optimization<'static>) {
    let test = Test::new(name);
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    measured(&run, "a", SMALLER, json!([]));
    measured(&run, "b", ADD_SUB, json!([]));
    together(&test, "double+add_sub", runs, OTHERS);
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    // The measurement goes on after a restart, as it also would after two minutes.
    accept_and_work(&run, "b", 1).unwrap();
    drop(run);
    kill_after(&test, "\"renewed\"");
    let run = test.resume();
    (test, run)
}

/// Q391: compared with the last result that the agent saw. Here it is the second one, which is
/// better than the first one.
#[test]
fn the_newest_result_that_the_agent_saw_counts() {
    let (test, run) = before_the_second_result("newest-seen", 1);
    together(&test, "double+smaller", 5, 0);
    let shown = finish(&run, "b", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    let answer = accept_and_work(&run, "a", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::WorseThanSeen]);
    assert!(answer["measured"]["totals"].is_array(), "{answer}");
    // Now it knows this one, too.
    let answer = accept(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
}

/// Q391: nobody looks at the second result, which is worse than the first one. The third one is
/// between them, so it is worse than what the agent saw.
#[test]
fn a_result_that_the_agent_never_saw_does_not_count() {
    let (test, run) = before_the_second_result("never-seen", RUNS - 4);
    work(&run);
    // This has no numbers.
    assert_eq!(
        news(&run, "b"),
        ["submission 1 is measured. `work_list` shows the result"]
    );
    together(&test, "double+smaller", RUNS - 1, 0);
    together(&test, "add_sub+smaller", RUNS - 5, 0);
    let answer = accept_and_work(&run, "a", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::WorseThanSeen]);
    // The cycles of its results: 5 of 10, 6 of 9 and 5 of 9.
    let results = test.compared();
    let of_b = [2, 3, 5].map(|index| both(&results[index]).map(|(cycles, _)| cycles));
    assert_eq!(of_b, [[10, 5], [9, 6], [9, 5]]);
}

/// Q394: a new rule needs an improvement, also if it only replaces another one.
#[test]
fn a_replacement_needs_an_improvement() {
    let test = Test::new("replacement");
    // Slower at -Os, where the cycles do not count. So a program notices it, and both means
    // are the same.
    test.stand_in
        .write("with/noticed-0-Os", program(RUNS + 1, OTHERS - 1, 0));
    let run = test.start();
    let old = id(&run, "a", "shl_constant");
    for (name, is_noticed, reason, expected) in [
        // It is cheaper, but nothing else does what the old one did.
        (
            "unused",
            false,
            Reason::NotNoticed,
            "Without `shl_constant`",
        ),
        ("noticed", true, Reason::NotBetter, "need an improvement"),
    ] {
        let rule = OR_SAME.replace("or_or", name);
        let number = measured(&run, "a", &rule, json!([old]));
        let programs = &test.compared().pop().unwrap().programs;
        let [before, after] = &programs[0].levels[1];
        assert_eq!(before != after, is_noticed);
        let answer = accept(&run, "a", number).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        let why = answer["why"].as_str().unwrap();
        assert!(why.contains(expected), "{why}");
        assert_eq!(reasons(&test.folder).0, [reason]);
    }
    assert_eq!(accepted(&test.folder), (vec![], 0));
}

/// Q286: the costs decide if no program notices a change. They are compared with the rules that
/// are accepted then, also after a restart.
#[test]
fn a_change_that_no_program_notices_needs_its_costs() {
    let narrow = "select narrow\n  (or (or $a #c) #d)\n  if c >= 0 && c < 16 && d == c\n  \
                  ORI rd=$dst ra=$a imm=c";
    let wide = narrow.replace("narrow", "wide").replace("16", "256");
    let test = Test::new("unnoticed");
    let run = test.start();
    let is_accepted = |run: &Optimization, agent, number| {
        let answer = accept_and_work(run, agent, number).unwrap();
        let why = answer["why"].as_str().unwrap();
        let expected = match answer["is_accepted"] == true {
            true => "It is accepted because of its costs",
            false => "so only the costs can show",
        };
        assert!(why.contains(expected), "{why}");
        answer["is_accepted"] == true
    };
    measured(&run, "a", narrow, json!([]));
    // The same with another name, before the other one is accepted.
    measured(&run, "b", &narrow.replace("narrow", "again"), json!([]));
    assert!(is_accepted(&run, "a", 1));
    assert!(!is_accepted(&run, "b", 1));
    assert_eq!(reasons(&test.folder).0, [Reason::NotNoticed]);
    drop(run);

    let run = test.resume();
    let old = id(&run, "a", "narrow");
    measured(&run, "a", "", json!([old]));
    assert!(!is_accepted(&run, "a", 2));
    measured(&run, "a", &wide, json!([old]));
    assert!(is_accepted(&run, "a", 3));
    assert_eq!(accepted(&test.folder), (vec!["wide".into()], 2));
}

/// Q391: if the program is killed before the answer or right after it, nobody knows whether the
/// agent has seen the worse result, so it has not.
#[test]
fn a_lost_answer_has_shown_nothing() {
    for event in [
        "\"measured\":{\"submission\"",
        "\"shown\":{\"call\"",
        "\"not_accepted\"",
        "\"answered\":{\"call\"",
    ] {
        let test = Test::new("lost-answer");
        let run = test.start();
        measured(&run, "a", DOUBLE, json!([]));
        measured(&run, "b", ADD_SUB, json!([]));
        together(&test, "double+add_sub", RUNS - 5, OTHERS);
        accept(&run, "a", 1).unwrap();
        let answer = accept_and_work(&run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        assert_eq!(news(&run, "b"), [""; 0]);
        drop(run);
        kill_after(&test, event);
        let run = test.resume();
        work(&run);
        assert_eq!(
            news(&run, "b"),
            ["submission 1 is measured. `work_list` shows the result"]
        );
        let answer = accept_and_work(&run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        assert_eq!(reasons(&test.folder).0, [Reason::WorseThanSeen]);
        assert!(answer["measured"]["totals"].is_array(), "{answer}");
        // This answer arrived, because the agent goes on.
        call(&run, "b", "work_list", json!({})).unwrap();
        drop(run);
        let run = test.resume();
        let answer = accept_and_work(&run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], true, "{answer}");
    }
}

/// Q450: a later measurement without the wrong result would not help, so there is none.
#[test]
fn a_wrong_result_is_never_accepted() {
    let test = Test::new("wrong-result");
    test.stand_in
        .write("with/xor_xor-2-Os", program(RUNS, OTHERS, 1));
    test.stand_in
        .write("with/xor_xor", program(RUNS - 5, OTHERS, 0));
    let run = test.start();
    measured(&run, "a", ADD_SUB, json!([]));
    measured(&run, "b", XOR_XOR, json!([]));
    let refused = |run: &Optimization| {
        let answer = accept_and_work(run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        let why = answer["why"].as_str().unwrap();
        assert!(
            why.contains("wrong result in the measurement of submission 1"),
            "{why}"
        );
        assert_eq!(reasons(&test.folder).0, [Reason::ProgramFailed]);
        // The answer said it.
        assert_eq!(news(run, "b"), [""; 0]);
    };
    refused(&run);

    // Another program was killed, so there are no numbers. That alone would be another reason.
    test.stand_in
        .write("with/or_or-1-O2", program(RUNS, OTHERS, 1));
    submit(&run, "b", OR_SAME, json!([])).unwrap();
    test.stand_in.write("killed-2-Os", "");
    assert_eq!(finish(&run, "b", 2)["state"], "not_measured");
    test.stand_in.remove("killed-2-Os");
    let answer = accept(&run, "b", 2).unwrap();
    let why = answer["why"].as_str().unwrap();
    assert!(why.contains("wrong result"), "{why}");

    together(&test, "add_sub+xor_xor", RUNS - 6, OTHERS);
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    refused(&run);
    drop(run);
    let run = test.resume();
    refused(&run);
    assert_eq!(accepted(&test.folder), (vec!["add_sub".into()], 1));
    // Neither was measured again.
    assert_eq!(test.results().len(), 3);
}

/// The programs do not need the function, but others could.
#[test]
fn a_lost_library_function_is_refused() {
    let test = Test::new("lost-function");
    let run = test.start();
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    let errors = "/home/me/x.c:1:1: error: a division is not supported";
    test.stand_in.write("library-errors", errors);
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    let answer = accept(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    let why = answer["why"].as_str().unwrap();
    let name = &test.compared()[0].broken_functions[0].name;
    let expected = format!("{name}: a division is not supported");
    assert!(why.contains(&expected) && !why.contains("/home"), "{why}");
    assert_eq!(reasons(&test.folder).0, [Reason::LostFunction]);
    assert_eq!(accepted(&test.folder), (vec![], 0));
}

/// Rules that undo each other: for one program at one level, for a function that no program
/// needs, also if it had the same problem before, and for one that programs need.
#[test]
fn the_limit_of_combining_steps_is_refused() {
    const ERROR: &str = "fatal error: error in backend: internal check failed in function 'f': the \
        PostLegalizer combiner reached its limit of 21 steps. The last rules were: G_ADD by the \
        rule twice, G_SHL by LLVM's rule 12.\nThe last rule changed: (shl %0 1).\nThis is a \
        bug in the compiler backend, not in your program. No output was written.";
    let link = ("no-link", "undefined symbol: f");
    let library = ("crashed-library", ERROR);
    // The last one needs another build, so the accepted rules reach the limit there too.
    let cases: [(&str, &[(&str, &str)], &str, &str); 4] = [
        (
            "program",
            &[("crashed-2-Os", ERROR)],
            ADD_SUB,
            "third at -Os",
        ),
        ("function", &[library], ADD_SUB, "the library function"),
        ("link", &[library, link], ADD_SUB, "first at -O2"),
        ("both", &[library], BRANCH, "the library function"),
    ];
    for (name, files, rule, place) in cases {
        let test = Test::new(&format!("step-limit-{name}"));
        let write = || {
            for (name, text) in files {
                test.stand_in.write(name, text);
            }
        };
        // With the rules at the start, nothing starts (Q537). The error is for a person, so it
        // has everything that the compiler said.
        write();
        let error = test.try_start().err().unwrap();
        for part in [
            "does not start",
            "undo each other",
            "(shl %0 1)",
            "the rule twice",
        ] {
            assert!(error.contains(part), "{name}: {error}");
        }
        if name == "program" {
            assert!(error.contains(place), "{error}");
        } else {
            assert!(error.contains("the library function"), "{name}: {error}");
        }
        assert!(lines(&test.folder).is_empty(), "{name}");
        for (name, _) in files {
            test.stand_in.remove(name);
        }

        let run = test.start();
        submit(&run, "a", rule, json!([])).unwrap();
        write();
        let shown = finish(&run, "a", 1);
        // Measured once, and not a problem of the tool.
        assert_eq!(shown["state"], "measured", "{name}: {shown}");
        assert_eq!(test.results().len(), 1, "{name}");
        assert_eq!(test.failures(), [""; 0], "{name}");
        let failed = shown["measured"]["failed"].to_string();
        assert!(failed.contains(place), "{name}: {failed}");
        let compared = &test.compared()[0];
        assert_eq!(compared.broken_functions, [], "{name}");
        let is_note = |note: &String| note.contains("library function");
        assert!(!compared.notes.iter().any(is_note), "{name}");

        let answer = accept(&run, "a", 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{name}: {answer}");
        let why = answer["why"].as_str().unwrap();
        for part in [place, "Narrow your own rule"] {
            assert!(why.contains(part), "{name}: {why}");
        }
        if name != "link" {
            let steps = "G_ADD by the rule twice, G_SHL by LLVM's rule 12";
            assert!(why.contains(steps), "{name}: {why}");
            assert!(why.contains("`(shl %0 1)`"), "{name}: {why}");
        }
        // Q365: the answer does not advise it.
        assert!(!why.contains("witch off"), "{name}: {why}");
        assert_eq!(reasons(&test.folder).0, [Reason::StepLimit], "{name}");
        assert_eq!(accepted(&test.folder), (vec![], 0), "{name}");
        // Otherwise the real compiler would only stop combining.
        let is_there = |name| test.stand_in.place.join(name).exists();
        assert!(is_there("limit-is-error") && !is_there("limit-is-no-error"));
    }
}

/// Both were measured with the rules of the start. Whoever is second is measured again.
#[test]
fn a_result_on_old_rules_does_not_count() {
    for (name, order) in [("first", ["a", "b"]), ("second", ["b", "a"])] {
        let test = Test::new(&format!("old-rules-{name}"));
        let run = test.start();
        measured(&run, "a", DOUBLE, json!([]));
        measured(&run, "b", ADD_SUB, json!([]));
        let [first, second] = order;
        // Together with `double`, `add_sub` saves only 4 of 9 cycles instead of 5 of 10.
        let is_good = second == "a";
        let runs = if is_good { RUNS - 6 } else { RUNS - 5 };
        together(&test, "double+add_sub", runs, OTHERS);
        let answer = accept(&run, first, 1).unwrap();
        assert_eq!(answer["is_accepted"], true, "{answer}");
        news(&run, second);
        let answer = accept_and_work(&run, second, 1).unwrap();
        let compared = test.compared();
        assert_eq!(compared.len(), 3);
        assert_eq!(compared[2].version, 1);
        assert_eq!(answer["is_accepted"], is_good, "{answer}");
        assert!(answer["measured"]["totals"].is_array(), "{answer}");
        // It does not also say that there is a new result.
        assert_eq!(answer.get("news"), None, "{answer}");
        if !is_good {
            assert_eq!(reasons(&test.folder).0, [Reason::WorseThanSeen]);
            assert_eq!(accepted(&test.folder).1, 1);
            // The agent knows the new result now, and still wants it.
            let answer = accept(&run, second, 1).unwrap();
            assert_eq!(answer["is_accepted"], true, "{answer}");
            assert_eq!(test.compared().len(), 3);
        }
        assert_eq!(accepted(&test.folder).1, 2);
        // The answers have said everything.
        assert_eq!(news(&run, second), [""; 0]);
    }
}

/// The accepted rules make the other change bad, and it stays refused.
#[test]
fn a_change_can_get_bad_because_of_others() {
    let test = Test::new("gets-bad");
    let run = test.start();
    measured(&run, "a", ADD_SUB, json!([]));
    measured(&run, "b", SMALLER, json!([]));
    together(&test, "add_sub+smaller", RUNS - 4, 0);
    accept(&run, "a", 1).unwrap();
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::Slower]);
    let answer = accept(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(accepted(&test.folder), (vec!["add_sub".into()], 1));
}

/// Q433: every answer to others leaves the comments out, and the author and the rule file keep
/// them.
#[test]
fn only_the_author_sees_the_comments_of_an_accepted_rule() {
    let mut test = Test::new("comments");
    test.options.has_areas = true;
    let run = test.try_start().unwrap();
    let area = |name: &str, entries: &[&str]| Area {
        name: name.into(),
        description: "".into(),
        entries: entries.iter().map(|entry| entry.to_string()).collect(),
    };
    let shifts = ["(shl _ _)", "(shl _ #_)"];
    let all = [&shifts[..], &["(add _ _)"]].concat();
    run.change_areas(vec![area("all", &all)]).unwrap();
    run.begin("o", None).unwrap();
    for agent in ["a", "b"] {
        run.begin(agent, Some("all")).unwrap();
        note(&run, agent, "idea", "text");
    }
    let old = id(&run, "a", "shl_constant");
    let rule = |run: &Optimization, agent: &str| {
        let arguments = match agent {
            "o" => json!({}),
            _ => json!({ "others": true }),
        };
        let all = call(run, agent, "list_rules", arguments).unwrap();
        let mut rules = all["rules"].as_array().unwrap().iter();
        let found = rules.find(|rule| rule["id"]["name"] == "shl_constant");
        found.unwrap()["text"].as_str().unwrap().to_owned()
    };
    let plain = rule(&run, "b");
    let (first, rest) = plain.split_once('\n').unwrap();
    let commented = format!("{first}\n  {COMMENT}\n{rest}");
    // Faster because of what is added.
    measured(
        &run,
        "a",
        &format!("{commented}\n\n{ADD_SUB}"),
        json!([old]),
    );
    let waiting = format!("{plain}\n\n{DOUBLE}");
    measured(&run, "b", &waiting, json!([old]));
    let answer = accept(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");

    let check = |run: &Optimization, author: &str| {
        assert_eq!(rule(run, author), commented);
        assert_eq!(rule(run, "b"), plain);
        assert_eq!(rule(run, "o"), plain);
        assert!(run.rules().unwrap().contains(&commented));
    };
    check(&run, "a");
    // The two answers that show the new version of a rule.
    for error in [
        accept(&run, "b", 1).unwrap_err(),
        submit(&run, "b", &waiting, json!([old])).unwrap_err(),
    ] {
        assert!(error.contains("number 1 now"), "{error}");
        assert!(
            error.contains(&plain) && !error.contains(COMMENT),
            "{error}"
        );
    }
    // The old rule in a submission.
    let new = id(&run, "b", "shl_constant");
    measured(&run, "b", &waiting, json!([new]));
    let shown = show(&run, "b", 2);
    assert_eq!(shown["replaces"][0]["text"], json!(plain), "{shown}");
    // An appeal about it.
    let areas = vec![area("all", &[]), area("shifts", &shifts)];
    run.change_areas(areas).unwrap();
    let answer = submit(&run, "b", &waiting, json!([new])).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    let about = json!({
        "about": "refused_idea", "submission": answer["submission"], "text": "why",
    });
    call(&run, "b", "ask_orchestrator", about).unwrap();
    let [appeal] = &run.questions().unwrap()[..] else {
        panic!("one question");
    };
    let Subject::RefusedIdea { replaces, .. } = &appeal.subject else {
        panic!("{appeal:?}");
    };
    assert_eq!(replaces, std::slice::from_ref(&plain));

    drop(run);
    let run = test.resume();
    check(&run, "a");
    run.take_over("a", "c").unwrap();
    check(&run, "c");
}

/// Nobody can overwrite what another agent has just accepted.
#[test]
fn two_changes_of_the_same_rule() {
    let test = Test::new("same-rule");
    let run = test.start();
    let old = id(&run, "a", "shl_constant");
    let text = |run: &Optimization| {
        let all = call(run, "a", "list_rules", json!({ "others": true })).unwrap();
        let rules = all["rules"].as_array().unwrap().iter();
        let mut rules = rules.filter(|rule| rule["id"]["name"] == "shl_constant");
        rules.next().unwrap()["text"].as_str().unwrap().to_owned()
    };
    let same = text(&run);
    // Faster because of what is added.
    let with = |other: &str| format!("{same}\n\n{other}");
    measured(&run, "a", &with(ADD_SUB), json!([old]));
    measured(&run, "b", &with(DOUBLE), json!([old]));
    let answer = accept(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    let count = test.compared().len();
    let error = accept(&run, "b", 1).unwrap_err();
    assert!(error.contains("number 1 now"), "{error}");
    assert!(error.contains(&same), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::Outdated]);
    assert_eq!(show(&run, "b", 1)["state"], "refused");
    // Nothing ran, and the agent hears it once.
    work(&run);
    assert_eq!(test.compared().len(), count);
    assert_eq!(news(&run, "b"), [""; 0]);
    assert_eq!(accepted(&test.folder), (vec!["add_sub".into()], 1));
}

/// The agent that takes over can accept the submissions of the old one.
#[test]
fn another_agent_accepts() {
    let test = Test::new("taken-over");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    run.take_over("a", "c").unwrap();
    let error = accept(&run, "a", 1).unwrap_err();
    assert!(error.contains("another agent has taken over"), "{error}");
    show(&run, "c", 1);
    assert_eq!(accept(&run, "c", 1).unwrap()["is_accepted"], true);

    // Both replace the new rule. Then there is none left for the second one.
    let double = id(&run, "c", "double");
    measured(&run, "b", ADD_SUB, json!([double]));
    measured(&run, "c", "", json!([double]));
    measured(&run, "c", OR_SAME, json!([]));
    assert_eq!(accept(&run, "b", 1).unwrap()["is_accepted"], true);
    let error = accept(&run, "c", 2).unwrap_err();
    assert!(error.contains("no accepted rule named `double`"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::NoSuchRule]);

    // Measuring something again counts as unfinished, as everything that is measured.
    for name in ["one", "two"] {
        let rule = XOR_XOR.replace("xor_xor", name);
        submit(&run, "c", &rule, json!([])).unwrap();
    }
    let error = accept(&run, "c", 3).unwrap_err();
    assert!(error.contains("at most 2"), "{error}");
    assert_eq!(reasons(&test.folder).0, [Reason::TooMany]);
    assert_eq!(accepted(&test.folder), (vec!["add_sub".into()], 2));
}

/// Q479: the old agent heard that a new result is worse, and stopped. The new agent sees this
/// result before anything is accepted, wherever the tool was killed.
#[test]
fn a_result_that_only_the_old_agent_saw_does_not_count() {
    let test = Test::new("seen-by-the-old-one");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    measured(&run, "b", ADD_SUB, json!([]));
    together(&test, "double+add_sub", RUNS - 5, OTHERS);
    accept(&run, "a", 1).unwrap();
    accept_and_work(&run, "b", 1).unwrap();
    call(&run, "b", "work_list", json!({})).unwrap();
    run.take_over("b", "c").unwrap();
    let start = lines(&test.folder).len();
    let shown = accept(&run, "c", 1).unwrap();
    assert_eq!(shown["is_accepted"], false, "{shown}");
    let end = lines(&test.folder).len();
    assert_eq!(accept(&run, "c", 1).unwrap()["is_accepted"], true);
    drop(run);
    kill_after_each(&test, start..=end, |count| {
        let run = test.resume();
        let again = accept_and_work(&run, "c", 1).unwrap();
        // An answer without a later call may not have arrived.
        assert_eq!(again["is_accepted"], false, "{count}");
        assert_eq!(again["measured"], shown["measured"], "{count}");
        assert_eq!(accept(&run, "c", 1).unwrap()["is_accepted"], true);
    });
}

/// Q493, Q494: whoever gets a submission of another agent, in the same round or in a later one,
/// must see its current numbers before it can accept it. The log knows whether it has.
#[test]
fn a_submission_of_another_agent_needs_a_look() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Sees {
        Nothing,
        Numbers,
        /// The accepted rules change afterwards, so it is measured again.
        OldNumbers,
    }
    let areas = |names: [&str; 2]| {
        let [first, second] = names;
        vec![
            area(first, &["(add _ _)"]),
            area(second, &["(shl _ _)", "(shl _ #_)"]),
        ]
    };
    let others_change = |run: &Optimization| {
        note(run, "d", "idea", "text");
        measured(run, "d", DOUBLE, json!([]));
        assert_eq!(accept(run, "d", 1).unwrap()["is_accepted"], true);
    };
    for is_later in [false, true] {
        for sees in [Sees::Nothing, Sees::Numbers, Sees::OldNumbers] {
            let case = format!("{is_later} {sees:?}");
            let mut test = Test::new("needs-a-look");
            test.options.has_areas = true;
            for both in ["add_sub+double", "double+add_sub"] {
                together(&test, both, RUNS - 6, OTHERS + 6);
            }
            let run = test.try_start().unwrap();
            run.change_areas(areas(["sums", "shifts"])).unwrap();
            run.begin("a", Some("sums")).unwrap();
            note(&run, "a", "idea", "text");
            measured(&run, "a", ADD_SUB, json!([]));
            if is_later {
                run.end_round().unwrap();
                run.change_areas(areas(["more-sums", "more-shifts"]))
                    .unwrap();
                run.begin("c", Some("more-sums")).unwrap();
                run.begin("d", Some("more-shifts")).unwrap();
            } else {
                run.take_over("a", "c").unwrap();
                run.begin("d", Some("shifts")).unwrap();
            }
            if sees != Sees::Nothing {
                assert_eq!(finish(&run, "c", 1)["state"], "measured", "{case}");
                // So the answer has arrived.
                call(&run, "c", "list_areas", json!({})).unwrap();
            }
            if sees == Sees::OldNumbers {
                others_change(&run);
            }
            drop(run);
            let run = test.resume();
            work(&run);
            let answer = accept_and_work(&run, "c", 1).unwrap();
            let is_accepted = sees == Sees::Numbers;
            assert_eq!(answer["is_accepted"], is_accepted, "{case}: {answer}");
            if is_accepted {
                continue;
            }
            assert!(answer["measured"]["totals"].is_array(), "{case}: {answer}");
            assert_eq!(reasons(&test.folder).0, [Reason::NotSeen], "{case}");
            call(&run, "c", "list_areas", json!({})).unwrap();
            if sees == Sees::Nothing {
                // It is measured again, but `accept` is refused only once. The new result is not
                // worse than the one that the agent saw.
                others_change(&run);
            }
            drop(run);
            let run = test.resume();
            let answer = accept_and_work(&run, "c", 1).unwrap();
            assert_eq!(answer["is_accepted"], true, "{case}: {answer}");
        }
    }
}

/// With an orchestrator `o`, and the agents `a` for `sums` and `b` for `differences`.
pub fn start_with_areas(name: &str) -> (Test, Optimization<'static>) {
    let mut test = Test::new(name);
    test.options.has_areas = true;
    let run = test.try_start().unwrap();
    let areas = [("sums", "(add _ _)"), ("differences", "(sub _ _)")];
    run.change_areas(areas.map(|(name, entry)| area(name, &[entry])).into())
        .unwrap();
    run.begin("o", None).unwrap();
    for (agent, area) in [("a", "sums"), ("b", "differences")] {
        run.begin(agent, Some(area)).unwrap();
        note(&run, agent, "idea", "text");
    }
    (test, run)
}

/// An accepted change can answer the question about another submission. Here, the agent is the
/// author of the rule now that it wants to remove. So the submission is checked again, and
/// nobody has to answer a question about a rule that is gone.
#[test]
fn accepting_looks_at_waiting_submissions_again() {
    let (test, run) = start_with_areas("waiting");
    let old = id(&run, "a", "shl_constant");
    note(&run, "a", "other", "text");
    let arguments = json!({ "replaces": [old], "note": "other" });
    let answer = call(&run, "a", "submit_change", arguments).unwrap();
    assert_eq!(answer["state"], "waits_for_orchestrator", "{answer}");
    let [waiting] = &questions(&run)[..] else {
        panic!("one question");
    };
    // `add_sub` is in the list of `a`, and makes it better.
    let new = DOUBLE.replace("double", "shl_constant");
    submit(&run, "a", &format!("{new}\n\n{ADD_SUB}"), json!([old])).unwrap();
    for question in questions(&run) {
        run.decide(question.question, true, "").unwrap();
    }
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    let open = |run: &Optimization| -> Vec<_> {
        let open = run.questions().unwrap().into_iter();
        open.map(|question| question.question).collect()
    };
    assert_eq!(open(&run), [waiting.question]);
    assert_eq!(accept(&run, "a", 2).unwrap()["is_accepted"], true);
    assert_eq!(open(&run), [0; 0]);
    work(&run);
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "refused", "{shown}");
    let why = shown["refused"][0].as_str().unwrap();
    assert!(why.contains("number 1 now"), "{why}");
    assert_eq!(accepted(&test.folder).1, 1);
}

/// Whoever wrote an accepted rule that fits no list may change it, also after a restart. So the
/// areas know every accepted rule, and only those.
#[test]
fn the_areas_know_who_wrote_an_accepted_rule() {
    let (test, run) = start_with_areas("authors");
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    run.decide(questions(&run)[0].question, true, "").unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    drop(run);

    let run = test.resume();
    let double = json!([{ "name": "double", "number": 1 }]);
    let other = submit(&run, "b", "", double.clone()).unwrap();
    assert_eq!(other["state"], "waits_for_orchestrator", "{other}");
    let author = submit(&run, "a", "", double).unwrap();
    assert_eq!(author["state"], "waits_for_proof", "{author}");
}

/// A wrong list of programs must not lead to changes that nobody has compared (Q437).
#[test]
fn without_groups_nothing_is_accepted() {
    let mut test = Test::new("no-groups");
    let list = &mut test.options.measuring.as_mut().unwrap().list;
    let groups = std::mem::take(&mut list.groups).into_iter();
    list.others.extend(groups.flat_map(|group| group.programs));
    let run = test.start();
    measured(&run, "a", ADD_SUB, json!([]));
    let answer = accept(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert_eq!(reasons(&test.folder).0, [Reason::NoMean]);
    assert_eq!(accepted(&test.folder), (vec![], 0));
}

#[test]
fn two_agents_accept_at_the_same_moment() {
    let test = Test::new("same-moment");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    measured(&run, "b", ADD_SUB, json!([]));
    // Good in both orders.
    together(&test, "double+add_sub", RUNS - 7, OTHERS);
    let (barrier, stop) = (Barrier::new(2), AtomicBool::new(false));
    let answers = thread::scope(|scope| {
        scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
        let answers = ["a", "b"].map(|agent| {
            let (run, barrier) = (&run, &barrier);
            scope.spawn(move || {
                barrier.wait();
                accept(run, agent, 1).unwrap()
            })
        });
        let answers = answers.map(|answer| answer.join().unwrap());
        stop.store(true, Ordering::Relaxed);
        answers
    });
    // One of them was measured again, on the rules of the other one.
    let compared = test.compared();
    assert_eq!(compared.len(), 3);
    assert_eq!(compared[2].version, 1);
    let again = answers.iter().filter(|a| a["measured"].is_object());
    assert_eq!(again.count(), 1, "{answers:?}");
    let count = answers.iter().filter(|a| a["is_accepted"] == true).count();
    assert_eq!((count, accepted(&test.folder).1), (2, 2), "{answers:?}");
}

/// The program can be killed after each line of the log. Then the rules are those that the log
/// has, no change comes twice, and the agent can accept what is left.
#[test]
fn accepting_continues_wherever_it_was_killed() {
    let test = Test::new("accept-killed");
    let run = test.start();
    measured(&run, "a", DOUBLE, json!([]));
    let steps = add_sub_steps();
    measured_in_steps(&run, "b", ADD_SUB, json!([]), Some(&steps));
    together(&test, "double+add_sub", RUNS - 7, OTHERS);
    let start = lines(&test.folder).len();
    accept(&run, "a", 1).unwrap();
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    drop(run);
    let end = lines(&test.folder).len();
    kill_after_each(&test, start..=end, |count| {
        let before = accepted(&test.folder);
        let run = test.resume();
        assert_eq!(accepted(&test.folder), before, "{count}");
        for (agent, name) in [("a", "double"), ("b", "add_sub")] {
            // The log says whether it happened before the program was killed.
            let is_in = accepted(&test.folder).0.contains(&name.into());
            let answer = accept_and_work(&run, agent, 1);
            match is_in {
                true => assert!(answer.unwrap_err().contains("accepted already"), "{count}"),
                false => assert_eq!(answer.unwrap()["is_accepted"], true, "{count}"),
            }
        }
        let names = ["double", "add_sub"].map(String::from);
        assert_eq!(accepted(&test.folder), (names.into(), 2), "{count}");
        // The steps came with the call, and every start needs them to prove the rule again.
        let after = rules_after(model("toymin"), &lines(&test.folder)).unwrap();
        for rule in after.iter().filter(|rule| rule.changed > 0) {
            let kept = rule.steps.as_ref().map(|kept| kept.text(model("toymin")));
            let expected = (rule.name == "add_sub").then(|| steps.split_once('\n').unwrap().1);
            assert_eq!(kept.is_some(), expected.is_some(), "{count}");
            assert!(
                kept.is_none_or(|kept| kept.contains("fact secret")),
                "{count}"
            );
        }
        assert_eq!(show(&run, "b", 1)["proofs"], steps, "{count}");
        assert_eq!(in_steps::facts(&run, "b"), [in_steps::true_fact("add_sub")]);
        // Never with the numbers that belong to other rules.
        let compared = test.compared();
        assert_eq!(compared.last().unwrap().version, 1, "{count}");
        let mut open = BTreeSet::new();
        for line in lines(&test.folder) {
            match line.event {
                Event::Called { .. } => _ = open.insert(line.number),
                Event::Answered { call, .. } => assert!(open.remove(&call), "{count}"),
                _ => {}
            }
        }
        assert!(open.is_empty(), "{count}: {open:?}");
    });
}

/// All that the agents can see of the accepted rules, the submissions and the areas, and the
/// open questions.
fn all_shown(run: &Optimization) -> Value {
    let mut all = vec![json!(run.rules().unwrap()), json!(run.questions().unwrap())];
    for agent in ["a", "b"] {
        for submission in [1, 2] {
            let arguments = json!({ "submission": submission });
            let mut shown = call(run, agent, "work_list", arguments);
            if let Ok(Value::Object(shown)) = &mut shown {
                // It depends on what the agent has heard before.
                shown.remove("news");
            }
            all.push(json!(shown));
        }
        all.push(call(run, agent, "list_areas", json!({})).unwrap());
        all.push(call(run, agent, "list_rules", json!({ "others": true })).unwrap());
    }
    json!(all)
}

/// The same with areas: after each line, everything ends as without a stop.
#[test]
fn nothing_shows_where_it_was_killed() {
    let (test, run) = start_with_areas("same-state");
    submit(&run, "a", DOUBLE, json!([])).unwrap();
    run.decide(questions(&run)[0].question, true, "").unwrap();
    finish(&run, "a", 1);
    measured(&run, "a", ADD_SUB, json!([]));
    together(&test, "double+add_sub", RUNS - 7, OTHERS);
    let start = lines(&test.folder).len();
    let go_on = |run: &Optimization| {
        for submission in [1, 2] {
            // An error if it is accepted already.
            let _ = accept_and_work(run, "a", submission);
        }
        // `double` is in no list, so its author matters.
        if call(run, "b", "work_list", json!({ "submission": 1 })).is_err() {
            let double = json!([{ "name": "double", "number": 1 }]);
            submit(run, "b", "", double).unwrap();
        }
        all_shown(run)
    };
    let expected = go_on(&run);
    assert_eq!(accepted(&test.folder).1, 2);
    drop(run);
    let run = test.resume();
    assert_eq!(all_shown(&run), expected);
    drop(run);
    let is_change = |line: &Line| matches!(line.event, Event::Changed(_));
    let last = lines(&test.folder).iter().rposition(is_change).unwrap();
    // Up to the answer that says that the last one is accepted.
    kill_after_each(&test, start..=last + 2, |count| {
        assert_eq!(go_on(&test.resume()), expected, "{count}");
    });
}

/// Q391: the agent has seen a worse result exactly if the log has the answer that shows it, which
/// is the one of `accept` or of `work_list`, and a later call of the agent. Otherwise it is shown
/// before it counts.
#[test]
fn a_result_is_seen_with_its_answer() {
    for looks in [false, true] {
        let test = Test::new("seen-with-answer");
        let mut run = test.start();
        measured(&run, "a", DOUBLE, json!([]));
        measured(&run, "b", ADD_SUB, json!([]));
        together(&test, "double+add_sub", RUNS - 5, OTHERS);
        accept(&run, "a", 1).unwrap();
        let start = lines(&test.folder).len();
        accept_and_work(&run, "b", 1).unwrap();
        if looks {
            drop(run);
            kill_after(&test, "\"renewed\"");
            run = test.resume();
            finish(&run, "b", 1);
        }
        assert_eq!(accept(&run, "b", 1).unwrap()["is_accepted"], true);
        drop(run);
        // How often it was not seen, seen, and accepted already.
        let mut counts = [0; 3];
        let end = lines(&test.folder).len();
        kill_after_each(&test, start..=end, |count| {
            let (mut shown, mut has_answer, mut is_seen) = (BTreeSet::new(), false, false);
            for line in lines(&test.folder).split_off(start) {
                match line.event {
                    Event::Optimization(OptimizationEvent::Shown { call, .. }) => {
                        shown.insert(call);
                    }
                    Event::Answered { call, .. } => has_answer |= shown.contains(&call),
                    Event::Called { .. } => is_seen |= has_answer,
                    _ => {}
                }
            }
            let is_in = accepted(&test.folder).0.contains(&"add_sub".into());
            let answer = accept_and_work(&test.resume(), "b", 1);
            if is_in {
                counts[2] += 1;
                assert!(answer.unwrap_err().contains("accepted already"), "{count}");
                return;
            }
            counts[usize::from(is_seen)] += 1;
            let answer = answer.unwrap();
            assert_eq!(answer["is_accepted"], is_seen, "{count}: {answer}");
            assert_eq!(answer["measured"].is_object(), !is_seen, "{count}");
        });
        assert!(counts.iter().all(|count| *count > 0), "{counts:?}");
    }
}

/// The process of `b` stops right after an answer, also at its normal end. Nobody made a call
/// after it, so the next process gets everything again, and only once.
#[test]
fn an_answer_counts_from_the_next_call_on() {
    let test = Test::new("just-before");
    let run = test.start();
    let refused = submit(&run, "b", WRONG, json!([])).unwrap();
    assert_eq!(refused["state"], "refused", "{refused}");
    assert_eq!(news(&run, "b"), [""; 0]);
    run.process_stopped("b").unwrap();
    let again = news(&run, "b");
    assert!(
        again.len() == 1 && again[0].contains("submission 1"),
        "{again:?}"
    );

    measured(&run, "a", DOUBLE, json!([]));
    measured(&run, "b", ADD_SUB, json!([]));
    together(&test, "double+add_sub", RUNS - 5, OTHERS);
    accept(&run, "a", 1).unwrap();
    // The news arrive only once, because `accept` is the next call after them. The numbers have
    // still arrived nowhere then.
    let measured = vec!["submission 2 is measured. `work_list` shows the result"];
    for expected in [measured, vec![]] {
        let answer = accept_and_work(&run, "b", 2).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        assert_eq!(news(&run, "b"), [""; 0]);
        run.process_stopped("b").unwrap();
        assert_eq!(news(&run, "b"), expected);
    }
    let answer = accept_and_work(&run, "b", 2).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    // The same process goes on, however long that takes.
    let waits = json!({ "submission": 2, "wait": true });
    call(&run, "b", "work_list", waits).unwrap();
    let answer = accept_and_work(&run, "b", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
}

/// Every process of `b` stops during its call, whose answer shows a worse result than the one
/// that `b` saw. So nobody has seen it, also after a restart.
#[test]
fn an_answer_to_a_stopped_process_shows_nothing() {
    for (name, looks) in [("ghost-accept", false), ("ghost-work-list", true)] {
        let test = Test::new(name);
        let run = test.start();
        measured(&run, "a", DOUBLE, json!([]));
        measured(&run, "b", ADD_SUB, json!([]));
        together(&test, "double+add_sub", RUNS - 5, OTHERS);
        accept(&run, "a", 1).unwrap();
        let has = |text: &str| {
            fs::read_to_string(log(&test.folder))
                .unwrap()
                .contains(text)
        };
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            let accepts = scope.spawn(|| accept(&run, "b", 1).unwrap());
            wait_for("the renewal", || has("\"renewed\""));
            run.process_stopped("b").unwrap();
            let look = || {
                let arguments = json!({ "submission": 1, "wait": true });
                call(&run, "b", "work_list", arguments).unwrap()
            };
            let shows = looks.then(|| {
                let shows = scope.spawn(look);
                wait_for("the call", || has("\"wait\":true"));
                run.process_stopped("b").unwrap();
                shows
            });
            scope.spawn(|| run.keep_working(|| stop.load(Ordering::Relaxed)).unwrap());
            let mut answers = vec![accepts.join().unwrap()];
            answers.extend(shows.map(|shows| shows.join().unwrap()));
            stop.store(true, Ordering::Relaxed);
            for answer in answers {
                assert!(answer["measured"]["totals"].is_array(), "{answer}");
            }
        });
        let expected = ["submission 1 is measured. `work_list` shows the result"];
        if !looks {
            assert_eq!(news(&run, "b"), expected);
        }
        drop(run);
        let run = test.resume();
        while run.work().unwrap() {}
        assert_eq!(news(&run, "b"), expected);
        let answer = accept_and_work(&run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], false, "{answer}");
        // This answer has shown it.
        let answer = accept_and_work(&run, "b", 1).unwrap();
        assert_eq!(answer["is_accepted"], true, "{answer}");
    }
}
