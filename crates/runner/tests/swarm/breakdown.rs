//! The breakdown of runs with the scripted client. Its numbers are compared with what the
//! runner itself reported, or with what the script did.
use harness::log::{Contradiction, complete, parse};
use runner::breakdown::{Options, Origins, breakdown, origins};

use super::*;

/// The breakdown of these bytes of a log.
pub fn of(log: &str) -> Result<String, String> {
    with(log, None, &|_| true)
}

fn with(
    log: &str,
    hand_written: Option<&str>,
    may_show: &dyn Fn(&str) -> bool,
) -> Result<String, String> {
    let whole = complete(log.as_bytes());
    let options = Options {
        name: RUN,
        hand_written,
        may_show,
        origins: &Origins::Same,
    };
    let is_cut = whole.len() < log.len();
    breakdown(model("toymin"), &parse(whole)?, is_cut, &options)
}

#[track_caller]
pub fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "{part} is missing in\n{text}");
    }
}

fn report(kind: &str, entry: &str, words: &str) -> String {
    let arguments = json!({ "kind": kind, "entry": entry, "text": words });
    format!("call report_problem '{arguments}'\n")
}

/// The row of a table that begins with this cell.
#[track_caller]
fn row<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let start = format!("| {name} |");
    let line = text.lines().find(|line| line.starts_with(&start));
    let line = line.unwrap_or_else(|| panic!("no row {name} in\n{text}"));
    line.trim_matches('|').split(" | ").map(str::trim).collect()
}

#[test]
fn a_breakdown_has_what_the_agents_did() {
    let mut test = Test::new("breakdown", 3);
    test.settings.open.group_size = 1;
    let format = submit_text("select nothing");
    let first = [
        // The rule is wrong, and then right.
        submit_with("add", "SUB"),
        format,
        submit("add"),
        report("general", "`add`", "a | b\nis unclear"),
        finished("done"),
    ];
    test.step(FIRST, 0, &first.concat());
    let give_up = report("giving_up", "`sub`", "too hard");
    let second = [give_up, finished("done")].concat();
    test.step("round1-group2-agent1", 0, &second);
    let last = [submit("and"), finished("done")].concat();
    test.step("round2-group2-agent1", 0, &last);
    let outcome = test.start().unwrap();
    let text = with(&test.log(), Some(HAND_WRITTEN), &|_| true).unwrap();

    let versions = search::Versions::current();
    has(
        &text,
        &[
            // What every breakdown says.
            "- Git commit of the tool: not known, because the tool was not built in a git checkout",
            "Nobody has checked yet whether the benchmark is representative",
            "The search only tries sequences of one and two instructions",
            &format!("- Z3: {}", versions.z3),
            &format!("- Tool: {}", versions.tool),
            "- Model: claude-haiku-5-5",
            "- Budget: 1000000000 weighted tokens",
            &format!("- Used: {:.0} weighted tokens", outcome.spent),
            &outcome.second.to_string(),
            // The rest.
            "The run ended. Agents worked on all entries.",
            "- Submissions: 4, and 2 of them were accepted. Together they added 2 rules, and 2 are \
             left",
            "Submissions in no row, because nobody can read their rules: 1.",
            "- `general`, `add` (round1-group1-agent1): a \\| b is unclear",
            "For another reason: 1\n- `sub`: too hard",
            "Because of the limit for new values in stack frames: 0",
        ],
    );
    let rate = 2.0 / (outcome.spent / 1e6);
    has(&text, &[&format!("million weighted tokens: {rate:.1}")]);
    // Kind, required, state, submissions, refused, and the lengths.
    let cells = row(&text, "`add`");
    let expected = ["arithmetic", "yes", "covered", "2", "1", "1", "1, 2"];
    assert_eq!(cells[1..], expected);
    let cells = row(&text, "`sub`");
    let expected = ["arithmetic", "yes", "open", "0", "0", "no rule", "no rule"];
    assert_eq!(cells[1..], expected);
    for (reason, count) in [("`wrong`", "1"), ("`format`", "1")] {
        assert_eq!(row(&text, reason)[1], count);
    }
    // All agents had arithmetic.
    let cells = row(&text, "arithmetic");
    assert_eq!(cells[1][..5], *"2 of ");
    assert_eq!(cells[3], "3");
    assert_eq!(cells[5], format!("{:.0}", outcome.spent));
    // The same run without the hand-written rules.
    let text = of(&test.log()).unwrap();
    assert_eq!(row(&text, "`add`")[7], "not given");
}

/// Two rules for the same entry with different lengths.
const HAND_WRITTEN: &str = "select one\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n\n\
                            select two\n  (add $a (sub 0 $b))\n  SUB rd=$x ra=$a rb=$b\n  \
                            ADDI rd=$dst ra=$x imm=0";

#[test]
fn a_breakdown_groups_proofs_without_an_answer_and_entries_beyond_the_limit_for_frames() {
    let mut test = Test::new("breakdown_unknown", 2);
    let list = work_list();
    let mut entries = list.entries.iter();
    let frame = entries.find(|entry| entry.section == rules::work_list::Section::Frame);
    let frame = frame.unwrap().name.clone();
    test.entries.push(frame.clone());
    test.settings.open.group_size = 1;
    // No solver is fast enough.
    test.harness = harness::Settings::new(Duration::ZERO);
    // The entries for stack frames are in the first group.
    let give_up = report("too_many_values", &frame, "it needs three");
    test.step(FIRST, 0, &[give_up, finished("done")].concat());
    let twice = [submit("add"), submit("add"), finished("done")].concat();
    test.step("round1-group2-agent1", 0, &twice);
    test.start().unwrap();
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[&format!(
            "Because of the limit for new values in stack frames: 1\n- {frame}: it needs three"
        )],
    );
    let unknown = test.lines().into_iter().filter(|line| {
        matches!(&line.event, Event::Answered { refused, .. } if refused.contains(&Reason::Unknown))
    });
    let unknown = unknown.count();
    assert_eq!(unknown, 2);
    assert_eq!(row(&text, "`unknown`")[1], "2");
    let place = text.find("## Proofs without an answer").unwrap();
    let proofs = &text[place..];
    let line = proofs
        .lines()
        .find(|line| line.starts_with("| `add`"))
        .unwrap();
    assert!(line.contains(" | 2 | "), "{line}");
}

