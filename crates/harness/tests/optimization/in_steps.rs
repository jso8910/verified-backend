//! Submissions with steps for their proofs. Only their author sees the steps, and every proof
//! uses them.
use harness::{Settings, log, rules_after};

use super::{
    accepting::{accept, accept_and_work, measured_in_steps, together},
    base::one_start,
    leading::{LEADING, begin_with, end, place, two_agents, wait, wanted},
    measuring::{OTHERS, RUNS, SMALLER, Test},
    *,
};

/// What must never reach another agent: the names in a fact, its value in both notations, and
/// a comment.
const MARKS: [&str; 5] = ["secret", "hidden", "0xbeef", "48879", "remark"];
pub const TRUE: &str = "    (eq (add $hidden 0xbeef) (add 0xbeef $hidden))\n";
const FALSE: &str = "    (eq $hidden 0xbeef)\n";
/// True, but not found in a few seconds: it is about the factors of the prime 2^61 - 1.
const OPEN: &str = "    if (ne $hidden 0xbeef)\n    \
                    (eq (and (eq (mulhu $hidden $y) 0x1fffffff) (eq (mul $hidden $y) -1)) 0)\n";
const NOT_SHOWN: &str = "not shown";

/// Steps with one fact, for a rule that has `$a`.
pub fn steps(rule: &str, body: &str) -> String {
    format!("; a remark\nproof {rule}\n  fact secret $hidden $y\n{body}  use secret $a $a\n")
}

/// The facts that the agent can use, without the built-in ones.
pub fn facts(run: &Optimization, agent: &str) -> Vec<(String, String)> {
    let all = call(run, agent, "work_list", json!({ "facts": true })).unwrap();
    assert!(!all["built_in"].as_array().unwrap().is_empty());
    let proved = all["proved"].as_array().unwrap().iter();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    proved
        .map(|fact| (text(&fact["rule"]), text(&fact["text"])))
        .collect()
}

/// As [`facts`] shows [`TRUE`].
pub fn true_fact(rule: &str) -> (String, String) {
    let text = "  fact secret $hidden $y\n    (eq (add $hidden 48879) (add 48879 $hidden))";
    (rule.into(), text.into())
}

#[track_caller]
fn is_hidden(shown: &impl ToString) {
    let shown = shown.to_string();
    for mark in MARKS {
        assert!(!shown.contains(mark), "{mark} is in {shown}");
    }
}

/// No answer in the log to anybody else has a mark.
#[track_caller]
fn only_seen_by(folder: &Path, authors: &[&str]) {
    let mut callers = BTreeMap::new();
    for line in lines(folder) {
        match line.event {
            Event::Called { agent, .. } => _ = callers.insert(line.number, agent),
            Event::Answered { call, answer, .. } if !authors.contains(&&*callers[&call]) => {
                is_hidden(&json!(answer));
            }
            _ => {}
        }
    }
}

fn short() -> Settings {
    Settings {
        proof_limit: Duration::from_secs(2),
        ..settings()
    }
}

/// What the orchestrator and the agent of the report see of a submission.
fn overview(run: &Optimization, reader: &str, agent: &str, submission: u64) -> Value {
    let arguments = json!({ "agent": agent, "submission": submission });
    call(run, reader, "overview", arguments).unwrap()
}

