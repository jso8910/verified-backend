//! Runs that search before their agents start, with a saved result instead of a real search.
use std::collections::BTreeSet;

use harness::{LargerRules, log::Searched};
use search::Found;

use super::{
    saved::{EIGHT_TIMES, LBU, RULES, found, larger, save},
    *,
};

/// The entries that [`RULES`] cover. The rule for `add` also adds to the registers of the
/// frame.
const COVERED: [&str; 6] = [
    "`add`",
    "`add` at any distance from `r13`",
    "`add` at any distance from `r14`",
    "`and`",
    "`sub`",
    "`xor`",
];
/// The test that sends Ctrl-C during the search.
pub const INTERRUPTED: &str = "search_interrupted";
/// The same with a contradiction that is known already.
pub const CONTRADICTED: &str = "search_contradicted";

/// A run that chooses its entries itself. The search has found this.
fn with_search(name: &str, found: &Found) -> Test {
    let mut test = Test::new(name, 0);
    test.settings.search = true;
    test.settings.open.group_size = 100;
    save(&test.folder, found);
    test
}

/// Rules for four required entries, and one for an optional entry and one number.
fn some() -> Found {
    found(model("toymin"), &[RULES, EIGHT_TIMES].join("\n"))
}

/// The entries that this round gives out, and which of them are there because of the
/// search.
fn round(test: &Test, wanted: usize) -> (BTreeSet<String>, BTreeSet<String>) {
    let rounds = test.pick(|event| match event {
        RunnerEvent::Round {
            round,
            groups,
            optional,
        } if round == wanted => Some((groups.concat().into_iter().collect(), optional)),
        _ => None,
    });
    let [round] = &rounds[..] else {
        panic!("{} rounds {wanted}", rounds.len());
    };
    round.clone()
}

/// How `search` says this about an entry. The prompt has the names of all states, too.
fn state(name: &str) -> String {
    format!("\"state\": \"{name}\"")
}

/// The first messages of agents that have the entry `mul`.
fn messages(test: &Test) -> Vec<String> {
    test.pick(|event| match event {
        RunnerEvent::Agent { first_message, .. } => {
            first_message.contains("\"`mul`\"").then_some(first_message)
        }
        _ => None,
    })
}

