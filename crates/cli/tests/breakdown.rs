//! `vb breakdown`, and what it may not show before the last run.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use cli::{benchmark, targets, unseen::WARNING_NAMES};
use harness::{
    Run, Settings,
    log::{Contradiction, RunnerEvent, RunnerSettings},
};
use model::TargetModel;
use proofs::{Origin, ProofFile, Versions};
use rules::test::About;
use serde_json::json;

fn toymin() -> TargetModel<'static> {
    let mut all = targets().into_iter();
    let (machine, abi) = all.find(|(machine, _)| machine.name == "toymin").unwrap();
    let (machine, abi) = Box::leak(Box::new((machine, abi)));
    TargetModel::derive(machine, abi).unwrap()
}

/// Writes the log of a run with these reports of an agent, and returns the folder with it.
fn run_with(name: &str, reports: &[String]) -> PathBuf {
    run_until(name, reports, true)
}

fn run_until(name: &str, reports: &[String], is_finished: bool) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("breakdown-{name}"));
    let _ = fs::remove_dir_all(&folder);
    let model = toymin();
    let settings = Settings::new(Duration::from_secs(60));
    let run = Run::start(&model, &folder, "run", settings).unwrap();
    for text in reports {
        let report = json!({ "kind": "general", "text": text });
        run.call_json("agent", "report_problem", &report).unwrap();
    }
    if is_finished {
        finish(&run, &folder);
    }
    folder
}

/// What the command prints, and whether it succeeded.
fn breakdown(folder: &PathBuf, arguments: &[&str]) -> (String, bool) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.arg("breakdown").args(arguments);
    // Its files are in `rules` there.
    command.current_dir(folder).env("VB_RUNS", folder);
    let output = command.output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (text, output.status.success())
}

/// Ends the run, which writes its files.
fn finish(run: &Run, folder: &Path) {
    let versions = Versions::new(run.model(), "toy-isas").unwrap();
    run.finish(&folder.join("rules"), &versions).unwrap();
}

/// How somebody can write a name: other capitals, a separator at any place, and right after
/// an escaped line break.
fn spellings(name: &str) -> [String; 6] {
    let (start, end) = name.split_at(name.len() / 2);
    [
        name.into(),
        name.to_uppercase(),
        format!("{start}-{end}"),
        format!("{start} {end}"),
        format!("{}_{end}.c", start.to_uppercase()),
        format!("a line\\n{name}"),
    ]
}

/// What the review of the breakdown found.
const REVIEWED: [&str; 7] = [
    "CRC-32",
    "crc 32",
    "crc_32.c",
    "TACLe-Bench",
    "TACLe Bench",
    "quick sort",
    "binary search",
];

/// Nobody may know which programs are hidden, so no program and no suite is named.
#[test]
fn a_breakdown_has_nothing_about_hidden_programs_or_an_unseen_isa() {
    let groups = benchmark::read(benchmark::LIST).unwrap();
    let programs = groups.iter().flat_map(|group| &group.programs);
    let mut secrets: Vec<_> = programs
        .flat_map(|program| [program.suite, program.name])
        .chain(WARNING_NAMES.iter().copied())
        .map(str::to_owned)
        .collect();
    secrets.sort();
    secrets.dedup();
    // Each secret has a report of its own, with a word that only this report has.
    let mut spellings: Vec<_> = secrets
        .iter()
        .flat_map(|secret| spellings(secret))
        .collect();
    spellings.extend(REVIEWED.map(str::to_owned));
    let reports = spellings.iter().enumerate();
    let reports =
        reports.map(|(number, secret)| format!("marker{number}. It is slow in {secret}, 5% more"));
    let mut reports: Vec<_> = reports.collect();
    reports.push("a harmless report".into());
    let home = std::env::home_dir().unwrap();
    reports.push(format!("markerhome {}/file", home.display()));
    let folder = run_with("secrets", &reports);
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done);
    assert!(text.contains("a harmless report"));
    // Without the text, because it can be about an unseen ISA.
    for number in 0..spellings.len() {
        assert!(
            !text.contains(&format!("marker{number}.")),
            "report {number}"
        );
    }
    assert!(!text.contains("markerhome") && !text.contains(home.to_str().unwrap()));
    let withheld = text.matches("(withheld, see line ").count();
    assert_eq!(withheld, reports.len() - 1);
    for name in WARNING_NAMES {
        assert!(!text.to_lowercase().contains(&name.to_lowercase()));
    }
}