#[test]
fn a_breakdown_says_that_a_run_was_stopped_and_continued() {
    let mut test = Test::new("breakdown_continued", 2);
    let commit = |hash: &str, is_changed| {
        let hash = hash.into();
        Some(runner::Commit { hash, is_changed })
    };
    test.settings.commit = commit("abc", false);
    test.settings.budget = 1000.0;
    // An error that every agent would have.
    let stop = [submit("add"), print(&[begun("session"), refused(401)])].concat();
    test.step(FIRST, 0, &stop);
    test.start().unwrap_err();
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[
            "The run stopped before its end, and can go on:",
            "Times that it was continued: 0.",
            "- Git commit of the tool: abc, without changed files",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");

    test.settings.agents = 2;
    test.settings.commit = commit("def", true);
    let outcome = test.resume().unwrap();
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[
            "The run ended. Agents worked on all entries.",
            "Times that it was continued: 1.",
            "- `agents`: 1\n",
            "- `agents`, from line ",
            "- Git commit of the tool: abc, without changed files",
            "of the log: {\"hash\":\"def\",\"is_changed\":true}",
            &format!("- Used: {:.0} weighted tokens", outcome.spent),
            "- Limits after continuing: 60 seconds",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");
    assert_eq!(row(&text, "`sub`")[3], "open");
}

/// The worst one is the first, in one line and in the several lines of an old log.
#[test]
fn a_breakdown_names_the_first_contradiction() {
    let test = Test::new("breakdown_contradiction", 1);
    test.step(FIRST, 0, &[submit("add"), finished("done")].concat());
    test.start().unwrap();
    let log = test.log();
    let why = |reason: &str| {
        let about = rules::test::About::Rule;
        json!(Contradiction::new(about, "select x", reason.into()))
    };
    let both = json!([why("the first"), why("the second")]);
    for events in [vec![both], vec![why("the first"), why("the second")]] {
        let mut log = log.clone();
        let line = log.lines().count();
        for (number, event) in (line..).zip(events) {
            let event = json!({ "contradicted": event });
            let line = json!({ "number": number, "milliseconds": 0, "event": event });
            log += &format!("{line}\n");
        }
        let text = of(&log).unwrap();
        has(&text, &["because of a mistake in the tool:** the first\n"]);
        assert!(!text.contains("the second"), "{text}");
    }
}

#[test]
fn a_breakdown_names_the_budget_that_stopped_the_run_and_the_larger_one() {
    let mut test = Test::new("breakdown_budget", 1);
    test.settings.budget = 100.0;
    test.step(FIRST, 0, &[submit("add"), working(100, 10)].concat());
    assert!(test.start().unwrap().is_budget_used);
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[
            "The run stopped because its budget was used up. It can go on with a larger one.",
            "- Budget: 100 weighted tokens",
            "- Used: 150 weighted tokens, 150.0% of the budget",
            "All agents stopped, 1 times: the budget is used up",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");
    let outcome = test.resume_with_budget(Some(1000.0)).unwrap();
    assert!(!outcome.is_budget_used);
    has(
        &of(&test.log()).unwrap(),
        &[
            "- Budget: 1000 weighted tokens\n- The designer raised it from 100 to 1000",
            "The run ended. Agents worked on all entries.",
        ],
    );
}

/// What the log of a run gets if its part `again` replaces `add`. `number` is that of the first line.
fn later_part(number: usize) -> [String; 3] {
    let new = "select better\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
    let better = json!({ "better_rules": {
        "part": "again", "search": "found", "search_log": "", "proof_seconds": 1.0,
        "question_seconds": 1.0, "prover": search::Versions::current(),
        "replaced": [{
            "old_name": "add", "old": "", "old_line": 1, "new_name": "better", "new": new,
            "costs": "",
        }],
        "never_used": ["`any`: it is never used"], "stack_pointer": [], "proofs": [],
    } });
    let change = json!({ "changed": {
        "call": number, "removed": ["add"], "added": [new], "places": ["add"],
    } });
    let mut numbers = number..;
    [better, change, json!("finished")].map(|event| {
        let (number, milliseconds) = (numbers.next(), 1_000_000_000_u64);
        let line = json!({ "number": number, "milliseconds": milliseconds, "event": event });
        format!("{line}\n")
    })
}

/// Q607: the rules of a later part are not those of an agent, and the time before it is not work.
#[test]
fn better_rules_of_a_later_part_are_counted_separately() {
    let test = Test::new("breakdown_better", 2);
    test.step(FIRST, 0, &[submit("add"), finished("done")].concat());
    test.start().unwrap();
    let log = test.log();
    let number = parse(log.as_bytes()).unwrap().len();
    let time = |log: &str| {
        let text = of(log).unwrap();
        let line = text
            .lines()
            .find(|line| line.starts_with("- Without the time between"));
        line.unwrap().to_owned()
    };
    let whole = [&*log, &later_part(number).concat()].concat();
    let text = of(&whole).unwrap();
    has(
        &text,
        &[
            "Together they added 1 rules, and 0 are left at the end",
            "its part again replaced 1 rules with better ones of the search found, and 1 of these",
            "- Rules that the compiler never used any more afterwards: 1\n  - `any`",
            "Times that it was continued: 0.",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");
    assert_eq!(time(&whole), time(&log));
}

#[test]
fn a_damaged_log_gives_no_breakdown() {
    let test = Test::new("breakdown_damaged", 1);
    test.step(FIRST, 0, &[submit("add"), finished("done")].concat());
    test.start().unwrap();
    let log = test.log();
    let lines: Vec<_> = log.split_inclusive('\n').collect();
    let place = |kind: &str| {
        let kind = format!("\"event\":{{\"{kind}\"");
        let place = lines.iter().position(|line| line.contains(&kind));
        place.unwrap_or_else(|| panic!("no line {kind}"))
    };
    let without = |place: usize| [&lines[..place], &lines[place + 1..]].concat();
    let (called, answered) = (place("called"), place("answered"));
    let twice = [&lines[..=answered], &lines[answered..]].concat();
    let removed = without(called);
    let changed = log.replacen("\"event\"", "\"evnt\"", 1);
    for (name, log, error) in [
        ("nothing", String::new(), "does not begin with the start"),
        ("a line is missing", removed.concat(), "a line is missing"),
        ("a line cannot be read", changed, "line 1: "),
        (
            "no start",
            numbered(&without(0)),
            "does not begin with the start",
        ),
        ("no call", numbered(&removed), "is not a call"),
        ("two answers", numbered(&twice), "has two answers"),
        (
            "two starts",
            numbered(&[&lines[..1], &lines[..]].concat()),
            "starts a second time",
        ),
    ] {
        let result = of(&log);
        let is_right = result.as_ref().is_err_and(|why| why.contains(error));
        assert!(is_right, "{name}: {result:?}");
    }

    // The program was killed while it wrote its last line. That is no damage.
    let cut = &log[..log.len() - 5];
    has(
        &of(cut).unwrap(),
        &["The last line of the log is not complete, and is left out."],
    );
    // It was killed after the change, and before the answer. So nobody knows what the change
    // did, and the breakdown does not guess.
    let killed = numbered(&lines[..answered]);
    let text = of(&killed).unwrap();
    has(
        &text,
        &[
            "The log does not say that the run ended.",
            "Calls without an answer: 1",
        ],
    );
    assert!(row(&text, "`add`")[3].starts_with("not known"));
}

#[test]
fn a_breakdown_says_what_an_old_log_does_not_have() {
    let test = Test::new("breakdown_old", 1);
    test.start().unwrap();
    // Changes what the log says about each start of the runner.
    let old = |change: &dyn Fn(&mut Value)| -> String {
        let lines = test.log();
        let lines = lines.lines().map(|line| {
            let mut line: Value = serde_json::from_str(line).unwrap();
            line.pointer_mut("/event/runner/began").map(change);
            format!("{line}\n")
        });
        lines.collect()
    };
    let text = of(&old(&|began| {
        let options = began["settings"]["options"].as_object_mut().unwrap();
        options.remove("versions").unwrap();
        options.remove("commit").unwrap();
    }))
    .unwrap();
    has(
        &text,
        &[
            "- Tool: the log does not say",
            "- Git commit of the tool: the log does not say",
            "- Z3: the log does not say",
        ],
    );
    let text = of(&old(&|began| {
        began.as_object_mut().unwrap().remove("settings");
    }))
    .unwrap();
    has(
        &text,
        &[
            "- Budget: the log does not say",
            "- Weighted tokens: not known",
            "- Effort: the log does not say",
            "- Other settings: the log does not have them",
        ],
    );
    assert!(!text.contains("- Used:"));
}

/// The log of a run that began before the settings had versions and a commit.
#[test]
fn an_old_run_without_versions_continues_and_has_a_breakdown() {
    let test = Test::new("breakdown_old_continued", 1);
    let stop = [submit("add"), print(&[begun("session"), refused(401)])].concat();
    test.step(FIRST, 0, &stop);
    test.start().unwrap_err();
    let log = test.log();
    let old = log.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        let options = "/event/runner/began/settings/options";
        if let Some(options) = line.pointer_mut(options) {
            let options = options.as_object_mut().unwrap();
            options.remove("versions").unwrap();
            options.remove("commit").unwrap();
        }
        format!("{line}\n")
    });
    let old: String = old.collect();
    assert!(!old.contains("versions") && !old.contains("\"commit\""));
    fs::write(test.folder.join(RUN).join("log.jsonl"), old).unwrap();

    test.resume().unwrap();
    let text = of(&test.log()).unwrap();
    // The first part had an unknown version, and the second one has this one.
    has(
        &text,
        &[
            "- Tool: the log does not say",
            "- Git commit of the tool: the log does not say",
            "Times that it was continued: 1.",
            "- `versions`, from line ",
            "- `commit`, from line ",
            &search::Versions::current().z3,
            "The run ended. Agents worked on all entries.",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");
}

/// A rule for `ltu` covers `gtu` too, so the table does not say that no rule is known.
#[test]
fn a_comparison_with_swapped_operands_has_the_rules_of_the_other_one() {
    let mut test = Test::new("breakdown_swapped", 1);
    test.entries = vec!["`ltu`".into()];
    test.step(FIRST, 0, &[submit_text(LESS), finished("done")].concat());
    test.start().unwrap();
    let text = of(&test.log()).unwrap();
    for entry in ["`ltu`", "`gtu`"] {
        let cells = row(&text, entry);
        assert_eq!((cells[3], cells[6]), ("covered", "1"), "{entry}");
    }
    let lengths = &text[text.find("### By the shortest known rule").unwrap()..];
    assert!(row(lengths, "no known rule")[2].starts_with("0 of "));
}

const LESS: &str = "select less\n  (ltu $a $b)\n  SLTU rd=$dst ra=$a rb=$b";

/// Everything that an agent can write is asked about, wherever it would be.
#[test]
fn a_breakdown_withholds_what_may_not_be_shown() {
    let test = Test::new("breakdown_secret", 1);
    let secret = "SECRET";
    let script = [
        submit_text(&format!(
            "select {secret}\n  (add $a $b)\n  {secret} rd=$dst"
        )),
        report("general", "`add`", &format!("about {secret}")),
        report("giving_up", "`add`", &format!("because of {secret}")),
        finished(secret),
    ];
    test.step(FIRST, 0, &script.concat());
    test.start().unwrap();
    let log = test.log();
    assert!(of(&log).unwrap().matches(secret).count() >= 4);
    let text = with(&log, None, &|text| !text.contains(secret)).unwrap();
    assert!(!text.contains(secret), "{text}");
    assert!(text.matches("(withheld, see line ").count() >= 4, "{text}");
}

/// Changes each line of a log.
pub fn edited(log: &str, change: impl Fn(&mut Value)) -> String {
    let lines = log.lines().map(|line| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        change(&mut line);
        format!("{line}\n")
    });
    lines.collect()
}

/// Lines get new numbers, so that a log without some of them can be read.
fn numbered(lines: &[&str]) -> String {
    let lines = lines.iter().enumerate().map(|(number, line)| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        line["number"] = json!(number);
        format!("{line}\n")
    });
    lines.collect()
}

/// Rules for these operations as the result of the search, so that no test has to search.
fn searched(operations: &[&str]) -> search::Found {
    let rules = operations.iter().map(|operation| {
        let instruction = operation.to_uppercase();
        format!("select {operation}\n  ({operation} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b\n")
    });
    saved::found(model("toymin"), &rules.collect::<String>())
}

/// The log as it was before it had the states after the search.
fn without_states(log: &str) -> String {
    let old = edited(log, |line| {
        if let Some(checked) = line.pointer_mut("/event/search_checked") {
            checked.as_object_mut().unwrap().remove("states").unwrap();
        }
    });
    assert_ne!(old, log);
    old
}

/// The compiler does not notice if the rules of the search count as rules of an agent, which
/// would make the agent look better than it is.
#[test]
fn rules_of_the_search_never_count_as_rules_of_an_agent() {
    let test = Test::new("breakdown_search", 2);
    let stop = print(&[begun("session"), refused(401)]);
    test.step(FIRST, 0, &stop);
    test.start().unwrap_err();
    // The run is without the search. So the test does it, before the agent changes a rule.
    // The second rule with the same name is left out.
    let mut found = searched(&["sub", "and", "xor"]);
    let mut compared = found.compared.iter_mut();
    let xor = compared.find(|c| c.pattern == "(xor $a $b)").unwrap();
    xor.proved.push(xor.proved[0].clone());
    saved::save(&test.folder, &found);
    let run = harness::Run::resume(
        model("toymin"),
        &test.folder,
        RUN,
        &test.folder.join("rules"),
        test.harness.clone(),
    );
    run.unwrap().search(LIMIT).unwrap();
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[
            "- Submissions: 0, and 0 of them were accepted. Together they added 0 rules, and 0 are \
             left at the end",
            "- It added 3 rules to the run, and 3 are left at the end",
        ],
    );
    assert_eq!(row(&text, "`sub`")[3], "covered");
    assert_eq!(row(&text, "`add`")[3], "open");

    let give_up = report("giving_up", "`sub`", "nothing left to do");
    let script = [give_up, submit("add"), finished("done")].concat();
    test.default_step(&script);
    let outcome = test.resume().unwrap();
    let log = test.log();
    let text = of(&log).unwrap();
    assert!(outcome.spent > 0.0);
    let rate = 1.0 / (outcome.spent / 1e6);
    let numbers = [
        "and 1 of them were accepted. Together they added 1 rules, and 1 are left at the end",
        &format!("million weighted tokens: {rate:.1}\n"),
        "- It found 4 rules for ",
        "- It added 3 rules to the run, and 3 are left at the end",
        "- Rules that it found and left out: 1\n  - select xor (xor $a $b)",
        "another rule has the same name",
        "- `only_required`: false\n",
    ];
    has(&text, &numbers);
    for (entry, state, submissions) in [
        ("`add`", "covered", "1"),
        ("`sub`", "covered", "0"),
        ("`or`", "open", "0"),
    ] {
        let cells = row(&text, entry);
        assert_eq!((cells[3], cells[4]), (state, submissions), "{entry}");
    }
    for unknown in [
        "not known, because the log does not say",
        "(state not known)",
    ] {
        assert!(!text.contains(unknown), "{text}");
    }
    has(&text, &["For another reason: 0"]);

    // The numbers of an old log are the same, but nobody knows what the search covered.
    let text = of(&without_states(&log)).unwrap();
    has(&text, &numbers);
    has(
        &text,
        &[
            "The log is too old to say which entries they cover",
            "- `sub` (state not known): nothing left to do",
        ],
    );
    assert_eq!(row(&text, "`add`")[3], "covered");
    let cells = row(&text, "`sub`");
    assert!(cells[3].starts_with("not known"), "{cells:?}");
    assert_eq!((cells[4], cells[6]), ("0", "1"));
    assert!(row(&text, "arithmetic")[1].contains(" not known"));
}

#[test]
fn a_run_with_only_the_search_has_the_states_of_its_entries() {
    let test = Test::new("breakdown_only_search", 1);
    saved::save(&test.folder, &searched(&["add", "sub"]));
    let toymin = model("toymin");
    let run = harness::Run::start(toymin, &test.folder, RUN, test.harness.clone()).unwrap();
    run.finish_search(LIMIT, &test.folder.join("rules"), &versions(run.model()))
        .unwrap();
    let list = run.work_list().unwrap();
    drop(run);
    let text = of(&test.log()).unwrap();
    for entry in &list.entries {
        let state = harness::log::word(&entry.state);
        let name = entry.name.replace('|', "\\|");
        assert_eq!(row(&text, &name)[3], state, "{name}");
    }
    assert_eq!(row(&text, "`add`")[3], "covered");
    has(
        &text,
        &[
            "The run ended.",
            &format!("- Z3: {}", search::Versions::current().z3),
            "The log has no agents and no budget.",
            "Together they added 0 rules, and 0 are left at the end",
            "- It added 2 rules to the run, and 2 are left at the end",
        ],
    );
    let old = of(&without_states(&test.log())).unwrap();
    assert!(row(&old, "`add`")[3].starts_with("not known"));
}

/// Line N was written N seconds after the first one, so the times are easy to count.
#[test]
fn a_wait_for_a_limit_counts_although_the_run_stopped_during_it() {
    let mut test = Test::new("breakdown_wait", 1);
    test.settings.give_up_after = Duration::from_secs(1);
    let limit = print(&[begun("session"), limited(None)]) + "hang\n";
    test.default_step(&limit);
    test.start().unwrap_err();
    let stopped = test.lines().len();
    test.default_step(&finished("done"));
    test.resume().unwrap();
    let whole = test.log();
    let lines: Vec<_> = whole.lines().collect();
    let place = |lines: &[&str], what: &str| {
        let what = format!("\"{what}\"");
        let place = lines.iter().position(|line| line.contains(&what));
        place.unwrap_or_else(|| panic!("no line {what}"))
    };
    let waited = |lines: &[&str]| {
        let log = edited(&numbered(lines), |line| {
            line["milliseconds"] = json!(line["number"].as_u64().unwrap() * 1000);
        });
        let text = of(&log).unwrap();
        let start = "- Waiting for a rate limit: ";
        let line = text.lines().find_map(|line| line.strip_prefix(start));
        line.unwrap().to_owned()
    };
    let (pause, stop) = (place(&lines, "paused"), place(&lines, "stopped"));
    assert!(pause < stop && stop < stopped);
    let first = stop - pause;
    assert_eq!(waited(&lines[..stopped]), format!("{first}.0 s"));
    // The time between the stop and continuing is no wait.
    let (continued, end) = (place(&lines, "continued"), place(&lines, "unpaused"));
    let both = first + (end - continued);
    assert_eq!(waited(&lines), format!("{both}.0 s"));

    // The same wait without a stop. After `continued`, the runner began again.
    let whole = [&lines[..stop], &lines[continued + 2..]].concat();
    let wait = place(&whole, "unpaused") - pause;
    assert_eq!(waited(&whole), format!("{wait}.0 s"));

    // The program was killed, so no line says that it stopped.
    let killed = [&lines[..stop], &lines[stopped..]].concat();
    let both = (stop - 1 - pause) + (end - continued);
    assert_eq!(waited(&killed), format!("{both}.0 s"));
}

/// An earlier wrong rule with the same name says nothing about the one that is left.
#[test]
fn only_the_proofs_of_a_rule_of_the_run_say_whether_it_needed_the_helper() {
    let test = Test::new("breakdown_helper", 1);
    let script = [submit_with("add", "SUB"), submit("add"), finished("done")];
    test.step(FIRST, 0, &script.concat());
    test.start().unwrap();
    let log = test.log();
    // The proof helper does not exist yet, so the test writes its steps into the log.
    let helped = |is_accepted: bool| {
        let log = edited(&log, |line| {
            let Some(answered) = line.pointer_mut("/event/answered") else {
                return;
            };
            let is_refused = answered["refused"]
                .as_array()
                .is_some_and(|all| !all.is_empty());
            if is_refused != is_accepted {
                for proof in answered["proofs"].as_array_mut().into_iter().flatten() {
                    proof["hidden_steps"] = json!(["a step"]);
                }
            }
        });
        assert!(log.contains("a step"));
        of(&log).unwrap()
    };
    has(&helped(false), &["needed the proof helper: 0\n"]);
    has(&helped(true), &["needed the proof helper: 1\n"]);
}

/// One was refused, and another one replaced the other one.
#[test]
fn a_rule_that_is_not_in_the_run_did_not_need_the_helper() {
    let test = Test::new("breakdown_no_helper", 2);
    let toymin = model("toymin");
    let run = harness::Run::start(toymin, &test.folder, RUN, test.harness.clone()).unwrap();
    run.assign("agent", &test.entries).unwrap();
    let rule = |name: &str, operation: &str| {
        let text = format!("select {name}\n  ({operation} $a $b)\n  ADD rd=$dst ra=$a rb=$b");
        json!({ "rules": text })
    };
    let submit = |rule| run.call_json("agent", "submit_rule", &rule);
    let _ = submit(rule("refused", "sub"));
    submit(rule("replaced", "add")).unwrap();
    let changed = test.lines().into_iter().find_map(|line| match line.event {
        Event::Changed(change) => Some(change.call()),
        _ => None,
    });
    let mut last = rule("last", "add");
    last["replaces"] = json!([{ "number": changed.unwrap(), "name": "replaced" }]);
    submit(last).unwrap();
    drop(run);
    let log = edited(&test.log(), |line| {
        let proofs = line.pointer_mut("/event/answered/proofs");
        for proof in proofs.and_then(Value::as_array_mut).into_iter().flatten() {
            if proof["rule"] != "last" {
                proof["hidden_steps"] = json!(["a step"]);
            }
        }
    });
    assert_eq!(log.matches("a step").count(), 2);
    let text = of(&log).unwrap();
    has(
        &text,
        &[
            "- Submissions: 3, and 2 of them were accepted. Together they added 2 rules, and 1 are \
             left",
            "needed the proof helper: 0\n",
        ],
    );
}

/// Each program once. Only the log says that the compiler has a register class too many.
#[test]
fn a_breakdown_names_the_programs_that_compile_stopped() {
    let test = Test::new("breakdown_compile_stopped", 1);
    test.start().unwrap();
    let log = test.log();
    let mut lines: Vec<_> = log.lines().collect();
    let stopped = |program: &str| noted(json!({ "stopped": program }));
    let classes = json!({ "version": 1, "warning": "the cycles may differ" });
    let more = [
        stopped("crc32 at -O2"),
        stopped("crc32 at -Os"),
        stopped("crc32 at -O2"),
        noted(json!({ "unneeded_classes": classes })),
    ];
    lines.extend(more.iter().map(String::as_str));
    let text = of(&numbered(&lines)).unwrap();
    for program in ["crc32 at -O2", "crc32 at -Os"] {
        assert_eq!(text.matches(program).count(), 1, "{text}");
    }
    has(&text, &["**`compile` stopped a program at its limit"]);
    assert!(!text.contains("may differ"), "{text}");
    assert!(!of(&log).unwrap().contains("stopped a program"));
}

/// A line of a log.
fn noted(note: Value) -> String {
    let event = json!({ "compiler_noted": { "call": null, "note": note } });
    json!({ "number": 0, "milliseconds": 0, "event": event }).to_string()
}

/// The log has tokens only for each agent, so nobody knows which entry they were for.
#[test]
fn tokens_of_an_agent_with_entries_of_several_rows_are_shared() {
    let mut test = Test::new("breakdown_shared", 2);
    test.settings.open.group_size = 2;
    test.step(FIRST, 0, &[submit("add"), finished("done")].concat());
    test.start().unwrap();
    // The runner gives an agent only one kind, so the test changes one entry in the log.
    let log = edited(&test.log(), |line| {
        if let Some(groups) = line.pointer_mut("/event/runner/round/groups")
            && groups[0].as_array().unwrap().len() == 2
        {
            groups[0][1] = json!("`eq`");
        }
    });
    assert!(log.contains("[\"`add`\",\"`eq`\"]"));
    let spent = |text: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix("- Used: "));
        line.unwrap().split(' ').next().unwrap().to_owned()
    };
    // Only the first round, in which the agent had both.
    let first: Vec<_> = log
        .lines()
        .take_while(|line| !line.contains("round2-"))
        .collect();
    let text = of(&(first.join("\n") + "\n")).unwrap();
    let shared = format!("0, and {} together with others", spent(&text));
    for name in ["arithmetic", "comparisons and branches"] {
        assert_eq!(row(&text, name)[5], shared, "{name}");
    }
    assert_eq!(row(&text, "the rest")[5], "0");
}

