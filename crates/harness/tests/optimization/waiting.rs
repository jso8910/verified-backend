//! Submissions that wait because their rules are not cheaper, or because nobody knows.
use harness::log::Progress;

use super::{
    accepting::{accept, accept_and_work, start_with_areas, together},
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

#[test]
fn a_wrong_combine_rule_is_refused_before_its_costs() {
    let model = model("toymin");
    let folder = base("waiting-wrong");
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
    let folder = base("waiting-cheaper");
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
    let folder = base("waiting-not-cheaper");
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
    let folder = base("waiting-select");
    let run = with_agents(model, &folder);
    note(&run, "a", "idea", "text");
    let answer = submit(&run, "a", LONG, json!([])).unwrap();
    assert_eq!(answer["state"], "not_worthwhile_yet", "{answer}");
    let why = answer["not_worthwhile"][0].as_str().unwrap();
    let start = "`long` waits without a proof, because the other rules already do the same";
    assert!(why.starts_with(start), "{why}");
    assert!(
        why.contains("Other rules: 1 cycles, 0 additional registers, 4 bytes"),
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

/// It costs more than `add` for all constants, but `add` is gone afterwards.
#[test]
fn removed_rules_do_not_count_for_the_costs() {
    let folder = base("waiting-removed");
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
/// numbers, because the agent has seen none. This uses a `select` rule, because no compiler
/// applies `combine` rules yet.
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