/// The suite of the libraries for devices has a name that nobody writes by accident.
#[test]
fn an_ordinary_word_is_not_the_name_of_a_suite() {
    let reports = ["slow in most applications", "slow in the device libraries"];
    let folder = run_with("ordinary-word", &reports.map(str::to_owned));
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done);
    assert!(text.contains(reports[0]), "{text}");
    assert!(!text.contains(reports[1]), "{text}");
    assert_eq!(text.matches("(withheld, see line ").count(), 1, "{text}");
}

/// The text is in every place of a log where an agent, a program or an option can put it.
#[test]
fn a_program_is_named_in_no_part_of_a_breakdown() {
    let groups = benchmark::read(benchmark::LIST).unwrap();
    // One with a separator in its name, one with a number, and one that is a normal word.
    for name in ["aha-mont64", "crc32", "cover"] {
        let is_listed = |group: &benchmark::Group| group.programs.iter().any(|p| p.name == name);
        assert!(groups.iter().any(is_listed), "{name}");
        // Names of rules have no `-`, and are often longer than the program's name.
        let rule = format!("{}_loop", name.replace('-', "_").to_uppercase());
        let folder = run_until(&format!("everywhere-{name}"), &[], false);
        let log = folder.join("run/log.jsonl");
        write_everywhere(&folder, name, &rule);
        let (text, is_done) = breakdown(&folder, &["run"]);
        assert!(is_done, "{name}");
        let is_named = |text: &str| {
            let text = text.to_lowercase();
            text.contains(name) && name != "cover"
                || text.contains(&rule.to_lowercase())
                || text.contains(&format!("in {name}"))
        };
        assert!(!is_named(&text), "{text}");
        assert!(!benchmark::names_program(&text).unwrap(), "{text}");
        // They were in the log, and are counted.
        assert!(text.matches("(withheld, see line ").count() >= 9, "{text}");
        assert!(text.contains("and 1 of them were accepted"), "{text}");
        assert!(text.contains("| `not_yours` | 1 |"), "{text}");

        // Errors about a damaged log quote it.
        let whole = fs::read_to_string(&log).unwrap();
        for (what, damaged) in [
            (
                "a line",
                whole.replacen("\"answered\"", &format!("\"{rule}\""), 1),
            ),
            (
                "a rule",
                whole.replacen("ADD rd=$dst", &format!("{rule} rd=$dst"), 9),
            ),
        ] {
            assert_ne!(damaged, whole);
            fs::write(&log, damaged).unwrap();
            let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
            command.args(["breakdown", "run"]).env("VB_RUNS", &folder);
            let output = command.output().unwrap();
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(
                !output.status.success() && output.stdout.is_empty(),
                "{what}"
            );
            assert!(error.contains("is withheld"), "{what}: {error}");
            assert!(!is_named(&error), "{what}: {error}");
        }
        // And neither can the run itself have such a name.
        let (text, is_done) = breakdown(&folder, &[&rule]);
        assert!(!is_done && text.is_empty());
    }
}

