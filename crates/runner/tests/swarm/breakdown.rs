//! The breakdown of runs with the scripted client. Its numbers are compared with what the
//! runner itself reported, or with what the script did.
use harness::log::{complete, parse};
use runner::breakdown::{Options, breakdown};

use super::*;

/// The breakdown of these bytes of a log.
fn of(log: &str) -> Result<String, String> {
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
    };
    let is_cut = whole.len() < log.len();
    breakdown(model("toymin"), &parse(whole)?, is_cut, &options)
}

#[track_caller]
fn has(text: &str, parts: &[&str]) {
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
            "- Model: a-model",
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
    // Lines get new numbers, so that only what they say is wrong.
    let numbered = |lines: &[&str]| -> String {
        let lines = lines.iter().enumerate().map(|(number, line)| {
            let mut line: Value = serde_json::from_str(line).unwrap();
            line["number"] = json!(number);
            format!("{line}\n")
        });
        lines.collect()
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

/// The compiler does not notice if the rules of the search count as rules of an agent, which
/// would make the agent look better than it is.
#[test]
fn rules_of_the_search_never_count_as_rules_of_an_agent() {
    let test = Test::new("breakdown_search", 1);
    let stop = print(&[begun("session"), refused(401)]);
    test.step(FIRST, 0, &stop);
    test.start().unwrap_err();
    // The runner does not search yet, so the test does it before the agent changes a rule.
    let rule = |name: &str, operation: &str| {
        let instruction = operation.to_uppercase();
        format!("select {name}\n  ({operation} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b\n")
    };
    let rules = [
        rule("sub", "sub"),
        rule("and", "and"),
        rule("xor", "xor"),
        // This name is taken, so the rule is left out.
        rule("xor", "xor"),
    ];
    let toymin = model("toymin");
    let mut compared: Vec<_> = search::pattern::patterns()
        .iter()
        .map(|pattern| search::Compared {
            pattern: pattern.node.text(toymin),
            proved: vec![],
            undecided: vec![],
        })
        .collect();
    compared[0].proved = rules.to_vec();
    let found = search::Found::complete(toymin, LIMIT, compared);
    fs::write(test.folder.join(RUN).join("search.json"), found.save()).unwrap();
    let run = harness::Run::resume(toymin, &test.folder, RUN, test.harness.clone()).unwrap();
    run.search(LIMIT).unwrap();
    drop(run);
    let text = of(&test.log()).unwrap();
    has(
        &text,
        &[
            "- Submissions: 0, and 0 of them were accepted. Together they added 0 rules, and 0 are \
             left at the end",
            "- It added 3 rules to the run, and 3 are left at the end",
        ],
    );

    let script = [submit("add"), finished("done")].concat();
    test.default_step(&script);
    let outcome = test.resume().unwrap();
    let text = of(&test.log()).unwrap();
    assert!(outcome.spent > 0.0);
    let rate = 1.0 / (outcome.spent / 1e6);
    has(
        &text,
        &[
            "and 1 of them were accepted. Together they added 1 rules, and 1 are left at the end",
            &format!("million weighted tokens: {rate:.1}\n"),
            "- It found 4 rules for ",
            "- It added 3 rules to the run, and 3 are left at the end",
            "- Rules that it found and left out: 1\n  - select xor (xor $a $b)",
            "another rule has the same name",
            "- `only_required`: false\n",
        ],
    );
    // Only the answer to the agent says what is covered.
    let cells = row(&text, "`add`");
    assert_eq!((cells[3], cells[4]), ("covered", "1"));
    let cells = row(&text, "`sub`");
    assert!(cells[3].starts_with("not known"), "{cells:?}");
    assert_eq!((cells[4], cells[6]), ("0", "1"));
    assert!(row(&text, "arithmetic")[1].contains(" not known"));
}
