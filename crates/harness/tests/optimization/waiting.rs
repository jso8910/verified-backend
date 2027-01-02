//! Submissions that wait because their rules are not cheaper, or because nobody knows.
use harness::{Idea, Leading, log::Progress};

use super::{
    accepting::{accept, accept_and_work, start_with_areas, together},
    leading::{LEADING, end, place, wanted},
    measuring::{OTHERS, RUNS, Test, finish},
    *,
};

/// Two instructions before, none after.
const CANCEL: &str = "combine cancel\n  (add (sub $a $b) $b)\n  $a";
/// Not cheaper if both numbers fit into an instruction and their sum does not.
const SUMS: &str = "combine sums\n  (add (add $a #c) #d)\n  (add $a #(c + d))";
/// One instruction on both sides.
const SWAPPED: &str = "combine swapped\n  (add $a $b)\n  (add $b $a)";
/// Wrong for almost all values, so the random inputs find it.
const FALSE: &str = "combine false\n  (sub $a $b)\n  (sub $b $a)";

/// Wrong, so it is refused at once.
const WRONG_SUB: &str = "select wrong\n  (sub (add $a $b) $b)\n  MOV rd=$dst ra=$b";

/// How often the log says that a submission waits.
fn waits(folder: &Path) -> usize {
    let moves = happened(folder).into_iter().filter(|event| {
        matches!(
            event,
            OptimizationEvent::Moved {
                to: Progress::Waiting { .. },
                ..
            }
        )
    });
    moves.count()
}

fn asked_proofs(folder: &Path) -> usize {
    let events = happened(folder).into_iter();
    let asked = events.map(|event| match event {
        OptimizationEvent::Moved { questions, .. } => questions.proofs.len(),
        _ => 0,
    });
    asked.sum()
}

/// Q622: nobody knows whether these two end. Only a circle is a reason against a submission.
#[test]
fn rewrites_that_nobody_can_follow_get_a_warning() {
    let test = Test::new("unfollowed");
    let run = test.start();
    let [one, two] = [("one", 1), ("two", 2)].map(|(name, number)| {
        format!(
            "rewrite {name}\n  (rotl (xor $a $b) $c)\n  \
             (rotl (xor (xor $a {number}) (xor $b {number})) $c)"
        )
    });
    let both = format!("{one}\n\n{two}");
    let answer = submit(&run, "a", &both, json!([])).unwrap();
    assert_ne!(answer["state"], "refused", "{answer}");
    let warnings = |answer: &Value| -> Vec<_> {
        let all = answer["warnings"].as_array().unwrap().iter();
        let is_it = |warning: &&Value| {
            let text = warning["text"].as_str().unwrap();
            text.starts_with("the tool gave up")
        };
        let rules = all.filter(is_it).map(|warning| warning["rule"].clone());
        rules.collect()
    };
    assert_eq!(warnings(&answer), ["one", "two"], "{answer}");
    assert_eq!(warnings(&show(&run, "a", 1)), ["one", "two"]);

    let same = "rewrite same\n  (rotr $a #c)\n  (rotr $a #c)";
    let answer = submit(&run, "a", &format!("{both}\n\n{same}"), json!([])).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    assert_eq!(answer.get("warnings"), None, "{answer}");
}