/// Adds lines to the log that all have this name, in texts and as the name of a rule.
fn write_everywhere(folder: &std::path::Path, name: &str, rule: &str) {
    let model = toymin();
    let settings = Settings::new(Duration::from_secs(60));
    let run = Run::resume(&model, folder, "run", &folder.join("rules"), settings).unwrap();
    let words = format!("this is slow in {name}, {rule}");
    let add = |operation: &str, instruction: &str| {
        let text =
            format!("select {rule}\n  ({operation} $a $b)\n  {instruction} rd=$dst ra=$a rb=$b");
        json!({ "rules": text })
    };
    run.assign("agent", &["`add`".into(), "`sub`".into()])
        .unwrap();
    // Wrong, for another agent, in no format, and right.
    let submit = |rules| {
        // A refusal is an error here. The test looks at the counts.
        let _ = run.call_json("agent", "submit_rule", &rules);
    };
    submit(add("add", "SUB"));
    submit(add("and", "AND"));
    submit(json!({ "rules": format!("select {rule} {name}") }));
    submit(json!({ rule: words }));
    submit(add("add", "ADD"));
    let _ = run.call_json("agent", "check", &add("sub", "ADD"));
    let _ = run.call_json("agent", rule, &json!({}));
    for (kind, entry) in [("general", "`add`"), ("giving_up", "`sub`")] {
        let report = json!({ "kind": kind, "entry": entry, "text": words });
        let _ = run.call_json("agent", "report_problem", &report).unwrap();
    }
    let agent = || "agent".to_owned();
    let text = || words.clone();
    let settings = RunnerSettings {
        budget: 1000.0,
        previous_budget: None,
        options: json!({
            "effort": text(),
            "option": text(),
            "commit": { "hash": text(), "is_changed": false },
            "versions": { "tool": text(), "z3": text(), "specification": text() },
        }),
    };
    for event in [
        RunnerEvent::Began {
            version: text(),
            model: text(),
            cache: "5m".into(),
            variables: vec![text()],
            settings: Some(settings),
        },
        RunnerEvent::Agent {
            agent: agent(),
            round: 0,
            group: 0,
            system: text(),
            first_message: text(),
            tools: text(),
        },
        RunnerEvent::Message {
            agent: agent(),
            message: text(),
        },
        RunnerEvent::Replaced {
            agent: agent(),
            note: Some(text()),
        },
        RunnerEvent::Failed {
            agent: agent(),
            reason: text(),
        },
        RunnerEvent::Lost {
            agent: agent(),
            reason: text(),
        },
        RunnerEvent::GroupEnded {
            round: 0,
            group: 0,
            reason: text(),
        },
        RunnerEvent::Stopped { reason: text() },
    ] {
        run.record_runner(event).unwrap();
    }
    finish(&run, folder);
}

#[test]
fn wrong_arguments_give_no_breakdown() {
    let folder = run_with("arguments", &[]);
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done && text.contains("The log has no agents and no budget."));
    for arguments in [
        &["other"][..],
        &["../run"],
        &["run", "--hand-written"],
        &["run", "--hand-written", "missing.rules"],
        &["run", "more"],
        &["run", "--rules"],
        &["run", "--rules", "rules", "--rules", "rules"],
        &[],
    ] {
        let (text, is_done) = breakdown(&folder, arguments);
        assert!(!is_done && text.is_empty(), "{arguments:?}: {text}");
    }
}

/// The log of a run can be wrong about its ISA. Then the error quotes it.
#[test]
fn the_error_for_an_unknown_isa_names_no_program() {
    let folder = run_with("unknown-isa", &[]);
    let log = folder.join("run/log.jsonl");
    let whole = fs::read_to_string(&log).unwrap();
    for (isa, is_shown) in [("another", true), ("crc-32", false)] {
        fs::write(&log, whole.replacen("toymin", isa, 1)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
        command.args(["breakdown", "run"]).env("VB_RUNS", &folder);
        let output = command.output().unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        assert_eq!(error.contains(isa), is_shown, "{error}");
        assert_eq!(error.contains("is withheld"), !is_shown, "{error}");
    }
}

/// The start of a runner with these settings.
fn began(options: serde_json::Value) -> RunnerEvent {
    RunnerEvent::Began {
        version: "1".into(),
        model: "a-model".into(),
        cache: "5m".into(),
        variables: vec![],
        settings: Some(RunnerSettings {
            budget: 1000.0,
            previous_budget: None,
            options,
        }),
    }
}

/// The names of settings come from the tool, so nothing withholds them. Only the last check
/// of the whole text notices one that names a program.
#[test]
fn nothing_is_printed_if_a_name_gets_in_at_an_unexpected_place() {
    for (name, key, is_shown) in [("good-key", "fast", true), ("bad-key", "crc32", false)] {
        let folder = run_with(name, &[]);
        let settings = Settings::new(Duration::from_secs(60));
        let model = toymin();
        let run = Run::resume(&model, &folder, "run", &folder.join("rules"), settings).unwrap();
        run.record_runner(began(json!({ key: 1 }))).unwrap();
        drop(run);
        let (text, is_done) = breakdown(&folder, &["run"]);
        assert_eq!(is_done, is_shown, "{key}");
        assert_eq!(text.is_empty(), !is_shown, "{key}: {text}");
    }
}

/// The settings are printed as JSON, and a reason can have a part of a message in JSON.
#[test]
fn a_name_after_an_escaped_line_break_is_withheld() {
    let folder = run_with("escaped", &[]);
    let model = toymin();
    let settings = Settings::new(Duration::from_secs(60));
    let run = Run::resume(&model, &folder, "run", &folder.join("rules"), settings).unwrap();
    let began = began(json!({ "option": "slow in\ncrc32", "other": "fast" }));
    let message = json!({ "text": "slow in\ncrc32" }).to_string();
    let failed = RunnerEvent::Failed {
        agent: "agent".into(),
        reason: format!("Claude Code printed something unexpected: {message}"),
    };
    for event in [began, failed] {
        run.record_runner(event).unwrap();
    }
    drop(run);
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done && text.contains("- `other`: \"fast\""), "{text}");
    assert!(!text.contains("crc32"), "{text}");
    assert_eq!(text.matches("(withheld, see line ").count(), 2, "{text}");
}