#[test]
fn a_breakdown_names_the_right_line_and_shows_no_part_of_a_word() {
    let test = Test::new("breakdown_texts", 1);
    // The limit for a text is in the middle of the last word.
    let long = "word ".repeat(119) + "secretive";
    let script = [
        report("general", "`add`", &long),
        print(&[begun("session"), refused(401)]),
    ];
    test.step(FIRST, 0, &script.concat());
    test.start().unwrap_err();
    let log = test.log();
    let text = of(&log).unwrap();
    has(&text, &["word word ... (cut, see line "]);
    assert!(!text.contains("secre"));

    // Something is in the log after the reason of the stop.
    let stop = log.lines().position(|line| line.contains("\"stopped\""));
    let stop = stop.unwrap() + 1;
    let session = log.lines().find(|line| line.contains("\"session\":{"));
    let last: Vec<_> = log.lines().chain([session.unwrap()]).collect();
    let later = numbered(&last);
    let is_reason = |text: &str| text.contains("401");
    let text = with(&later, None, &|text| !is_reason(text)).unwrap();
    let start = "The run stopped before its end, and can go on: ";
    has(
        &text,
        &[&format!("{start}(withheld, see line {stop} of the log)")],
    );
}

/// An optimization has no report of its own yet, but its log can be read, wherever it ends.
#[test]
fn a_breakdown_reads_the_log_of_an_optimization() {
    const RULE: &str = "select add_sub\n  (add (sub $a $b) $b)\n  MOV rd=$dst ra=$a";
    let change = json!({ "rules": RULE, "replaces": [], "note": "idea" });
    let note = json!({ "name": "idea", "text": "" });
    let numbers = json!({ "cycles": 9, "instructions": 8, "bytes": 7 });
    let failed = json!({ "problem": "wrong_result", "why": "it printed something else" });
    let too_long = json!({ "problem": "too_long", "why": "" });
    let changed = json!({ "files": 1, "compared": 2, "groups": 0 });
    let measured = json!({
        "version": 0,
        "programs": [
            { "name": "first", "group": null,
              "levels": [[&too_long, &numbers], [&numbers, &numbers]] },
            { "name": "second", "group": null,
              "levels": [[&numbers, &numbers], [&numbers, &failed]] },
        ],
        "groups": [], "totals": [null, null], "changed": [&changed, &changed, &changed],
        "has_unneeded_classes": false, "broken_functions": [], "notes": [], "ran": 1, "stored": 1,
        "milliseconds": { "prepare": 1, "accepted": 1, "submission": 1 },
    });
    let events = [
        json!({ "optimizes": {
            "isa": "toymin", "run": RUN, "proof_seconds": 60.0, "question_seconds": 60.0,
            "prover": search::Versions::current(), "versions": {}, "has_areas": true,
            "rules": [{ "text": "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b", "line": 3 }],
            "not_checked": [], "proofs": [], "stack_pointer": [],
        } }),
        json!({ "optimization": { "began": { "agent": "a", "area": "sums" } } }),
        json!({ "called": {
            "agent": "a", "call": { "tool": "submit_change", "arguments": change },
        } }),
        json!({ "optimization": { "submitted": {
            "call": 2, "agent": "a", "number": 1, "replaced": [], "note": note,
        } } }),
        json!({ "answered": {
            "call": 2, "answer": { "Ok": { "submission": 1, "state": "waits_for_proof" } },
            "milliseconds": 1, "proofs": [], "stack_pointer": [], "refused": [], "limit": null,
        } }),
        json!({ "optimization": { "moved": {
            "submission": 2, "to": { "proved": { "rules": [] } }, "proofs": [], "stack_pointer": [],
        } } }),
        json!({ "optimization": { "measured": {
            "submission": 2, "result": { "compared": measured },
        } } }),
    ];
    let log_of = |events: &[Value]| -> Vec<String> {
        let lines = events.iter().enumerate().map(|(number, event)| {
            json!({ "number": number, "milliseconds": number, "event": event }).to_string() + "\n"
        });
        lines.collect()
    };
    let lines = log_of(&events);
    let wrong = "**A compiled program gave a wrong result in a measurement: second at -Os with \
                 the submission.**";
    for count in 1..=lines.len() {
        let text = of(&lines[..count].concat()).unwrap_or_else(|error| panic!("{count}: {error}"));
        // Before everything else in the report.
        let place = text.find(wrong);
        assert_eq!(place.is_some(), count == lines.len(), "{text}");
        assert!(place < text.find("Written by"), "{text}");
        has(
            &text,
            &["cannot count its submissions yet", "- Limits: 60 seconds"],
        );
    }
    // Q596: a `combine` rule is only counted. Without that, this one would be one for `add`.
    const COMBINE: &str = "combine turned\n  (add $a $b)\n  (add $b $a)";
    let with_rule = |rule: &str| {
        let mut events = events.to_vec();
        events[2]["called"]["call"]["arguments"]["rules"] = json!(rule);
        events.push(json!({ "changed": { "call": 2, "removed": [], "added": [rule] } }));
        of(&log_of(&events).concat()).unwrap()
    };
    let (select, combine) = (with_rule(RULE), with_rule(COMBINE));
    let line = "- `combine` rules at the end: 1. They change operations";
    assert!(!select.contains("`combine`"), "{select}");
    has(
        &combine,
        &[line, "Together they added 1 rules, and 2 are left"],
    );
    // This `select` rule is for no entry, so nothing else is another one.
    let others = combine.lines().filter(|other| !other.starts_with(line));
    assert_eq!(
        others.collect::<Vec<_>>(),
        select.lines().collect::<Vec<_>>()
    );

    // The tool removes a rule before the agents begin, so nobody has called `accept`.
    let tried = json!({ "optimization": { "tried_without": {
        "version": 0, "entries": ["`add`"], "rules": ["add"], "uncovered": [],
        "result": { "measured": { "compared": &measured } },
    } } });
    let change = |line: u64, added: Value| {
        let changed = json!({ "call": line, "removed": ["add"], "added": added });
        of(&log_of(&[
            events[0].clone(),
            tried.clone(),
            json!({ "changed": changed }),
        ])
        .concat())
    };
    let text = change(1, json!([])).unwrap();
    has(&text, &["second at -Os without the rules of `add`"]);
    let error = change(1, json!([RULE])).unwrap_err();
    assert!(error.contains("the tool added rules"), "{error}");
    change(0, json!([])).unwrap_err();

    let replaced = "One rule of the run was replaced before the start: the prover refuses `old`";
    let text = of(&lines.concat()).unwrap();
    has(&text, &["- Nobody had `time_shares` or the shares"]);
    let mut shares = events[0].clone();
    shares["optimizes"]["shows_shares"] = true.into();
    let shares = of(&log_of(&[shares]).concat()).unwrap();
    has(
        &shares,
        &["- Agents and the orchestrator had `time_shares`"],
    );
    assert!(!text.contains(replaced), "{text}");
    let mut again = events[0].clone();
    again["optimizes"]["searched_again"] = json!({
        "optimization": "first", "old_name": "old", "old": { "text": "select old", "line": 3 },
        "reason": "it is wrong for 5", "lines_of_run": 9, "old_prover": search::Versions::current(),
        "prover": search::Versions::current(), "new_name": "search.new", "new": "select search.new",
    });
    let text = of(&log_of(&[again]).concat()).unwrap();
    has(&text, &[replaced, "found `search.new` instead"]);
    // Another program was stopped, so this is no result, but the wrong one is still first.
    let failure = |program: &str, problem: &str| {
        json!({
            "program": program, "level": "-Os", "is_new": true, "problem": problem, "why": "",
        })
    };
    let failures = [
        failure("second", "wrong_result"),
        failure("third", "tool_failed"),
    ];
    let mut stopped = events[..6].to_vec();
    stopped.extend([
        json!({ "compiler_failed": { "call": 2, "why": "signal: 11", "wrong_program": null } }),
        json!({ "optimization": { "measured": {
            "submission": 2, "result": { "tool_failed": { "failures": failures } },
        } } }),
    ]);
    let text = of(&log_of(&stopped).concat()).unwrap();
    assert!(text.find(wrong) < text.find("Written by"), "{text}");
    has(
        &text,
        &[
            wrong,
            "`compile` or a measurement failed 1 times",
            "signal: 11",
        ],
    );
    let twice = [
        &*lines[0],
        &lines[0].replace("\"number\":0", "\"number\":1"),
    ]
    .concat();
    assert!(of(&twice).unwrap_err().contains("a second time"));
}