/// LLVM replaces `rotl` if no rule covers it for any registers (Q592). This refuses nothing.
#[test]
fn a_rule_that_the_compiler_can_never_use_gets_a_warning() {
    const ROTATE_8: &str = "rewrite rotate_8\n  (rotl $a 8)\n  (or (shl $a 8) (shru $a 24))";
    const ROTATE: &str = "rewrite rotate\n  (rotl $a $b)\n  \
                          (or (shl $a (and $b 31)) (shru (shru $a 1) (xor (and $b 31) 31)))";
    let test = Test::new("never-used");
    together(&test, "rotate", RUNS - 5, OTHERS);
    let run = test.start();
    let answer = submit(&run, "a", ROTATE_8, json!([])).unwrap();
    let warning = &answer["warnings"][0];
    assert_eq!(warning["rule"], "rotate_8", "{answer}");
    let text = warning["text"].as_str().unwrap();
    assert!(text.contains("LLVM replaces `rotl`"), "{text}");
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    assert_eq!(shown["warnings"][0], *warning);

    // With the other rule in the same submission, and then also for the first one.
    let both = format!("{}\n\n{ROTATE}", ROTATE_8.replace("rotate_8", "again"));
    let answer = submit(&run, "a", &both, json!([])).unwrap();
    assert_eq!(answer.get("warnings"), None, "{answer}");
    finish(&run, "a", 2);
    let answer = accept_and_work(&run, "a", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert_eq!(show(&run, "a", 1).get("warnings"), None);

    // The reason why a `combine` rule waits says the same.
    let eight = "combine eight\n  (rotr $a 8)\n  (rotl $a 24)";
    let answer = submit(&run, "a", eight, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    assert_eq!(answer.get("warnings"), None, "{answer}");
}

#[test]
fn a_wrong_combine_rule_is_refused_before_its_costs() {
    let model = model("toymin");
    let folder = small_base("waiting-wrong");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let answer = submit(&run, "a", FALSE, json!([])).unwrap();
    assert_eq!(answer["state"], "refused", "{answer}");
    assert_eq!(waits(&folder), 0);
}

/// The proof comes after the costs, and only for a rule that is cheaper for all its constants.
#[test]
fn a_cheaper_combine_rule_is_proved() {
    let model = model("toymin");
    let folder = small_base("waiting-cheaper");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let answer = submit(&run, "a", CANCEL, json!([])).unwrap();
    assert_eq!(answer.get("not_worthwhile"), None, "{answer}");
    work(&run);
    let shown = show(&run, "a", 1);
    assert_eq!(shown["state"], "proved", "{shown}");
    assert_eq!(waits(&folder), 0);

    let answer = submit(&run, "a", SUMS, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let why = answer["not_worthwhile"][0].as_str().unwrap();
    assert!(why.contains("`sums` waits without a proof"), "{why}");
    assert!(why.contains("cheaper only for some"), "{why}");
    let (cheaper, others) = why.split_once("Not cheaper, for example:").unwrap();
    let costs = |cycles| format!("replacement: {cycles} cycles and {} bytes", 4 * cycles);
    let small = "Pattern: 2 cycles and 8 bytes";
    assert!(cheaper.contains(&format!("{small}, {}", costs(1))), "{why}");
    assert!(others.contains(&format!("{small}, {}", costs(3))), "{why}");
    assert!(others.contains("c = ") && others.contains("d = "), "{why}");

    // With the condition that the answer asks for.
    let narrow = SUMS.replace("#d)\n", "#d)\n  if c + d >= -0x8000 && c + d < 0x8000\n");
    submit(&run, "a", &narrow, json!([])).unwrap();
    work(&run);
    let shown = show(&run, "a", 3);
    assert_eq!(shown["state"], "proved", "{shown}");
}

/// That is neither a proof nor a refusal.
#[test]
fn a_combine_rule_that_is_not_cheaper_waits_without_a_proof() {
    let model = model("toymin");
    let folder = small_base("waiting-not-cheaper");
    let run = with_agents(model, &folder);
    let rules = run.rules().unwrap();
    note(&run, "a", "idea", "a secret plan");
    // Together with a selection rule that would go on alone.
    let both = format!("{ADD_SUB}\n\n{SWAPPED}");
    let answer = submit(&run, "a", &both, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let why = answer["not_worthwhile"].as_array().unwrap();
    assert_eq!(why.len(), 1, "{answer}");
    let why = why[0].as_str().unwrap();
    assert!(why.contains("`swapped` waits without a proof, because it is not cheaper"));
    let costs = "Pattern: 1 cycles and 4 bytes, replacement: 1 cycles and 4 bytes";
    assert!(why.ends_with(costs), "{why}");
    let asked = asked_proofs(&folder);
    work(&run);
    assert_eq!(show(&run, "a", 1)["state"], "not_worthwhile_yet");
    assert_eq!(asked_proofs(&folder), asked, "nothing asks for a proof");

    let error = call(&run, "a", "accept", json!({ "submission": 1 })).unwrap_err();
    assert!(!error.is_empty());
    assert_eq!(run.rules().unwrap(), rules);

    // Nobody else hears of it.
    for tool in ["work_list", "list_rules", "read_notes"] {
        let arguments = match tool {
            "list_rules" => json!({ "others": true }),
            _ => json!({}),
        };
        let seen = call(&run, "b", tool, arguments).unwrap().to_string();
        assert!(!seen.contains("swapped"), "{tool}: {seen}");
        assert!(!seen.contains("secret"), "{tool}: {seen}");
    }

    // It does not count as unfinished, so the agent can go on.
    for number in 2..=4 {
        let rules = SWAPPED.replace("swapped", &format!("swapped{number}"));
        let answer = submit(&run, "a", &rules, json!([])).unwrap();
        assert_eq!(answer["submission"], number, "{answer}");
        assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    }

    // After a restart, the costs are compared again, and the same answer is no new line.
    let lines = waits(&folder);
    assert_eq!(lines, 4);
    drop(run);
    let run = resume(model, &folder, options()).unwrap();
    work(&run);
    for number in 1..=4 {
        assert_eq!(show(&run, "a", number)["state"], "not_worthwhile_yet");
    }
    assert_eq!(waits(&folder), lines);
    assert_eq!(run.rules().unwrap(), rules);

    // The round ends, and it is still kept as waiting, not as refused.
    run.end_round().unwrap();
    let whole = call(
        &run,
        "o",
        "overview",
        json!({ "agent": "a", "submission": 1 }),
    )
    .unwrap();
    assert!(whole.to_string().contains("not_worthwhile_yet"), "{whole}");
}

/// Three instructions for one addition.
const LONG: &str = "select long\n  (add $a $b)\n  SUB rd=$u ra=$a rb=$a\n  \
                    ADD rd=$t ra=$a rb=$b\n  MOV rd=$dst ra=$t";

/// A `select` rule waits only if it is worse for all of its constants, and never at the same cost.
#[test]
fn a_select_rule_waits_only_if_it_always_costs_more() {
    let model = model("toymin");
    let folder = small_base("waiting-select");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let answer = submit(&run, "a", LONG, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let why = answer["not_worthwhile"][0].as_str().unwrap();
    let start = "`long` waits without a proof, because the other rules already do the same";
    assert!(why.starts_with(start), "{why}");
    assert!(
        why.contains(
            "Other rules: 1 cycles, 0 overwritten operands, 0 additional registers, 4 bytes"
        ),
        "{why}"
    );
    assert!(why.contains("This rule: 3 cycles"), "{why}");

    // The other rules need as much, or more for large numbers only.
    let same = "select same\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
    let partly = "select partly\n  (add (add $a $b) #c)\n  if c >= -0x8000 && c < 0x8000\n  \
                  ADD rd=$t ra=$a rb=$b\n  ADDI rd=$dst ra=$t imm=c";
    for (number, rule) in [(2, same), (3, partly)] {
        submit(&run, "a", rule, json!([])).unwrap();
        work(&run);
        let shown = show(&run, "a", number);
        assert_eq!(shown["state"], "proved", "{shown}");
    }
}

/// Prices in logs did not always have the number of overwritten operands. It counts as 0.
#[test]
fn an_older_log_without_overwritten_operands_still_replays() {
    let model = model("toymin");
    let folder = small_base("waiting-older");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let answer = submit(&run, "a", LONG, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let before = show(&run, "a", 1);
    drop(run);

    let text = fs::read_to_string(log(&folder)).unwrap();
    let number = "\"overwritten\":0,";
    // Both prices of the one example.
    assert_eq!(text.matches(number).count(), 2, "{text}");
    fs::write(log(&folder), text.replace(number, "")).unwrap();

    let run = resume(model, &folder, options()).unwrap();
    assert_eq!(show(&run, "a", 1), before);
    work(&run);
    assert_eq!(show(&run, "a", 1), before);
    // The costs are compared again, and are the same.
    assert_eq!(waits(&folder), 1);
}

/// It costs more than `add` for all constants, but `add` is gone afterwards.
#[test]
fn removed_rules_do_not_count_for_the_costs() {
    let folder = small_base("waiting-removed");
    let run = with_agents(model("toymin"), &folder);
    note(&run, "a", "idea", "text");
    let old = id(&run, "a", "add");
    let answer = submit(&run, "a", LONG, json!([old])).unwrap();
    assert_eq!(answer["state"], "waits_for_proof", "{answer}");
    assert_eq!(waits(&folder), 0);
}

/// Three instructions on both sides, until `ADD_SUB` covers a part of the second one.
const REGROUPED: &str = "combine regrouped\n  (sub (sub $a $b) (sub $c $b))\n  \
                         (sub $a (add (sub $c $b) $b))";

/// Another change makes a waiting rule worthwhile. Then it is proved, but not measured by itself.
#[test]
fn a_rule_that_becomes_worthwhile_is_proved() {
    let (test, run) = start_with_areas("waking");
    together(&test, "add_sub", RUNS - 5, OTHERS);
    together(&test, "add_sub+regrouped", RUNS - 6, OTHERS);
    let answer = submit(&run, "b", REGROUPED, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    // The answer said already that it waits.
    assert_eq!(news(&run, "b"), [""; 0]);
    // After a restart, nobody looks at it before the rules change.
    drop(run);
    let run = test.resume();
    let before = asked_proofs(&test.folder);
    let answer = accept_and_work(&run, "a", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert!(!answer.to_string().contains("regrouped"), "{answer}");

    work(&run);
    // The one of `a` is proved again too, because of the restart.
    assert_eq!(asked_proofs(&test.folder), before + 2);
    // Before `work_list`, which says it too.
    let [heard] = &news(&run, "b")[..] else {
        panic!("one piece of news");
    };
    assert!(
        heard.contains("does not have to wait") && heard.contains("call `accept`"),
        "{heard}"
    );
    let heard = news(&run, "o").concat();
    assert!(heard.contains("Submission 1 of `b`"), "{heard}");
    assert!(heard.contains("waited because of its costs"), "{heard}");
    assert!(!news(&run, "a").concat().contains("waited"));
    let shown = show(&run, "b", 1);
    assert_eq!(shown["state"], "proved", "{shown}");
    assert_eq!(
        test.compared().len(),
        1,
        "nobody has asked for a measurement"
    );
}

/// Four instructions. The other rules need five, or three with `SUB_ADD`.
const FOUR: &str = "select four\n  (add (sub (add $a $b) $b) (sub (add $c $b) $b))\n  \
                    MOV rd=$t ra=$a\n  MOV rd=$u ra=$c\n  ADD rd=$v ra=$t rb=$u\n  \
                    MOV rd=$dst ra=$v";

/// Another change makes it wait only after `submit_change` has answered.
#[test]
fn an_agent_hears_that_its_submission_waits_later() {
    let test = Test::new("waits-later");
    let run = test.start();
    together(&test, "sub_add", RUNS - 3, OTHERS);
    submit(&run, "a", SUB_ADD, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    let answer = submit(&run, "b", FOUR, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_proof", "{answer}");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    work(&run);
    let [heard] = &news(&run, "b")[..] else {
        panic!("one piece of news");
    };
    for part in [
        "submission 1 waits",
        "Nothing of it is proved",
        "Other rules: 3 cycles",
        "This rule: 4 cycles",
    ] {
        assert!(heard.contains(part), "{heard}");
    }
    assert_eq!(news(&run, "b"), [""; 0]);
    assert_eq!(show(&run, "b", 1)["state"], "not_worthwhile_yet");
}

/// Only `accept` starts the measurement of a rule that has waited. It is refused once with the
/// numbers, because the agent has seen none.
#[test]
fn accept_measures_a_rule_that_has_waited() {
    let test = Test::new("asked");
    let run = test.start();
    together(&test, "sub_add", RUNS - 3, OTHERS);
    together(&test, "or_or", RUNS - 4, OTHERS);
    together(&test, "or_or+four", RUNS - 5, OTHERS);
    submit(&run, "a", SUB_ADD, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(accept_and_work(&run, "a", 1).unwrap()["is_accepted"], true);
    let answer = submit(&run, "b", FOUR, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let error = accept_and_work(&run, "b", 1).unwrap_err();
    assert!(error.contains("Submission 1 waits"), "{error}");

    // Without `SUB_ADD`, it is the best one.
    let old = id(&run, "a", "sub_add");
    submit(&run, "a", OR_SAME, json!([old])).unwrap();
    assert_eq!(finish(&run, "a", 2)["state"], "measured");
    let answer = accept_and_work(&run, "a", 2).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    work(&run);
    let heard = news(&run, "b").concat();
    assert!(heard.contains("call `accept`"), "{heard}");
    assert_eq!(show(&run, "b", 1)["state"], "proved");
    assert_eq!(
        test.compared().len(),
        2,
        "nobody has asked for the third one"
    );

    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], false, "{answer}");
    assert!(answer["measured"].is_object(), "{answer}");
    let why = answer["why"].as_str().unwrap();
    assert!(
        why.contains("You have not seen the current result"),
        "{why}"
    );
    assert_eq!(test.compared().len(), 3);
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    assert_eq!(test.compared().len(), 3);
    assert_eq!(id(&run, "b", "four")["number"], 3);
}

/// Enough for the tests with three rounds.
const ROUNDS: Leading = Leading {
    rounds: 3,
    agents_in_a_round: 4,
    ..LEADING
};

/// Agents `a` and `b` for `add` and `sub`. The submission of `b` waits. It becomes worthwhile
/// with `add_sub`.
fn in_a_round(name: &str, rules: &str) -> (Test, Optimization<'static>) {
    let mut test = Test::new(name);
    test.options.has_areas = true;
    together(&test, "add_sub", RUNS - 5, OTHERS);
    let run = test.try_start().unwrap();
    run.lead_with(ROUNDS);
    run.budget_is(37, true);
    run.begin("o", None).unwrap();
    begin_area(&run, 0, "sums", "(add _ _)", "a");
    begin_area(&run, 1, "differences", "(sub _ _)", "b");
    note(&run, "b", "idea", "why it helps");
    let answer = submit(&run, "b", rules, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    (test, run)
}

/// The same, and then their round ends.
fn after_a_round(name: &str, rules: &str) -> (Test, Optimization<'static>) {
    let (test, run) = in_a_round(name, rules);
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    news(&run, "o");
    (test, run)
}

fn begin_area(run: &Optimization, group: usize, area: &str, entry: &str, agent: &str) {
    call(run, "o", "start_agent", wanted(area, &[entry])).unwrap();
    place(run, group, area, agent);
    note(run, agent, "idea", "text");
}

/// The state of the first submission of `b`, whoever has it now.
fn state_of_the_idea(run: &Optimization) -> Value {
    let all = call(run, "o", "overview", json!({})).unwrap();
    let all = all["submissions"].as_array().unwrap();
    let is_it = |one: &&Value| one["agent"] == "b" || one["first_agent"] == "b";
    all.iter().find(is_it).unwrap()["state"].clone()
}

/// The agent that works on its area gets it when it becomes worthwhile, and not before.
#[test]
fn a_submission_that_waits_goes_on_after_its_round() {
    let (test, run) = after_a_round("after-its-round", REGROUPED);
    for (group, area, entry, agent) in [
        (2, "more", "(add _ _)", "c"),
        (3, "others", "(sub _ _)", "d"),
        (4, "shifts", "(shl _ _)", "e"),
    ] {
        begin_area(&run, group, area, entry, agent);
    }
    // So the idea is the second submission of `d`.
    submit(&run, "d", WRONG_SUB, json!([])).unwrap();
    drop(run);
    let run = test.resume();
    run.lead_with(ROUNDS);
    work(&run);
    assert_eq!(state_of_the_idea(&run), "not_worthwhile_yet");
    assert_eq!(run.ideas("d").unwrap(), []);
    assert!(!news(&run, "d").concat().contains("idea"));

    submit(&run, "c", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "c", 1)["state"], "measured");
    assert_eq!(accept_and_work(&run, "c", 1).unwrap()["is_accepted"], true);
    work(&run);
    // `work_list` shows the submission too, and does not replace the message. Then the program
    // is killed before the agent goes on.
    let shown = show(&run, "d", 2);
    assert_eq!(shown["state"], "proved", "{shown}");
    assert_eq!(shown["note"]["text"], "why it helps", "{shown}");
    assert!(shown["rules"].as_str().unwrap().contains("regrouped"));
    drop(run);
    let run = test.resume();
    run.lead_with(ROUNDS);
    run.process_stopped("d", false).unwrap();
    work(&run);
    let handed = |news: Vec<String>| {
        let is_it = |text: &&String| text.contains("submission 2 is an idea that is left");
        news.iter().filter(is_it).count()
    };
    assert_eq!(handed(news(&run, "d")), 1);
    assert_eq!(handed(news(&run, "d")), 0);
    for other in ["c", "e"] {
        assert!(!news(&run, other).concat().contains("idea"), "{other}");
    }
    let heard = news(&run, "o").concat();
    assert!(heard.contains("waited because of its costs"), "{heard}");
    let next = submit(&run, "d", WRONG_SUB, json!([])).unwrap();
    assert_eq!(next["submission"], 3, "{next}");
}

/// If nobody works on its area then, the next agent of the area gets it at its start.
#[test]
fn an_idea_that_became_worthwhile_waits_for_an_agent() {
    let (test, run) = after_a_round("without-an-agent", REGROUPED);
    begin_area(&run, 2, "more", "(add _ _)", "c");
    submit(&run, "c", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "c", 1)["state"], "measured");
    assert_eq!(accept(&run, "c", 1).unwrap()["is_accepted"], true);
    // Its round ends between the check and the proof.
    assert!(run.work().unwrap());
    assert_eq!(state_of_the_idea(&run), "waits_for_proof");
    end(&run, 2);
    call(&run, "o", "end_round", json!({})).unwrap();
    work(&run);
    assert_eq!(state_of_the_idea(&run), "proved");
    let heard = news(&run, "o").concat();
    assert!(heard.contains("Submission 1 of `b`"), "{heard}");
    drop(run);
    let run = test.resume();
    run.lead_with(ROUNDS);
    run.budget_is(37, true);
    begin_area(&run, 3, "again", "(add _ _)", "d");
    begin_area(&run, 4, "others", "(sub _ _)", "e");
    assert_eq!(run.ideas("d").unwrap(), []);
    let expected = [Idea {
        submission: 1,
        note: "why it helps".into(),
    }];
    assert_eq!(run.ideas("e").unwrap(), expected);
    work(&run);
    assert_eq!(show(&run, "e", 1)["state"], "proved");
}

/// It would only keep an agent busy with rules that it may not submit.
#[test]
fn an_idea_with_a_rule_of_another_area_goes_to_nobody() {
    let both = format!("{REGROUPED}\n\n{DOUBLE}");
    let (_test, run) = after_a_round("two-areas", &both);
    begin_area(&run, 2, "more", "(add _ _)", "c");
    begin_area(&run, 3, "others", "(sub _ _)", "d");
    submit(&run, "c", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "c", 1)["state"], "measured");
    assert_eq!(accept(&run, "c", 1).unwrap()["is_accepted"], true);
    work(&run);
    assert_eq!(state_of_the_idea(&run), "proved");
    for agent in ["c", "d"] {
        assert_eq!(run.ideas(agent).unwrap(), []);
        assert!(!news(&run, agent).concat().contains("idea"), "{agent}");
    }
}

/// Its author heard that it no longer has to wait, but stopped without `accept` (Q546).
#[test]
fn an_idea_that_nobody_wanted_goes_to_the_next_round() {
    never_measured("not-wanted", false);
}

/// Its author wanted it, but the round ended before the measurement.
#[test]
fn an_idea_that_was_not_measured_in_time_goes_to_the_next_round() {
    never_measured("not-in-time", true);
}

fn never_measured(name: &str, is_wanted: bool) {
    let (test, run) = in_a_round(name, REGROUPED);
    submit(&run, "a", ADD_SUB, json!([])).unwrap();
    assert_eq!(finish(&run, "a", 1)["state"], "measured");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);
    work(&run);
    assert_eq!(state_of_the_idea(&run), "proved");
    assert!(news(&run, "b").concat().contains("waited because"));
    if is_wanted {
        // Nobody measures it here, so this has no result.
        let _ = accept(&run, "b", 1);
    }
    let wanted = happened(&test.folder).into_iter();
    let wanted =
        wanted.filter(|event| matches!(event, OptimizationEvent::MeasurementWanted { .. }));
    assert_eq!(wanted.count(), usize::from(is_wanted));
    end(&run, 0);
    end(&run, 1);
    call(&run, "o", "end_round", json!({})).unwrap();
    begin_area(&run, 2, "more", "(add _ _)", "c");
    begin_area(&run, 3, "others", "(sub _ _)", "d");
    assert_eq!(run.ideas("c").unwrap(), []);
    let expected = [Idea {
        submission: 1,
        note: "why it helps".into(),
    }];
    assert_eq!(run.ideas("d").unwrap(), expected);
}

/// `b` may add `add_sub` of the other area, because `regrouped` is only cheaper with it.
fn with_the_needed_rule(run: &Optimization) -> Value {
    let both = format!("{REGROUPED}\n\n{ADD_SUB}");
    let answer = submit(run, "b", &both, json!([])).unwrap();
    assert_eq!(answer.get("not_worthwhile"), None, "{answer}");
    assert_ne!(answer["state"], "refused", "{answer}");
    answer["submission"].clone()
}

#[test]
fn a_combine_rule_can_bring_the_rule_that_it_needs() {
    let (test, run) = start_with_areas("needed");
    with_the_needed_rule(&run);
    work(&run);
    let shown = show(&run, "b", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    let rules = shown["results"].as_array().unwrap();
    assert_eq!(rules.len(), 2, "{shown}");
    assert!(
        rules.iter().all(|rule| rule["is_proved"] == true),
        "{shown}"
    );
    // Two with both rules, and one without the other one.
    let spent = happened(&test.folder).into_iter().filter_map(|event| {
        let OptimizationEvent::Compared { comparisons, .. } = event else {
            return None;
        };
        Some(comparisons)
    });
    assert_eq!(spent.collect::<Vec<_>>(), [3]);
    // The log knows why it is allowed.
    drop(run);
    let run = test.resume();
    let answer = accept_and_work(&run, "b", 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    let listed = call(&run, "b", "list_rules", json!({})).unwrap();
    let listed = listed["rules"].as_array().unwrap();
    let regrouped = listed.iter().find(|rule| rule["id"]["name"] == "regrouped");
    assert_eq!(
        regrouped.unwrap()["cost"],
        "Pattern: 3 cycles and 12 bytes, replacement: 2 cycles and 8 bytes"
    );
}

/// Without the other rule, no rule covers an operation of the replacement at all.
#[test]
fn a_combine_rule_can_need_a_new_operation() {
    let (_test, run) = start_with_areas("new-operation");
    let average = "select average\n  (avgflooru $a $b)\n  AND rd=$t ra=$a rb=$b\n  \
                   XOR rd=$u ra=$a rb=$b\n  SRLI rd=$v ra=$u shamt=1\n  ADD rd=$dst ra=$t rb=$v";
    let long = "combine long\n  (sub (sub (sub (add (add (add $a $b) $c) $b) $b) $b) $c)\n  \
                (avgflooru $a $a)";
    // It fits no list, so the orchestrator is asked if nothing needs it.
    let answer = submit(&run, "b", average, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_orchestrator", "{answer}");
    let both = format!("{long}\n\n{average}").replace("average", "other");
    let answer = submit(&run, "b", &both, json!([])).unwrap();
    assert_eq!(answer["state"], "waits_for_proof", "{answer}");
}

/// Then it needs no rule of another area, whether it is worthwhile or not.
#[test]
fn a_rule_that_changes_nothing_is_not_needed() {
    let (_test, run) = start_with_areas("not-needed");
    let alone = "combine alone\n  (sub (add $a $b) $b)\n  $a";
    let never = "combine never\n  (sub (sub $a $b) $c)\n  (sub $a (add $b $c))";
    for rule in [alone, never] {
        let both = format!("{rule}\n\n{ADD_SUB}");
        let answer = submit(&run, "b", &both, json!([])).unwrap();
        assert_eq!(answer["state"], "refused", "{answer}");
        let answer = answer.to_string();
        assert!(
            answer.contains("outside of your area: `add_sub`"),
            "{answer}"
        );
    }
}

/// `agent` has this rule accepted while the submission of `b` with both rules is not proved yet.
fn needed_until(name: &str, agent: &str, rule: &str) -> (Test, Optimization<'static>, Value) {
    let (test, run) = start_with_areas(name);
    together(&test, "other", RUNS - 5, OTHERS);
    submit(&run, agent, rule, json!([])).unwrap();
    assert_eq!(finish(&run, agent, 1)["state"], "measured");
    let both = with_the_needed_rule(&run);
    // Before any thread works on the other one.
    let answer = accept(&run, agent, 1).unwrap();
    assert_eq!(answer["is_accepted"], true, "{answer}");
    work(&run);
    (test, run, both)
}

/// Another change can make the rule worthwhile by itself.
#[test]
fn a_need_can_end() {
    let other = "select other\n  (add (sub $a $b) $b)\n  OR rd=$dst ra=$a rb=$a";
    let (_test, run, both) = needed_until("need-ends", "a", other);
    let shown = show(&run, "b", both.as_u64().unwrap());
    assert_eq!(shown["state"], "refused", "{shown}");
    assert!(
        shown.to_string().contains("outside of your area"),
        "{shown}"
    );
}

/// Another change can also make the replaced code cheaper. Then both rules wait together.
#[test]
fn a_needed_rule_waits_with_the_one_that_needs_it() {
    let other = "select other\n  (sub (sub $a $b) (sub $c $b))\n  SUB rd=$dst ra=$a rb=$c";
    let (test, run, both) = needed_until("needed-waits", "b", other);
    let state = |run: &Optimization| show(run, "b", both.as_u64().unwrap())["state"].clone();
    assert_eq!(state(&run), "not_worthwhile_yet");
    drop(run);
    let run = test.resume();
    work(&run);
    assert_eq!(state(&run), "not_worthwhile_yet");
}

/// Q512: the compiler needs both costs of an accepted `combine` rule to use it.
#[test]
fn a_change_that_hides_the_costs_of_an_accepted_rule_waits() {
    let average = "select average\n  (avgflooru $a $b)\n  AND rd=$t ra=$a rb=$b\n  \
                   XOR rd=$u ra=$a rb=$b\n  SRLI rd=$v ra=$u shamt=1\n  ADD rd=$dst ra=$t rb=$v";
    let same = "combine same_average\n  (avgflooru $a $a)\n  $a";
    let test = Test::new("hidden-costs");
    let run = test.start();
    submit(&run, "a", &format!("{average}\n\n{same}"), json!([])).unwrap();
    let shown = finish(&run, "a", 1);
    assert_eq!(shown["state"], "measured", "{shown}");
    assert_eq!(accept(&run, "a", 1).unwrap()["is_accepted"], true);

    let old = id(&run, "b", "average");
    let answer = submit(&run, "b", "", json!([old])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let why = answer["not_worthwhile"][0].as_str().unwrap();
    let expected = "`same_average` is an accepted rule, and with this submission, no rule covers \
                    `avgflooru` in its pattern";
    assert!(why.starts_with(expected), "{why}");
    let error = accept_and_work(&run, "b", 1).unwrap_err();
    assert!(error.contains("Submission 1 waits"), "{error}");
    // Another rule for the same is enough, and so is removing both.
    let again = average.replace("average", "again");
    let both = [old.clone(), id(&run, "b", "same_average")];
    for (rules, replaces) in [(&*again, json!([old])), ("", json!(both))] {
        let answer = submit(&run, "b", rules, replaces).unwrap();
        assert_eq!(answer["state"], "waits_for_proof", "{answer}");
    }
}
