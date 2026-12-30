//! `vb breakdown`, and what it may not show before the last run.
use std::{fs, path::PathBuf, process::Command, time::Duration};

use cli::{benchmark, targets, unseen::WARNING_NAMES};
use harness::{Run, Settings};
use model::TargetModel;
use serde_json::json;

/// Writes the log of a run with these reports of an agent, and returns the folder with it.
fn run_with(name: &str, reports: &[String]) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("breakdown-{name}"));
    let _ = fs::remove_dir_all(&folder);
    let mut all = targets().into_iter();
    let (machine, abi) = all.find(|(machine, _)| machine.name == "toymin").unwrap();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let settings = Settings::new(Duration::from_secs(60));
    let run = Run::start(&model, &folder, "run", settings).unwrap();
    for text in reports {
        let report = json!({ "kind": "general", "text": text });
        run.call_json("agent", "report_problem", &report).unwrap();
    }
    folder
}

/// What the command prints, and whether it succeeded.
fn breakdown(folder: &PathBuf, arguments: &[&str]) -> (String, bool) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.arg("breakdown").args(arguments);
    let output = command.env("VB_RUNS", folder).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (text, output.status.success())
}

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
    let reports = secrets.iter().enumerate().map(|(number, secret)| {
        let secret = match number % 2 {
            0 => secret.clone(),
            _ => secret.to_uppercase(),
        };
        format!("marker{number}. It is slow in `{secret}`, 5% more")
    });
    let mut reports: Vec<_> = reports.collect();
    reports.push("a harmless report".into());
    let home = std::env::home_dir().unwrap();
    reports.push(format!("markerhome {}/file", home.display()));
    let folder = run_with("secrets", &reports);
    let (text, is_done) = breakdown(&folder, &["run"]);
    assert!(is_done);
    assert!(text.contains("a harmless report"));
    for (number, secret) in secrets.iter().enumerate() {
        assert!(!text.contains(&format!("marker{number}.")), "{secret}");
    }
    assert!(!text.contains("markerhome") && !text.contains(home.to_str().unwrap()));
    let withheld = text.matches("(withheld, see line ").count();
    assert_eq!(withheld, reports.len() - 1);
    for name in WARNING_NAMES {
        assert!(!text.to_lowercase().contains(&name.to_lowercase()));
    }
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
        &[],
    ] {
        let (text, is_done) = breakdown(&folder, arguments);
        assert!(!is_done && text.is_empty(), "{arguments:?}: {text}");
    }
}