/// The log of a run names no others.
fn no_other<'l>(_: Option<&str>) -> Result<std::borrow::Cow<'l, [harness::log::Line]>, String> {
    panic!("another log was read")
}

/// Q220: `vb generate` does not read the log, so only this finds a wrong origin.
#[test]
fn the_files_of_a_run_must_have_the_origins_of_its_log() {
    let test = Test::new("breakdown_origins", 2);
    saved::save(&test.folder, &searched(&["sub", "and"]));
    let model = model("toymin");
    let run = harness::Run::start(model, &test.folder, RUN, test.harness.clone()).unwrap();
    run.search(LIMIT).unwrap();
    run.assign("a", &["`add`".into()]).unwrap();
    let rule = json!({ "rules": "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b" });
    run.call_json("a", "submit_rule", &rule).unwrap();
    let all = test.folder.join("rules");
    run.finish(&all, &versions(model)).unwrap();
    drop(run);

    let files = harness::files_of(&all, "toymin", RUN);
    let read = |name: &str| fs::read_to_string(files.join(name)).unwrap();
    let (rules, proofs) = (read("toymin.rules"), read("toymin.proofs"));
    let log = test.log();
    let compare = |log: &str, name: &str, rules: &str, proofs: &str| {
        let lines = parse(complete(log.as_bytes())).unwrap();
        origins(model, name, &lines, Some(rules), Some(proofs), &no_other).unwrap()
    };
    let mismatch = |rules: &str, proofs: &str, parts: &[&str]| {
        let Origins::Mismatch(found) = compare(&log, RUN, rules, proofs) else {
            panic!("no mismatch: {parts:?}")
        };
        assert_eq!(found.len(), parts.len(), "{found:?}");
        has(&found.join("\n"), parts);
    };
    assert_eq!(compare(&log, RUN, &rules, &proofs), Origins::Same);

    // A later part of the run was stopped before it wrote its files. Once it has ended, they must
    // have its rules.
    let [better, change, end] = later_part(log.lines().count());
    let stopped = [&*log, &better, &change].concat();
    assert_eq!(compare(&stopped, RUN, &rules, &proofs), Origins::Same);
    let ended = compare(&[stopped, end].concat(), RUN, &rules, &proofs);
    assert!(matches!(ended, Origins::Mismatch(_)), "{ended:?}");

    let (by_search, by_llm) = (format!(" search:{RUN}\n"), format!(" llm:{RUN}\n"));
    assert_eq!(proofs.matches(&by_search).count(), 2, "{proofs}");
    assert_eq!(proofs.matches(&by_llm).count(), 1, "{proofs}");
    let swapped = proofs.replace(&by_search, " ?\n");
    let swapped = swapped
        .replace(&by_llm, &by_search)
        .replace(" ?\n", &by_llm);
    let says =
        |file: &str, log: &str| format!("says `{file}:{RUN}`, and the log says `{log}:{RUN}`: ");
    mismatch(
        &rules,
        &swapped,
        &[
            &(says("search", "llm") + "`add`"),
            &(says("llm", "search") + "`sub`, `and`"),
        ],
    );
    // Only one, and one that is not from a run.
    let one = proofs.replacen(&by_search, &by_llm, 1);
    mismatch(&rules, &one, &[&says("llm", "search")]);
    let by_hand = proofs.replacen(&by_llm, " hand-written\n", 1);
    mismatch(&rules, &by_hand, &["says `hand-written`, and the log says"]);

    // Another run with the same rules.
    let other = proofs.replace(&format!(":{RUN}\n"), ":other\n");
    mismatch(&rules, &other, &["says `llm:other`", "says `search:other`"]);

    let without = |text: &str| {
        let parts = text.trim_end().split("\n\n");
        let parts: Vec<_> = parts.filter(|part| !part.contains("select add")).collect();
        parts.join("\n\n") + "\n"
    };
    let fewer = without(&rules);
    assert_ne!(fewer, rules);
    let lines = proofs.split_inclusive('\n');
    let fewer_proofs: String = lines.filter(|line| !line.starts_with("add ")).collect();
    let lacks = "the rule file lacks these rules of the log: `add`";
    mismatch(&fewer, &fewer_proofs, &[lacks]);
    mismatch(
        &fewer,
        &proofs,
        &[lacks, "only the file with the proofs has"],
    );
    mismatch(
        &rules,
        &fewer_proofs,
        &["does not have exactly these rules: `add`"],
    );

    let more = format!("{rules}\nselect more\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n");
    mismatch(
        &more,
        &proofs,
        &["the log does not have these rules: `more`"],
    );
    let changed = rules.replacen("ADD rd=$dst ra=$a rb=$b", "ADD rd=$dst ra=$b rb=$a", 1);
    assert_ne!(changed, rules);
    mismatch(
        &changed,
        &proofs,
        &["the log has other rules with these names: `add`"],
    );
    mismatch("select", &proofs, &["the rule file cannot be read"]);
    mismatch(
        &rules,
        proofs.trim_end(),
        &["the file with the proofs cannot be read"],
    );

    // Q568: the order can decide which rule the compiler takes.
    let mut parts: Vec<_> = rules.trim_end().split("\n\n").collect();
    parts.swap(0, 1);
    let other = parts.join("\n\n") + "\n";
    mismatch(&other, &proofs, &["the rules of the log in another order"]);

    // The entry is about another rule with this name.
    let line = proofs
        .lines()
        .find(|line| line.starts_with("add "))
        .unwrap();
    let hash = line.split(' ').nth(1).unwrap();
    let other = proofs.replace(hash, &"0".repeat(64));
    mismatch(
        &rules,
        &other,
        &["does not have exactly these rules: `add`"],
    );

    // An incomplete line at the end changes nothing.
    let cut = format!("{log}{{\"number\":");
    assert_eq!(compare(&cut, RUN, &rules, &proofs), Origins::Same);

    // A later `vb prove` can change versions and answers (Q567).
    let first = proofs.lines().next().unwrap();
    let prover = first.split(' ').nth(1).unwrap();
    let later = proofs.replacen(prover, &"0".repeat(64), 1);
    let later = later.replacen(" proved bits ", " unknown ", 1);
    assert!(later != proofs && later.contains(" unknown "), "{later}");
    assert_eq!(compare(&log, RUN, &rules, &later), Origins::Same);

    // Without one of the files.
    let without_files = |log: &str| {
        let lines = parse(complete(log.as_bytes())).unwrap();
        origins(model, RUN, &lines, None, None, &no_other).unwrap()
    };
    assert_eq!(without_files(&log), Origins::NoFiles);
    // Any file is one too many if the log has no line about it.
    let start = parse(log.split_inclusive('\n').next().unwrap().as_bytes()).unwrap();
    for (rules, proofs) in [(Some(&*rules), None), (None, Some(&*proofs))] {
        let found = origins(model, RUN, &start, rules, proofs, &no_other).unwrap();
        assert_eq!(found, Origins::UnknownFiles);
    }
    // The log ends at any place. After the line about the files, they are compared.
    let ends: Vec<_> = log.match_indices('\n').map(|(end, _)| end + 1).collect();
    let writing = log.lines().position(|line| line.contains("\"writing\""));
    let writing = writing.unwrap();
    assert!(writing + 1 < ends.len());
    for (number, end) in ends.iter().enumerate() {
        let (with, without) = match number < writing {
            // Q568: the log must say that the run wrote them.
            true => (Origins::UnknownFiles, Origins::NothingWritten),
            false => (Origins::Same, Origins::NoFiles),
        };
        // Also if a part of the next line is there.
        let next = (end + 9).min(log.len());
        for cut in [&log[..*end], &log[..next]] {
            assert_eq!(compare(cut, RUN, &rules, &proofs), with, "{number}");
            assert_eq!(without_files(cut), without, "{number}");
        }
    }
}