/// Every way on which something about a submission reaches somebody else.
#[test]
fn nobody_else_sees_the_steps() {
    let model = model("toymin");
    let (run, folder) = begin_with(model, "hidden-steps", short());
    two_agents(&run);
    for agent in ["a", "b"] {
        note(&run, agent, "idea", "a note");
    }
    let none = json!([]);
    let submit_steps = |rules: &str, replaces: &Value, proofs: &str| {
        submit_in_steps(&run, "a", rules, replaces.clone(), proofs)
    };
    // Nobody else hears about what cannot be read.
    let broken = steps("add_sub", "    (eq $hidden 0xbeef\n");
    submit_steps(ADD_SUB, &none, &broken).unwrap_err();
    let other_rule = steps("secret", TRUE);
    let error = submit_steps(ADD_SUB, &none, &other_rule).unwrap_err();
    assert!(error.contains("secret"), "{error}");

    // Wrong, with a false fact, unknown and proved.
    submit_steps(WRONG, &none, &steps("wrong", TRUE)).unwrap();
    for body in [FALSE, OPEN, TRUE] {
        submit_steps(ADD_SUB, &none, &steps("add_sub", body)).unwrap();
        work(&run);
    }
    let states = ["refused", "refused", "refused", "proved"];
    for (number, state) in (1..).zip(states) {
        let (mine, other) = (show(&run, "a", number), overview(&run, "o", "a", number));
        assert_eq!(
            (&mine["state"], &other["state"]),
            (&json!(state), &json!(state))
        );
        assert!(
            mine["proofs"].as_str().unwrap().contains("remark"),
            "{mine}"
        );
        assert!(
            other["proofs"].as_str().unwrap().starts_with(NOT_SHOWN),
            "{other}"
        );
        // What is about the rule alone is there.
        assert_eq!(other["rules"], mine["rules"]);
    }
    let problem = |number: u64| {
        let shown = [show(&run, "a", number), overview(&run, "o", "a", number)];
        shown.map(|shown| shown["results"][0]["problem"].to_string())
    };
    let [mine, other] = problem(1);
    assert!(mine == other && mine.contains("\"wrong\""), "{mine}");
    for number in [2, 3] {
        let [mine, other] = problem(number);
        assert!(mine.contains("the fact `secret`"), "{mine}");
        assert!(other.contains(NOT_SHOWN), "{other}");
    }

    // All that the orchestrator is asked about.
    submit_steps(XOR_XOR, &none, &steps("xor_xor", TRUE)).unwrap();
    let old = json!([id(&run, "a", "or_constant")]);
    submit_steps(SUB_ADD, &old, &steps("sub_add", TRUE)).unwrap();
    let mut asked = vec![];
    while asked.len() < 2 {
        let new = wait(&run)["news"].as_array().unwrap().clone();
        assert!(!new.is_empty());
        asked.extend(new);
    }
    for question in &asked {
        let question = &question["question"];
        let answer = json!({ "question": question, "answer": "in_scope", "reason": "" });
        call(&run, "o", "decide", answer).unwrap();
    }
    work(&run);
    let refused = submit_steps(DOUBLE, &none, &steps("double", TRUE)).unwrap();
    assert_eq!(refused["state"], "refused", "{refused}");
    let number = refused["submission"].clone();
    let appeal = json!({ "about": "refused_idea", "submission": number, "text": "please" });
    call(&run, "a", "ask_orchestrator", appeal).unwrap();
    asked.extend(wait(&run)["news"].as_array().unwrap().clone());
    let about: Vec<_> = asked
        .iter()
        .map(|one| one["about"].as_str().unwrap())
        .collect();
    assert_eq!(about, ["new_rule", "old_rule", "refused_idea"]);
    assert!(
        asked.iter().all(|one| one.get("proofs").is_none()),
        "{asked:?}"
    );
    is_hidden(&json!(asked));

    // The other agent, whose own fact can have the same name.
    let all = call(&run, "b", "list_rules", json!({ "others": true })).unwrap();
    is_hidden(&all);
    show_nothing(&run, "b");
    assert_eq!(facts(&run, "b"), []);
    is_hidden(&json!(news(&run, "b")));
    // Each text once, and only what is proved.
    let proved = facts(&run, "a");
    assert_eq!(proved.len(), 1, "{proved:?}");
    assert_eq!(proved[0].1, true_fact("").1);

    // Whoever takes over has everything.
    let before = show(&run, "a", 4);
    run.take_over("a", "c").unwrap();
    news(&run, "c");
    assert_eq!(show(&run, "c", 4)["proofs"], before["proofs"]);
    assert_eq!(facts(&run, "c"), proved);
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_run", json!({ "note": "n" })).unwrap();
    drop(run);
    let resume = || {
        let _starting = one_start();
        let finished = folder.join("rules");
        Optimization::resume(model, &folder, (RUN, NAME), &finished, short(), options()).unwrap()
    };
    let run = resume();
    run.begin_report("r").unwrap();
    is_hidden(&call(&run, "r", "overview", json!({})).unwrap());
    for number in 1..=7 {
        let shown = overview(&run, "r", "c", number);
        assert!(
            shown["proofs"].as_str().unwrap().starts_with(NOT_SHOWN),
            "{shown}"
        );
    }
    only_seen_by(&folder, &["a", "c"]);
}

fn show_nothing(run: &Optimization, agent: &str) {
    let error = call(run, agent, "work_list", json!({ "submission": 1 })).unwrap_err();
    assert!(error.contains("no submission 1"), "{error}");
}

/// The other way round, a submission without steps does not look as if it had some.
#[test]
fn a_submission_without_steps_says_nothing_about_them() {
    let model = model("toymin");
    let folder = small_base("no-steps");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    submit_in_steps(&run, "a", SUB_ADD, json!([]), "").unwrap();
    for (number, expected) in [(1, Value::Null), (2, json!(""))] {
        assert_eq!(show(&run, "a", number)["proofs"], expected);
        assert_eq!(overview(&run, "o", "a", number)["proofs"], Value::Null);
    }
}