fn searches(test: &Test) -> Vec<Searched> {
    let events = test.lines().into_iter().map(|line| line.event);
    let searches = events.filter_map(|event| match event {
        Event::Searched(searched) => Some(searched),
        _ => None,
    });
    searches.collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// Those for which the compiler fails without rules, except those that the search covers.
fn errors_left() -> BTreeSet<String> {
    let list = work_list();
    let errors = list.errors().map(|entry| entry.name.clone());
    errors.filter(|name| !COVERED.contains(&&**name)).collect()
}

#[test]
fn agents_get_what_the_search_leaves() {
    let mut test = with_search("search_first", &some());
    // This error stops the run in the first round.
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    test.default_step(&finished("done"));
    // Only one run at a time has the log of a test open.
    let outcome = test.resume().unwrap();
    assert_eq!(searches(&test).len(), 1);
    let is_changed = |line: &Line| matches!(line.event, Event::Changed(_));
    let is_agent = |line: &Line| {
        matches!(
            line.event,
            Event::Assigned { .. } | Event::Runner(RunnerEvent::Agent { .. })
        )
    };
    let lines = test.lines();
    assert!(lines.iter().position(is_changed) < lines.iter().position(is_agent));

    let optional = set(&["`mul`"]);
    let all = &errors_left() | &optional;
    // Nobody solved anything, so the second round has the same, also the optional one.
    for number in 0..2 {
        assert_eq!(round(&test, number), (all.clone(), optional.clone()));
    }
    let is_retry = |agent: &&String| agent.starts_with("round2");
    let agents = test.agents();
    assert!(agents.iter().any(|agent| is_retry(&agent)));
    let messages = messages(&test);
    assert_eq!(messages.len(), 2);
    for message in messages {
        assert!(message.contains(&state("nothing_fits")) && message.contains("\"SLLI\""));
        assert!(!message.contains(&state("not_searched")) && !message.contains("60"));
    }
    let report = outcome.to_string();
    let entries = format!("Entries that agents got: {}.", all.len());
    for part in [&*entries, "found 5 rules, and 0", "covered 6 entries."] {
        assert!(report.contains(part), "{part} is missing in {report}");
    }

    // With the setting, the optional one is for nobody.
    fs::remove_dir_all(test.folder.join(RUN)).unwrap();
    save(&test.folder, &some());
    test.settings.only_required = true;
    test.start().unwrap();
    for number in 0..2 {
        assert_eq!(round(&test, number), (errors_left(), BTreeSet::new()));
    }
}

/// The run without the search. It looks at no saved result.
#[test]
fn a_run_without_the_search_says_so() {
    let mut test = with_search("without_search", &some());
    test.settings.search = false;
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    test.settings.search = true;
    let error = test.resume().unwrap_err();
    assert!(error.contains("cannot continue"), "{error}");
    test.settings.search = false;
    test.default_step(&finished("done"));
    let report = test.resume().unwrap().to_string();
    assert!(report.contains("Setting: without the search."), "{report}");
    assert!(searches(&test).is_empty());
    let errors = work_list().errors().map(|e| e.name.clone()).collect();
    assert_eq!(round(&test, 0), (errors, BTreeSet::new()));
    assert!(test.log().contains(r#""search":false"#));
    // Nobody gets `mul`, so this is about the others.
    assert!(messages(&test).is_empty());
    let first = test.pick(|event| match event {
        RunnerEvent::Agent { first_message, .. } => Some(first_message),
        _ => None,
    });
    // Entries of the frame have no `search`, with and without one.
    let of_others = first.iter().filter(|m| !m.contains("at any distance"));
    assert!(of_others.clone().count() > 0);
    for message in of_others {
        assert!(message.contains(&state("not_searched")));
    }
    assert!(!first.iter().any(|m| m.contains(&state("nothing_fits"))));

    // The opposite.
    let mut test = with_search("with_search", &some());
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    test.settings.search = false;
    let error = test.resume().unwrap_err();
    assert!(error.contains("cannot continue"), "{error}");
}

/// A run from before the setting had no search.
#[test]
fn an_old_run_continues_only_without_the_search() {
    let mut test = with_search("search_old", &some());
    test.settings.search = false;
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    let path = test.folder.join(RUN).join("log.jsonl");
    let log = test.log();
    let old = log.replace(r#","search":false"#, "");
    let old = old.replace(r#""search":false,"#, "");
    assert_ne!(old, log);
    fs::write(path, old).unwrap();
    test.settings.search = true;
    assert!(test.resume().unwrap_err().contains("cannot continue"));
    test.settings.search = false;
    test.default_step(&finished("done"));
    test.resume().unwrap();
    assert!(searches(&test).is_empty());
}

#[test]
fn named_entries_that_the_search_covers_go_to_nobody() {
    let mut test = with_search("search_named", &some());
    // Covered, required, and optional. Nothing that the search tried fits the last one, so
    // only its name brings it to an agent.
    test.entries = ["`add`", "`or`", "`bswap`"].map(str::to_owned).into();
    let outcome = test.start().unwrap();
    for number in 0..2 {
        let expected = (set(&["`or`", "`bswap`"]), BTreeSet::new());
        assert_eq!(round(&test, number), expected);
    }
    let first = test.pick(|event| match event {
        RunnerEvent::Agent { first_message, .. } => Some(first_message),
        _ => None,
    });
    let of_bswap = first.iter().filter(|m| m.contains("\"`bswap`\""));
    assert_eq!(of_bswap.clone().count(), 2);
    assert!(of_bswap.clone().all(|m| m.contains(&state("nothing_fits"))));
    // The run has the rules of the search.
    let file = fs::read_to_string(test.folder.join("rules/toymin/run/toymin.rules")).unwrap();
    assert_eq!(rules(&test).len(), 5);
    assert_eq!(file.matches("select ").count(), 5);
    assert_eq!(outcome.named_but_covered, ["`add`"]);
    assert_eq!(outcome.given_out, 2);
    let report = outcome.to_string();
    assert!(report.contains("because the search covered them:\n- `add`\n"));

    // If nothing is left, the run ends without an agent.
    let mut test = with_search("search_named_all", &some());
    test.entries = ["`add`", "`sub`"].map(str::to_owned).into();
    let outcome = test.start().unwrap();
    assert!(test.agents().is_empty());
    assert_eq!(outcome.spent, 0.0);
    let report = outcome.to_string();
    assert!(report.contains("No entry was left for agents."), "{report}");
    let text = breakdown::of(&test.log()).unwrap();
    assert!(text.contains("No entry was left for agents."), "{text}");
    // Nothing starts later either.
    assert_eq!(test.resume().unwrap(), outcome);
    assert!(test.agents().is_empty());
}

/// Only the start of the run says which entries these are, until the first round has them.
#[test]
fn a_run_keeps_its_named_entries_before_the_first_round() {
    let mut test = with_search("search_same_names", &some());
    test.entries = ["`or`", "`bswap`"].map(str::to_owned).into();
    test.start().unwrap();
    test.cut_before_first_round();
    let same = mem::take(&mut test.entries);
    let added = [&same[..], &["`shl`".into()]].concat();
    for other in [vec![], vec!["`shl`".into()], vec![same[0].clone()], added] {
        test.entries = other;
        let error = test.resume().unwrap_err();
        let started = "started with --entries `bswap`, `or`, and cannot continue with";
        assert!(error.contains(started), "{error}");
        assert!(!test.log().contains(r#""round":{"#));
    }
    test.entries = same;
    test.resume().unwrap();
    assert_eq!(round(&test, 0).0, set(&["`or`", "`bswap`"]));

    // The opposite: names that the run did not start with.
    let mut test = with_search("search_no_names", &some());
    test.start().unwrap();
    test.cut_before_first_round();
    test.entries = vec!["`or`".into()];
    let error = test.resume().unwrap_err();
    assert!(error.contains("started with no --entries"), "{error}");
}

/// It has finished without a round, so nobody has to name them to see the report again.
#[test]
fn a_finished_run_without_a_round_shows_its_report_without_names() {
    let mut test = with_search("search_named_finished", &some());
    test.entries = vec!["`add`".into()];
    let outcome = test.start().unwrap();
    assert!(!test.log().contains(r#""round":{"#));
    test.entries.clear();
    assert_eq!(test.resume().unwrap(), outcome);
    assert!(test.agents().is_empty());
}

/// The search can take long, so whoever starts the run hears about a wrong name before it.
#[test]
fn an_unknown_entry_is_refused_before_the_search() {
    let mut test = with_search("search_unknown_name", &some());
    test.entries = ["`or`", "--without-search"].map(str::to_owned).into();
    let error = test.start().unwrap_err();
    assert!(error.contains("no entry named --without-search"), "{error}");
    assert_eq!(test.log(), "");
}

/// The limit of the solver in the search is the one of the proofs, `--seconds`.
#[test]
fn the_search_has_the_limit_of_the_proofs() {
    let mut found = some();
    // Otherwise, the saved result is for another limit.
    found.limit_seconds += 1;
    let mut test = with_search("search_limit", &found);
    test.harness.proof_limit = Duration::from_secs(found.limit_seconds);
    test.start().unwrap();
    let limits = searches(&test)
        .into_iter()
        .map(|search| search.limit_seconds);
    assert_eq!(limits.collect::<Vec<_>>(), [found.limit_seconds]);
}

/// Whatever line is the last one in the log before the first round.
#[test]
fn a_run_that_stops_before_its_agents_gives_out_the_same() {
    let test = with_search("search_cut", &some());
    test.default_step(&print(&[begun("session"), refused(401)]));
    test.start().unwrap_err();
    let first = (round(&test, 0), rules(&test));
    let log = test.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let is_round = |line: &&str| line.contains(r#""round":{"#);
    let end = lines.iter().position(is_round).unwrap();
    // The first two are the start of the run and of the runner.
    assert!(end >= 5);
    for cut in 2..=end {
        fs::remove_dir_all(test.steps()).unwrap();
        fs::create_dir_all(test.steps()).unwrap();
        test.default_step(&print(&[begun("session"), refused(401)]));
        fs::write(
            test.folder.join(RUN).join("log.jsonl"),
            lines[..cut].concat(),
        )
        .unwrap();
        test.resume().unwrap_err();
        assert_eq!((round(&test, 0), rules(&test)), first, "cut at {cut}");
        assert_eq!(searches(&test).len(), 1, "cut at {cut}");
    }
}

/// The names of the rules that changes added.
fn rules(test: &Test) -> Vec<String> {
    let added = test
        .lines()
        .into_iter()
        .filter_map(|line| match line.event {
            Event::Changed(change) => Some(change.added().to_vec()),
            _ => None,
        });
    added.flatten().collect()
}

/// Two answers that contradict each other.
#[test]
fn a_wrong_rule_of_the_search_ends_the_run_before_any_agent() {
    let wrong = "select or\n  (or $a $b)\n  ADD rd=$dst ra=$a rb=$b\n";
    let test = with_search("search_wrong", &found(model("toymin"), wrong));
    let error = test.start().unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    assert!(test.resume().unwrap_err().contains("SERIOUS MISTAKE"));
    assert!(test.agents().is_empty());
    assert!(!test.folder.join("rules").exists());
}

/// The search can take long, so the first answer about the account may be wrong after it.
#[test]
fn paid_usage_after_the_search_starts_no_agent() {
    let mut test = with_search("search_usage", &some());
    test.script_usage(&format!(
        "{FREE_USAGE}[ ! -e \"$0.asked\" ] || echo 'Extra usage is on'\n: >\"$0.asked\"\n"
    ));
    let error = test.start().unwrap_err();
    assert!(error.contains("Extra usage is on"), "{error}");
    assert_eq!(searches(&test).len(), 1);
    assert!(test.agents().is_empty());
    test.script_usage(FREE_USAGE);
    test.resume().unwrap();
    assert_eq!(searches(&test).len(), 1);
}

#[test]
fn ctrl_c_during_the_search_starts_no_agent() {
    let mut test = with_search(INTERRUPTED, &some());
    let mut runner = in_another_process(INTERRUPTED);
    let runner = runner.stdout(Stdio::piped()).stderr(Stdio::piped());
    let runner = runner.spawn().unwrap();
    // Its rules are proved after this line.
    wait_until(|| !searches(&test).is_empty());
    interrupt(&runner);
    let output = runner.wait_with_output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("stopped by Ctrl-C"), "{text}");
    assert!(test.agents().is_empty());
    test.entries = Test::at(INTERRUPTED, 1).entries;
    test.settings.open.group_size = 10;
    test.resume().unwrap();
}

/// One proof has found the contradiction, and the runner waits for a slow one.
#[test]
fn a_second_ctrl_c_during_a_proof_does_not_hide_a_contradiction() {
    let wrong = "select or\n  (or $a $b)\n  ADD rd=$dst ra=$a rb=$b\n";
    let mut search = found(model("toymin"), wrong);
    search.larger = vec![larger("slow", SLOW)];
    let test = with_search(CONTRADICTED, &search);
    let mut runner = in_another_process(CONTRADICTED);
    // Otherwise, the test program keeps the message and never prints it.
    runner.arg("--nocapture");
    let runner = runner.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut runner = runner.spawn().unwrap();
    wait_until(|| test.log().contains("SERIOUS MISTAKE"));
    for _ in 0..2 {
        // Two signals at the same time would count as one.
        thread::sleep(Duration::from_millis(500));
        let waits = runner.try_wait().unwrap().is_none();
        assert!(waits, "it waits for the slow proof");
        interrupt(&runner);
    }
    let start = Instant::now();
    let output = runner.wait_with_output().unwrap();
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(output.status.code(), Some(130), "{output:?}");
    let text = String::from_utf8_lossy(&output.stderr);
    let message = "stopped by a second Ctrl-C. SERIOUS MISTAKE";
    assert!(text.contains(message), "{text}");
    assert!(!text.contains("Use --continue"), "{text}");
    assert!(test.agents().is_empty());
}

/// The rules of the search and of agents, in one run with a used budget.
#[test]
fn a_breakdown_counts_the_search_and_agents_separately() {
    let mut test = with_search("search_breakdown", &some());
    test.settings.open.group_size = 1;
    test.settings.budget = 1000.0;
    // `or` is open and required, `mul` is optional.
    test.entries = ["`or`", "`shl`", "`mul`"].map(str::to_owned).into();
    test.step(FIRST, 0, &[submit("or"), finished("done")].concat());
    test.step("round1-group2-agent1", 0, &working(100, 200));
    let outcome = test.start().unwrap();
    assert!(outcome.is_budget_used);
    // The optional entry waits for the required ones, and nobody starts after the stop.
    assert_eq!(test.agents(), [FIRST, "round1-group2-agent1"]);
    let text = breakdown::of(&test.log()).unwrap();
    breakdown::has(
        &text,
        &[
            "- `search`: true",
            "- Submissions: 1, and 1 of them were accepted. Together they added 1 rules, and 1 are \
             left",
            "- It found 5 rules for",
            "- It added 5 rules to the run, and 5 are left at the end.",
        ],
    );
    let rules = fs::read_to_string(test.folder.join("rules/toymin/run/toymin.rules")).unwrap();
    assert_eq!(rules.matches("select ").count(), 6);

    test.settings.search = false;
    for old in [RUN, "rules", "steps"] {
        fs::remove_dir_all(test.folder.join(old)).unwrap();
    }
    fs::create_dir_all(test.steps()).unwrap();
    test.default_step(&finished("done"));
    test.start().unwrap();
    let text = breakdown::of(&test.log()).unwrap();
    breakdown::has(
        &text,
        &["- `search`: false", "This run is without the search."],
    );
}

/// Q321. No agent starts while the run waits, and the breakdown says what was chosen.
#[test]
fn a_run_with_very_many_larger_rules_waits_before_any_agent() {
    let mut found = some();
    found.larger = vec![larger("(load8u (add $a #c))", LBU)];
    // Left out in any case, because another rule has the same name.
    let mut compared = found.compared.iter_mut();
    let xor = compared.find(|c| c.pattern == "(xor $a $b)").unwrap();
    xor.proved.push(xor.proved[0].clone());
    let mut test = with_search("search_larger", &found);
    test.entries = ["`mul`"].map(str::to_owned).into();
    test.default_step(&finished("done"));
    test.harness.larger_rules = LargerRules::UpTo(0);
    let error = test.start().unwrap_err();
    assert!(error.contains("--larger-rules leave-out"), "{error}");
    assert!(test.agents().is_empty());
    let text = breakdown::of(&test.log()).unwrap();
    let waits = "- Its rules were not checked before the log ended";
    breakdown::has(&text, &[waits]);

    test.harness.larger_rules = LargerRules::LeaveOut;
    test.resume().unwrap();
    assert!(!test.agents().is_empty());
    assert_eq!(searches(&test).len(), 1);
    let text = breakdown::of(&test.log()).unwrap();
    let limits = "with a limit of 60 seconds for each candidate, and 600 for all proofs of one \
                  pattern\n";
    let chosen = "- Rules for larger patterns that whoever ran it chose to leave out: 1";
    breakdown::has(
        &text,
        &[
            limits,
            chosen,
            // The reasons are below their own line.
            "- Rules that it found and left out: 1\n  - select xor",
        ],
    );

    // Killed before it took the rules: whoever continues it can choose again.
    let log = test.log();
    let end = log
        .lines()
        .position(|line| line.contains("\"search_checked\""));
    let killed: String = log.split_inclusive('\n').take(end.unwrap() + 1).collect();
    let killed = breakdown::of(&killed).unwrap();
    breakdown::has(&killed, &["- The log ends before the run took its rules"]);
    assert!(!killed.contains("chose to leave out"), "{killed}");
    assert!(!text.contains("before the run took its rules"), "{text}");

    // Neither text is there for a log from before this, or without such a choice.
    let old = breakdown::edited(&test.log(), |line| {
        for (event, field) in [
            ("searched", "pattern_limit_seconds"),
            ("search_checked", "larger_left_out"),
        ] {
            if let Some(event) = line.pointer_mut(&format!("/event/{event}")) {
                event.as_object_mut().unwrap().remove(field).unwrap();
            }
        }
    });
    let old = breakdown::of(&old).unwrap();
    breakdown::has(&old, &["with a limit of 60 seconds for each candidate\n"]);
    assert!(!old.contains("chose to leave out"), "{old}");
}