/// Q368. The numbers of such a run help to find the mistake, but no script may use them.
#[test]
fn a_run_with_a_contradiction_is_printed_with_an_error() {
    let folder = run_with("contradicted", &["a report".into()]);
    let (before, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done && !before.contains("does not count"), "{before}");
    let path = folder.join("run/log.jsonl");
    let mut log = fs::read_to_string(&path).unwrap();
    let why = Contradiction::new(About::Rule, "select x", "two answers".into());
    let line = json!({
        "number": log.lines().count(),
        "milliseconds": 0,
        "event": { "contradicted": [why] },
    });
    log += &format!("{line}\n");
    fs::write(&path, log).unwrap();
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(!is_done);
    let mut lines = text.lines().filter(|line| !line.is_empty());
    assert_eq!(lines.next(), Some("# The run run for toymin"));
    let warning = lines.next().unwrap();
    assert!(
        warning.starts_with("**The result of this run does not count,**"),
        "{text}"
    );
    // Everything else is still there.
    for part in ["two answers", "a report"] {
        assert!(text.contains(part), "{text}");
    }
    let titles = |text: &str| text.matches("\n## ").count();
    assert_eq!(titles(&text), titles(&before));
}

/// What the command prints with the files in this folder, and its error.
fn with_files(folder: &Path, rules: &Path) -> (String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(["breakdown", "run", "--rules"]).arg(rules);
    let output = command.env("VB_RUNS", folder).output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.success(), !error.contains("Error"), "{error}");
    (String::from_utf8(output.stdout).unwrap(), error)
}

const DOES_NOT_COUNT: &str = "the result of this run does not count: its files do not match";
const COMPARED: &str = "The origins were compared with the log.";
const NOT_CHECKED: &str = "**The origins of its rules were not checked,**";

