//! New rules of one idea with the same outermost operation are one question (Q523).
use std::{fs, time::Duration};

use harness::{
    Optimization, Settings,
    log::{Event, Line, OptimizationEvent},
};
use serde_json::{Value, json};

use super::{
    NAME, OR_SAME, RUN, XOR_XOR, area, areas,
    base::{small_base, try_resume_with},
    call,
    leading::{LEADING, begin, end, place, two_agents, wanted},
    lines, log, model, news, note, options, resume, settings, show, submit, with_agents, work,
};

/// Right rules for `xor`, which is in no area.
fn xors(names: &[&str]) -> String {
    let rules = names.iter().map(|name| XOR_XOR.replace("xor_xor", name));
    rules.collect::<Vec<_>>().join("\n\n")
}

/// The number of each question, and the names of its rules.
fn shown(questions: &Value) -> Vec<(u64, Vec<String>)> {
    let questions = questions.as_array().unwrap().iter();
    let questions = questions.map(|question| {
        let rules = question["rules"].as_array().unwrap().iter();
        let names = rules.map(|rule| rule.as_str().unwrap().split_whitespace().nth(1));
        let names = names.map(|name| name.unwrap().to_owned()).collect();
        (question["question"].as_u64().unwrap(), names)
    });
    questions.collect()
}

fn open(run: &Optimization) -> Vec<(u64, Vec<String>)> {
    let all = call(run, "o", "overview", json!({})).unwrap();
    shown(&all["open_questions"])
}

fn heard(run: &Optimization, agent: &str) -> Vec<(u64, Vec<String>)> {
    shown(&json!(run.news(agent, Duration::ZERO).unwrap()))
}

fn question(number: u64, names: &[&str]) -> (u64, Vec<String>) {
    (number, names.iter().map(ToString::to_string).collect())
}

const SIX: [&str; 6] = ["x1", "x2", "x3", "x4", "x5", "x6"];