/// Every proof needs the steps, no steps make a wrong rule right, and only facts that are proved
/// for sure are in the list.
#[test]
fn the_proof_uses_the_steps() {
    let model = model("toymin");
    let folder = small_base("uses-steps");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let result = |rules: &str, proofs: &str| {
        let answer = submit_in_steps(&run, "a", rules, json!([]), proofs).unwrap();
        let number = answer["submission"].as_u64().unwrap();
        // The list has no fact that nobody has proved yet.
        let before = facts(&run, "a");
        work(&run);
        let shown = show(&run, "a", number);
        (shown, before, facts(&run, "a"))
    };
    let two = "proof add_sub\n  fact first $x\n    (eq $x (or $x $x))\n  \
               fact second $x\n    (eq $x 0xbeef)\n  use first $a\n  use second $a\n";
    let (shown, before, after) = result(ADD_SUB, two);
    assert_eq!(shown["state"], "refused", "{shown}");
    let problem = shown["results"][0]["problem"].to_string();
    assert!(
        problem.contains("the fact `second`: it is wrong"),
        "{problem}"
    );
    assert!(!problem.contains("\"wrong\""), "{problem}");
    assert!(before.is_empty());
    assert!(
        after.len() == 1 && after[0].1.contains("fact first"),
        "{after:?}"
    );

    // Random inputs find the first one, and only the proof finds the second one.
    for (rules, name) in [(WRONG, "wrong"), (RARE, "rare")] {
        let (shown, ..) = result(rules, &steps(name, TRUE));
        assert_eq!(shown["state"], "refused", "{shown}");
        assert!(
            shown["results"][0]["problem"]["wrong"].is_string(),
            "{shown}"
        );
    }
    let (shown, before, after) = result(ADD_SUB, &steps("add_sub", TRUE));
    assert_eq!(shown["state"], "proved", "{shown}");
    assert!(!before.contains(&true_fact("add_sub")), "{before:?}");
    // The newest one is the first.
    assert_eq!(after[0], true_fact("add_sub"));
}

/// Such a submission gets no number, and the log has the reason.
#[test]
fn steps_that_fit_no_rule_or_no_limit_are_refused() {
    let model = model("toymin");
    let good = steps("add_sub", TRUE);
    let settings = Settings {
        rule_steps: 2,
        rule_steps_bytes: 200,
        submission_bytes: 600,
        ..base::settings()
    };
    let (run, folder) = begin_with(model, "refused-steps", settings);
    two_agents(&run);
    note(&run, "a", "idea", "text");
    let submit = |proofs: &str| submit_in_steps(&run, "a", ADD_SUB, json!([]), proofs);
    let more = "  use secret $b $b\n";
    let nested = (0..20).fold("$hidden".to_owned(), |inner, _| format!("(or 0 {inner})"));
    let long = format!("    (eq $hidden {nested})\n");
    for (proofs, expected, reason, limit) in [
        (
            steps("sub_add", TRUE),
            "there is no rule with this name in `rules`",
            Reason::Format,
            None,
        ),
        (
            good.repeat(2),
            "two proofs are for add_sub",
            Reason::Format,
            None,
        ),
        (
            good.replace("  use", "  uses"),
            "`proofs`: line",
            Reason::Format,
            None,
        ),
        (
            "  use secret $a\n".into(),
            "`proofs`: line 1",
            Reason::Format,
            None,
        ),
        (
            format!("{good}{more}"),
            "3 steps",
            Reason::Limit,
            Some(Limit::RuleSteps),
        ),
        (
            steps("add_sub", &long),
            "bytes, and at most ",
            Reason::Limit,
            Some(Limit::RuleStepsBytes),
        ),
        (
            format!("{good}; {}", "x".repeat(600)),
            "at most 600",
            Reason::Limit,
            Some(Limit::SubmissionBytes),
        ),
    ] {
        let error = submit(&proofs).unwrap_err();
        assert!(error.contains(expected), "{error}\nhas no\n{expected}");
        assert_eq!(reasons(&folder), (vec![reason], limit), "{error}");
    }
    let is_submitted =
        |event: &OptimizationEvent| matches!(event, OptimizationEvent::Submitted { .. });
    assert!(!happened(&folder).iter().any(is_submitted));
    // They are in the log, but nobody else hears of them.
    call(&run, "o", "overview", json!({})).unwrap();
    only_seen_by(&folder, &["a"]);
    assert_eq!(submit(&good).unwrap()["submission"], 1);
}