/// Q567: what a run changed after it wrote its files is not in them, and that is no mistake.
#[test]
fn a_run_that_was_killed_is_compared_with_the_log_up_to_its_files() {
    let test = Test::new("breakdown_origins_killed", 1);
    let model = model("toymin");
    let run = harness::Run::start(model, &test.folder, RUN, test.harness.clone()).unwrap();
    run.assign("a", &["`add`".into(), "`sub`".into()]).unwrap();
    let submit = |name: &str, instruction: &str| {
        let rule = binary_rule(name, instruction);
        run.call_json("a", "submit_rule", &json!({ "rules": rule }))
            .unwrap();
    };
    submit("add", "ADD");
    let all = test.folder.join("rules");
    run.write_unfinished(&all, &versions(model)).unwrap();
    submit("sub", "SUB");
    let files = harness::files_of(&all, "toymin", RUN);
    let read = |name: &str| fs::read_to_string(files.join(name)).unwrap();
    let (rules, proofs) = (read("toymin.rules"), read("toymin.proofs"));
    let log = test.log();
    let lines = parse(log.as_bytes()).unwrap();
    assert!(!rules.contains("select sub") && log.contains("select sub"));
    let compare =
        |proofs: &str| origins(model, RUN, &lines, Some(&rules), Some(proofs), &no_other).unwrap();
    assert_eq!(compare(&proofs), Origins::Same);
    let wrong = proofs.replace(" llm:", " search:");
    assert!(matches!(compare(&wrong), Origins::Mismatch(_)));
}