#[test]
fn rules_with_one_operation_are_one_question() {
    let run = with_agents(model("toymin"), &small_base("one-question"));
    note(&run, "a", "idea", "text");
    // More rules than there can be questions.
    let rules = format!("{}\n\n{OR_SAME}", xors(&SIX));
    let answer = submit(&run, "a", &rules, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_orchestrator", "{answer}");
    let both = [question(1, &SIX), question(7, &["or_or"])];
    assert_eq!(heard(&run, "o"), both);
    assert_eq!(open(&run), both);

    // One more joins the first question, and the orchestrator does not hear that one again.
    submit(&run, "a", &xors(&["x7"]), json!([])).unwrap();
    assert_eq!(heard(&run, "o"), []);
    let mut seven = SIX.to_vec();
    seven.push("x7");
    assert_eq!(open(&run)[0], question(1, &seven));

    // A yes only holds for the text of the note that was seen.
    note(&run, "a", "idea", "another text");
    submit(&run, "a", &xors(&["x8"]), json!([])).unwrap();
    assert_eq!(heard(&run, "o"), [question(9, &["x8"])]);

    run.decide(1, true, "").unwrap();
    assert_eq!(
        news(&run, "a"),
        [
            "submission 1, in scope: `x1`, `x2`, `x3`, `x4`, `x5`, `x6`",
            "submission 2, in scope: `x7`",
        ]
    );
    let left = [question(7, &["or_or"]), question(9, &["x8"])];
    assert_eq!(open(&run), left);
    let error = run.decide(2, true, "").unwrap_err();
    assert!(error.contains("`overview` shows the open ones"), "{error}");
    run.decide(7, true, "").unwrap();
    run.decide(9, true, "").unwrap();
    work(&run);
    for submission in 1..=3 {
        assert_eq!(show(&run, "a", submission)["state"], "proved");
    }
}

/// The limit stays, and a rule for an open question is allowed at the limit.
#[test]
fn only_questions_count_for_the_limit() {
    let run = with_agents(model("toymin"), &small_base("question-limit"));
    let submit = |note: &str, rules: &str| {
        let arguments = json!({ "note": note, "rules": rules });
        let answer = call(&run, "a", "submit_change", arguments).unwrap();
        (answer["state"].clone(), answer["refused"].to_string())
    };
    let waits = (json!("waits_for_orchestrator"), "[]".to_owned());
    for number in 0..options().open_questions {
        let name = format!("idea{number}");
        note(&run, "a", &name, "text");
        assert_eq!(submit(&name, &xors(&SIX)), waits);
    }
    assert_eq!(submit("idea0", &xors(&["x7"])), waits);
    let (state, why) = submit("idea0", OR_SAME);
    assert_eq!(state, "refused");
    let expected = "answer 1 questions about this submission, and 5 of your questions";
    assert!(why.contains(expected), "{why}");
}

/// The first rule of a question can stop needing an answer while others still do.
#[test]
fn a_question_goes_on_without_its_first_rule() {
    let run = with_agents(model("toymin"), &small_base("first-gone"));
    note(&run, "a", "idea", "text");
    let first = format!("{}\n\n{OR_SAME}", xors(&["x1"]));
    submit(&run, "a", &first, json!([])).unwrap();
    submit(&run, "a", &xors(&["x2"]), json!([])).unwrap();
    assert_eq!(
        heard(&run, "o"),
        [question(1, &["x1", "x2"]), question(2, &["or_or"])]
    );
    // This refuses the whole first submission.
    run.decide(2, false, "").unwrap();
    assert_eq!(heard(&run, "o"), [question(3, &["x2"])]);
    run.decide(3, true, "").unwrap();
    work(&run);
    assert_eq!(show(&run, "a", 1)["state"], "refused");
    assert_eq!(show(&run, "a", 2)["state"], "proved");
}

/// The orchestrator answers a question of `overview` before it reads the news.
#[test]
fn a_question_comes_once_in_the_news() {
    let first = format!("{}\n\n{OR_SAME}", xors(&["x1"]));
    let change: [(&str, fn(&Optimization)); 2] = [
        ("news-once", |run| run.decide(2, false, "").unwrap()),
        ("news-once-areas", |run| {
            let mut areas = areas();
            areas[1] = area("shifts", &["(shl _ _)", "(or _ _)"]);
            run.change_areas(areas).unwrap();
        }),
    ];
    for (name, change) in change {
        let run = with_agents(model("toymin"), &small_base(name));
        note(&run, "a", "idea", "text");
        submit(&run, "a", &first, json!([])).unwrap();
        submit(&run, "a", &xors(&["x2"]), json!([])).unwrap();
        change(&run);
        assert_eq!(heard(&run, "o"), [question(3, &["x2"])], "{name}");
    }
}

/// Q425: also if each rule alone is short enough.
#[test]
fn rules_join_only_until_the_question_is_too_long() {
    let model = model("toymin");
    let folder = small_base("joined-too-long");
    drop(with_agents(model, &folder));
    let settings = Settings {
        shown_characters: 500,
        ..settings()
    };
    let run = try_resume_with(model, &folder, (RUN, NAME), (settings, options())).unwrap();
    note(&run, "a", "idea", "text");
    let answers = ["1", "2", "3", "4"].map(|number| {
        let name = format!("x{}{number}", "x".repeat(90));
        submit(&run, "a", &xors(&[&name]), json!([])).unwrap()
    });
    let states = answers
        .each_ref()
        .map(|answer| answer["state"].as_str().unwrap());
    assert_eq!(states[0], "waits_for_orchestrator");
    assert_eq!(states[3], "refused");
    let why = answers[3]["refused"].to_string();
    assert!(why.contains("It has all rules of the idea"), "{why}");
    let news = json!(run.news("o", Duration::ZERO).unwrap()).to_string();
    assert!(news.chars().count() <= 500, "{news}");
}

/// Q531: an idea can go to two agents in the next round. An answer holds only for the area that
/// the question names, and each agent hears only about its own rules.
#[test]
fn an_answer_holds_for_one_area() {
    let model = model("toymin");
    let (run, folder) = begin(model, "question-of-two");
    two_agents(&run);
    note(&run, "a", "idea", "text");
    let xor_or = "select xor_or\n  (xor (or $a $a) $b)\n  XOR rd=$dst ra=$a rb=$b";
    for rule in [XOR_XOR, xor_or] {
        submit(&run, "a", rule, json!([])).unwrap();
    }
    assert_eq!(open(&run), [question(1, &["xor_xor", "xor_or"])]);
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    for (group, name, list, agent) in [
        (
            2,
            "p",
            vec!["(xor (xor _ _) _)", "(xor (xor _ _) (or _ _))"],
            "c",
        ),
        (3, "q", vec!["(xor (or _ _) _)"], "d"),
    ] {
        call(&run, "o", "start_agent", wanted(name, &list)).unwrap();
        place(&run, group, name, agent);
    }
    let change = json!({ "areas": [
        { "name": "p", "list": ["(shl _ _)"] }, { "name": "q", "list": ["(shru _ _)"] },
    ] });
    call(&run, "o", "change_areas", change).unwrap();
    work(&run);
    let about = |run: &Optimization| {
        let all = json!(run.questions().unwrap());
        let all = all.as_array().unwrap().iter();
        let all = all.map(|one| ["agent", "area"].map(|key| one[key].as_str().unwrap().to_owned()));
        all.collect::<Vec<_>>()
    };
    assert_eq!(about(&run), [["c", "p"], ["d", "q"]]);
    let both = open(&run);
    assert_eq!([&both[0].1[..], &both[1].1], [["xor_xor"], ["xor_or"]]);
    for agent in ["c", "d"] {
        run.news(agent, Duration::ZERO).unwrap();
    }

    run.decide(both[0].0, true, "").unwrap();
    assert_eq!(news(&run, "c"), ["submission 1, in scope: `xor_xor`"]);
    assert_eq!(news(&run, "d"), [""; 0]);
    let check = |run: &Optimization, agent: &str| {
        work(run);
        assert_eq!(show(run, agent, 1)["state"], "proved");
        assert_eq!(show(run, "d", 1)["state"], "waits_for_orchestrator");
        assert_eq!(open(run), both[1..]);
    };
    check(&run, "c");
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    run.lead_with(LEADING);
    check(&run, "c");
    // Whoever works on the same area next keeps the answer.
    run.take_over("c", "e").unwrap();
    check(&run, "e");
    run.decide(both[1].0, false, "").unwrap();
    assert_eq!(
        news(&run, "d"),
        ["submission 1, outside of your area: `xor_or`"]
    );
    work(&run);
    assert_eq!(show(&run, "d", 1)["state"], "refused");
    assert_eq!(show(&run, "e", 1)["state"], "proved");
}

/// The next process and the next orchestrator get an open question once more, as one.
#[test]
fn a_question_stays_one_after_a_restart() {
    let model = model("toymin");
    let folder = small_base("question-restart");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    submit(&run, "a", &xors(&["x1", "x2"]), json!([])).unwrap();
    submit(&run, "a", &xors(&["x3"]), json!([])).unwrap();
    let all = [question(1, &["x1", "x2", "x3"])];
    assert_eq!(heard(&run, "o"), all);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    assert_eq!(heard(&run, "o"), all);
    assert_eq!(heard(&run, "o"), []);
    run.take_over("o", "p").unwrap();
    assert_eq!(heard(&run, "p"), all);
    run.decide(1, true, "").unwrap();
    work(&run);
    for submission in [1, 2] {
        assert_eq!(show(&run, "a", submission)["state"], "proved");
    }
    // The answer holds for whoever works on this area next (Q531).
    run.take_over("a", "c").unwrap();
    submit(&run, "c", &xors(&["x4"]), json!([])).unwrap();
    assert!(run.questions().unwrap().is_empty());
    work(&run);
    assert_eq!(show(&run, "c", 3)["state"], "proved");
}

/// Before Q523, the orchestrator saw each rule as a question of its own. So it could answer the
/// second one, and hear only some of those of one line.
#[test]
fn an_old_log_goes_on() {
    let model = model("toymin");
    let folder = small_base("old-questions");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let rules = format!("{}\n\n{OR_SAME}", xors(&["x1", "x2"]));
    submit(&run, "a", &rules, json!([])).unwrap();
    heard(&run, "o");
    heard(&run, "o");
    run.decide(2, true, "").unwrap();
    drop(run);
    let mut all = lines(&folder);
    let mut changed = 0;
    for line in &mut all {
        if let Event::Optimization(OptimizationEvent::Heard {
            agent, question, ..
        }) = &mut line.event
            && agent == "o"
        {
            *question = Some(2);
            changed += 1;
        }
    }
    assert_eq!(changed, 1);
    let text = |line: &Line| serde_json::to_string(line).unwrap() + "\n";
    fs::write(log(&folder), all.iter().map(text).collect::<String>()).unwrap();

    let run = resume(model, &folder, options()).unwrap();
    // The answer to the second one holds for both, and only the third one was not heard.
    assert_eq!(open(&run), [question(3, &["or_or"])]);
    assert_eq!(heard(&run, "o"), [question(3, &["or_or"])]);
    run.decide(3, true, "").unwrap();
    work(&run);
    assert_eq!(show(&run, "a", 1)["state"], "proved");
}