/// Q391 and the steps: an idea takes only its own ones along.
#[test]
fn an_idea_of_a_later_round_has_only_its_steps() {
    let model = model("toymin");
    let (run, folder) = begin_with(model, "steps-of-an-idea", base::settings());
    two_agents(&run);
    note(&run, "a", "idea", "the note of a");
    submit_in_steps(&run, "a", ADD_SUB, json!([]), &steps("add_sub", TRUE)).unwrap();
    work(&run);
    assert_eq!(facts(&run, "a"), [true_fact("add_sub")]);
    let mine = "proof xor_xor\n  fact mine $x\n    (eq $x $x)\n  use mine $a\n";
    submit_in_steps(&run, "a", XOR_XOR, json!([]), mine).unwrap();
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    call(&run, "o", "start_agent", wanted("xors", &["(xor _ _)"])).unwrap();
    place(&run, 2, "xors", "d");
    let check = |run: &Optimization, agent: &str, is_proved: bool| {
        assert_eq!(show(run, agent, 1)["proofs"], mine);
        let expected = is_proved.then(|| {
            (
                "xor_xor".to_owned(),
                "  fact mine $x\n    (eq $x $x)".to_owned(),
            )
        });
        assert_eq!(facts(run, agent), Vec::from_iter(expected));
        let other = overview(run, "o", agent, 1);
        assert!(
            other["proofs"].as_str().unwrap().starts_with(NOT_SHOWN),
            "{other}"
        );
    };
    check(&run, "d", false);
    work(&run);
    check(&run, "d", true);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    check(&run, "d", true);
    run.take_over("d", "e").unwrap();
    check(&run, "e", true);
    only_seen_by(&folder, &["a"]);
}

/// What the log has of the steps of the accepted rule `double`, and the facts that the last start proved for it.
fn accepted_steps(test: &Test) -> (Option<String>, Vec<String>) {
    let model = model("toymin");
    let lines = lines(&test.folder);
    let mut rules = rules_after(model, &lines).unwrap().into_iter();
    let rule = rules.find(|rule| rule.name == "double").unwrap();
    // The log also has the method that proved a fact.
    let text = |steps: rules::steps::Proof| steps.text(model).replace("    with bits\n", "");
    let steps = rule.steps.map(text);
    let proofs = lines.iter().rev().find_map(|line| match &line.event {
        Event::Continued { questions, .. } => {
            questions.proofs.iter().find(|proof| proof.rule == "double")
        }
        _ => None,
    });
    let facts = proofs.into_iter().flat_map(log::Proof::proved_facts);
    (steps, facts.map(ToOwned::to_owned).collect())
}

/// A new version of a rule has the steps that came with it, and none if there were none.
#[test]
fn a_new_version_has_only_its_own_steps() {
    let test = Test::new("versions-in-steps");
    let mut run = test.start();
    together(&test, "double+add_sub", RUNS - 5, OTHERS);
    let own =
        |name: &str| format!("proof double\n  fact {name} $x\n    (eq $x $x)\n  use {name} $a\n");
    let versions = [
        (DOUBLE.to_owned(), Some("first")),
        (format!("{DOUBLE}\n\n{ADD_SUB}"), None),
        (format!("{DOUBLE}\n\n{SMALLER}"), Some("third")),
    ];
    for (index, (rules, name)) in versions.into_iter().enumerate() {
        let replaced = match index {
            0 => json!([]),
            _ => json!([id(&run, "a", "double")]),
        };
        if index == 2 {
            together(&test, "add_sub+smaller", RUNS - 6, OTHERS);
        }
        let proofs = name.map(own);
        let number = measured_in_steps(&run, "a", &rules, replaced, proofs.as_deref());
        let answer = accept(&run, "a", number).unwrap();
        assert_eq!(answer["is_accepted"], true, "{answer}");
        drop(run);
        run = test.resume();
        // The start has proved it again, with exactly these steps.
        let (steps, facts) = accepted_steps(&test);
        assert_eq!(steps, proofs);
        assert_eq!(facts, Vec::from_iter(name));
        assert_eq!(show(&run, "a", number)["state"], "accepted");
    }
    // Neither the text of the rule nor an error about it says anything about steps.
    let listed = call(&run, "b", "list_rules", json!({ "others": true })).unwrap();
    let outdated = json!([{ "name": "double", "number": 1 }]);
    let error = submit(&run, "b", SUB_ADD, outdated).unwrap_err();
    assert!(error.contains("number 3 now"), "{error}");
    let refused = accept_and_work(&run, "b", 1).unwrap_err();
    for text in [listed.to_string(), error, refused] {
        assert!(!text.contains("proof") && !text.contains("third"), "{text}");
    }
}