/// Q220. `swarm/breakdown.rs` of the runner has the kinds of differences.
#[test]
fn a_run_whose_files_do_not_match_its_log_does_not_count() {
    for (name, rule, is_shown) in [
        ("origin-plain", "plain", true),
        ("origin-crc", "crc32", false),
    ] {
        let folder = run_until(name, &[], false);
        let model = toymin();
        let rules = folder.join("rules");
        let settings = Settings::new(Duration::from_secs(60));
        let run = Run::resume(&model, &folder, "run", &rules, settings).unwrap();
        run.assign("agent", &["`add`".into()]).unwrap();
        let text = format!("select {rule}\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b");
        run.call_json("agent", "submit_rule", &json!({ "rules": text }))
            .unwrap();
        finish(&run, &folder);
        drop(run);
        let (text, error) = with_files(&folder, &rules);
        assert!(!error.contains("Error"), "{error}");
        assert!(!text.contains("does not count"), "{text}");
        assert!(text.contains(COMPARED), "{text}");

        let path = rules.join("toymin/run/toymin.proofs");
        let written = fs::read_to_string(&path).unwrap();
        let mut file = ProofFile::read(&written).unwrap();
        file.entries[0].origin = Origin::HandWritten;
        fs::write(&path, file.to_string()).unwrap();
        let (text, error) = with_files(&folder, &rules);
        assert!(error.contains(DOES_NOT_COUNT), "{error}");
        assert!(text.contains("**The result of this run does not count,**"));
        assert!(!text.contains(COMPARED), "{text}");
        assert_eq!(text.contains("says `hand-written`"), is_shown, "{text}");
        assert_eq!(text.contains("- (withheld)"), !is_shown, "{text}");
        assert_eq!(format!("{text}{error}").contains(rule), is_shown);
        // Everything else is still there.
        assert!(text.contains("\n## "), "{text}");

        // Q567: also without one of the files.
        fs::write(&path, written).unwrap();
        for missing in [path.with_extension("rules"), path] {
            let whole = fs::read_to_string(&missing).unwrap();
            fs::remove_file(&missing).unwrap();
            let (text, error) = with_files(&folder, &rules);
            assert!(error.contains("does not count as final"), "{error}");
            assert!(text.contains(NOT_CHECKED) && text.contains("is not there"));
            assert!(text.contains("does not count as final"), "{text}");
            assert!(text.contains("\n## "), "{text}");
            fs::write(&missing, whole).unwrap();
        }

        // Q568: the same if the run has not finished. Without the line about its files, they
        // are an error, and without them, there is nothing to compare.
        let log = folder.join("run/log.jsonl");
        let whole = fs::read_to_string(&log).unwrap();
        let (before, _) = whole.split_once("\"ending\"").unwrap();
        let written = &before[..=before.rfind('\n').unwrap()];
        let line = written.trim_end().rfind('\n').unwrap() + 1;
        assert!(written[line..].contains("\"writing\""));
        let away = folder.join("away");
        for (log_text, finished, why) in [
            (written, &rules, None),
            (written, &away, Some("is not there")),
            (
                &written[..line],
                &rules,
                Some("its log does not say that it wrote them"),
            ),
        ] {
            fs::write(&log, log_text).unwrap();
            let (text, error) = with_files(&folder, finished);
            assert_eq!(text.contains(COMPARED), why.is_none(), "{text}");
            assert_eq!(
                error.contains("does not count as final"),
                why.is_some(),
                "{error}"
            );
            if let Some(why) = why {
                assert!(text.contains(NOT_CHECKED) && text.contains(why), "{text}");
                assert!(text.contains("does not count as final"), "{text}");
            }
        }
    }
}

/// Q567: there is nothing to compare yet, which is no error.
#[test]
fn a_run_that_has_written_no_files_says_so() {
    let folder = run_until("origin-nothing-written", &[], false);
    let (text, error) = with_files(&folder, &folder.join("rules"));
    assert!(!error.contains("Error"), "{error}");
    assert!(text.contains(NOT_CHECKED), "{text}");
    assert!(text.contains("has written no files yet"), "{text}");
    assert!(text.contains("does not count as final"), "{text}");
}

/// Q567, as for a run: without files, they can only be missing once it has finished.
#[test]
fn an_optimization_without_files_says_so() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("breakdown-optimization");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("run")).unwrap();
    let start = json!({
        "isa": "toymin", "run": "first", "proof_seconds": 60.0, "question_seconds": 60.0,
        "prover": search::Versions::current(), "versions": {}, "has_areas": true, "rules": [], "not_checked": [],
        "proofs": [], "stack_pointer": [],
    });
    let events = [json!({ "optimizes": start }), json!("finished")];
    let lines = events.iter().enumerate().map(|(number, event)| {
        format!(
            "{}\n",
            json!({ "number": number, "milliseconds": 0, "event": event })
        )
    });
    let lines: Vec<_> = lines.collect();
    for length in 1..=lines.len() {
        fs::write(folder.join("run/log.jsonl"), lines[..length].concat()).unwrap();
        let (text, error) = with_files(&folder, &folder.join("rules"));
        let is_finished = length == 2;
        assert_eq!(error.contains("Error"), is_finished, "{error}");
        assert!(text.contains(NOT_CHECKED), "{text}");
        let why = match is_finished {
            true => "its file with the proofs is not there",
            false => "has written no files yet",
        };
        assert!(text.contains(why), "{text}");
        assert!(text.contains("does not count as final"), "{text}");
        assert!(!text.contains(COMPARED), "{text}");
    }
}