#[test]
fn a_run_is_compared_with_its_last_files_and_also_without_a_line_about_them() {
    let test = Test::new("breakdown_origins_twice", 1);
    let model = model("toymin");
    let run = harness::Run::start(model, &test.folder, RUN, test.harness.clone()).unwrap();
    run.assign("a", &["`add`", "`sub`", "`and`"].map(String::from))
        .unwrap();
    let submit = |name: &str, instruction: &str| {
        let rule = binary_rule(name, instruction);
        run.call_json("a", "submit_rule", &json!({ "rules": rule }))
            .unwrap();
    };
    let all = test.folder.join("rules");
    let files = harness::files_of(&all, "toymin", RUN);
    let read = || {
        ["rules", "proofs"].map(|end| {
            let file = files.join(format!("toymin.{end}"));
            fs::read_to_string(file).unwrap()
        })
    };
    let compare = |log: &str, files: Option<&[String; 2]>| {
        let lines = parse(log.as_bytes()).unwrap();
        let [rules, proofs] = [0, 1].map(|one| files.map(|files| &*files[one]));
        origins(model, RUN, &lines, rules, proofs, &no_other).unwrap()
    };
    let is_mismatch = |found| assert!(matches!(found, Origins::Mismatch(_)), "{found:?}");
    submit("add", "ADD");
    run.write_unfinished(&all, &versions(model)).unwrap();
    let first = read();
    submit("sub", "SUB");
    run.write_unfinished(&all, &versions(model)).unwrap();
    let second = read();
    submit("and", "AND");
    assert_eq!(compare(&test.log(), Some(&second)), Origins::Same);
    is_mismatch(compare(&test.log(), Some(&first)));
    run.finish(&all, &versions(model)).unwrap();
    let last = read();
    assert_eq!(compare(&test.log(), Some(&last)), Origins::Same);
    is_mismatch(compare(&test.log(), Some(&second)));

    // Older finished runs have no line about their files.
    let old = edited(&test.log(), |line| {
        if line["event"].get("writing").is_some() {
            line["event"] = json!("ending");
        }
    });
    assert!(!old.contains("\"writing\""));
    assert_eq!(compare(&old, None), Origins::NoFiles);
    assert_eq!(compare(&old, Some(&last)), Origins::Same);
    is_mismatch(compare(&old, Some(&second)));
}

fn binary_rule(name: &str, instruction: &str) -> String {
    format!("select {name}\n  ({name} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b")
}
