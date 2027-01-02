use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};

#[path = "../../../tests/hand_written.rs"]
mod hand_written;

#[allow(dead_code, reason = "the tests of the server need more of it")]
#[path = "../../server/tests/common/mod.rs"]
mod client;

fn command(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vb"));
    command.args(arguments);
    command
}

fn vb(arguments: &[&str]) -> Output {
    command(arguments).output().unwrap()
}

#[test]
fn prints_the_same_model_every_time() {
    let [first, second] = [(); 2].map(|()| vb(&["model", "or1k"]));
    assert!(first.status.success());
    assert!(first.stdout.starts_with(b"target VBOr1k, triple vbor1k\n"));
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn generates_only_what_changed() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("generated");
    let _ = fs::remove_dir_all(&directory);
    let generate = || {
        let output = vb(&["generate", directory.to_str().unwrap(), "or1k", "toymin"]);
        assert!(output.status.success(), "{output:?}");
    };
    generate();
    let [table, changed] = ["Forms.inc", "Forms.h"].map(|name| {
        let path = directory.join("VBOr1k/MCTargetDesc").join(name);
        (fs::read(&path).unwrap(), path)
    });
    assert!(directory.join("VBToymin/MCTargetDesc/Forms.inc").exists());
    let time = |path| fs::metadata(path).unwrap().modified().unwrap();
    let before = time(&table.1);
    fs::write(&changed.1, "changed").unwrap();
    let stale = directory.join("VBOr1k/Old/stale.cpp");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, "").unwrap();
    generate();
    assert_eq!(time(&table.1), before);
    assert_eq!(fs::read(&changed.1).unwrap(), changed.0);
    assert!(!stale.exists());
}

#[test]
fn rejects_wrong_arguments() {
    for (arguments, message) in [
        (&["model", "z80"][..], "unknown ISA z80"),
        (&["model"], "usage"),
        (&["generate", "directory"], "usage"),
        (&["build", "or1k"], "usage"),
        // The time limit has no default yet.
        (&["prove", "toymin", "file"], "usage"),
        (
            &["prove", "toymin", "file", "--seconds", "x"],
            "whole seconds",
        ),
        (
            &["prove", "toymin", "no file", "--seconds", "1"],
            "cannot read",
        ),
        (
            &["prove", "toymin", "file", "--seconds", "1", "--all"],
            "usage",
        ),
        (
            &[
                "generate",
                "directory",
                "--rules",
                "r",
                "--allow-all",
                "toymin",
            ],
            "usage",
        ),
        (&["generate", "directory", "--rules", "r"], "usage"),
        (&["find-operations"], "usage"),
        (&["find-operations", "toymin", "--seconds"], "usage"),
        (
            &["find-operations", "toymin", "--seconds", "x"],
            "whole seconds",
        ),
        (&["work-list", "toymin", "file", "--seconds"], "usage"),
        (
            &["work-list", "toymin", "file", "--seconds", "x"],
            "whole seconds",
        ),
        (
            &["work-list", "toymin", "file", "--json", "--seconds", "1"],
            "usage",
        ),
        (&["run", "optimization", "toymin", "run"], "<run>/<name>"),
        (
            &["run", "optimization", "toymin", "run/name"],
            "--claude is missing",
        ),
        (&[], "usage"),
    ] {
        let output = vb(arguments);
        assert!(!output.status.success() && output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn finds_operations_without_a_given_limit() {
    let output = vb(&["find-operations", "toyshort"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success());
    assert!(
        text.contains("0 candidates were not decided, with 60 seconds for each, and 600 for all"),
        "{text}"
    );
    assert!(text.contains("\n  (add $a $b)\n  ADD "), "{text}");
}

/// Only a file whose rules are all proved is a success, however many others are.
#[test]
fn prints_an_answer_for_every_rule() {
    let sum = "select sum\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let wrong = "select wrong\n (sub $a $b)\n ADD rd=$dst ra=$a rb=$b\n";
    let never = "select never\n (add $a #c)\n if c < 0 && c > 0\n ADDI rd=$dst ra=$a imm=c\n";
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("answers.rules");
    let prove = |text: String, seconds: &str| {
        fs::write(&file, text).unwrap();
        // Otherwise the proofs of the last call would count.
        let _ = fs::remove_file(file.with_extension("proofs"));
        let output = vb(&[
            "prove",
            "toymin",
            file.to_str().unwrap(),
            "--seconds",
            seconds,
        ]);
        let [text, error] = [output.stdout, output.stderr].map(|o| String::from_utf8(o).unwrap());
        (output.status.success(), text, error)
    };
    let (is_success, text, _) = prove(sum.into(), "60");
    assert!(is_success && text.contains("1 proved"), "{text}");
    for (rule, seconds, answer, count) in [
        (wrong, "60", "wrong: ", "1 wrong"),
        (never, "60", "error: it can never apply", "1 errors"),
        // Random inputs show the mistake without the solver, but prove nothing.
        (wrong, "0", "wrong: ", "0 proved, 1 wrong, 1 unknown"),
    ] {
        let (is_success, text, error) = prove(format!("{sum}\n{rule}"), seconds);
        assert!(!is_success && text.contains(answer), "{text}{error}");
        assert!(error.contains(count), "{error}");
    }

    // Bits are not enough for the second. Each answer says what was, and the times.
    let quotient = "rewrite quotient\n (divu $a $b)\n (divu (sub $a (remu $a $b)) $b)";
    let (is_success, text, _) = prove(format!("{sum}\n{quotient}"), "5");
    assert!(is_success, "{text}");
    let lines: Vec<_> = text.lines().collect();
    assert!(lines[0].contains(": proved with bits in "), "{text}");
    assert!(
        lines[1].contains(": proved with whole numbers in ") && lines[1].ends_with(" s with bits"),
        "{text}"
    );
}

/// A rule that applies to nearly none of the random inputs is no pass, and only the
/// solver says whether it is right.
#[test]
fn shows_rules_that_were_hardly_tested() {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hardly-tested.rules");
    let file = file.to_str().unwrap();
    let few = "it could hardly be tested, because nearly all random inputs were skipped: ";
    // Random inputs try the numbers in a rule, so 50 and 0x12345000 are not among them.
    for (rule, hidden) in [
        (
            "(add $a #c)\n if c * 2 == 100\n ADDI rd=$dst rs1=$a imm=c",
            few,
        ),
        // Practically no random number is this one. A small number, such as 1777, can be
        // among the first inputs by chance after each change of the choices.
        (
            "(value #c)\n if c - 0x1000 == 0x12344000\n LUI rd=$dst imm=(c >> 12 & 0xfffff)",
            "it could not be tested, because it applied to none of the random inputs: 0 passed, ",
        ),
    ] {
        fs::write(file, format!("select rare\n {rule}\n")).unwrap();
        let checked = vb(&["check-rules", "rv32im", file]);
        let error = String::from_utf8(checked.stderr).unwrap();
        assert!(!checked.status.success(), "{error}");
        assert!(error.contains(&format!("rare: {hidden}")), "{error}");

        let proved = vb(&["prove", "rv32im", file, "--seconds", "60", "--again"]);
        let text = String::from_utf8(proved.stdout).unwrap();
        assert!(proved.status.success(), "{text}");
        assert!(
            text.contains(": proved with bits in ")
                && text.contains(&format!(" s\n  random inputs: {hidden}")),
            "{text}"
        );
        assert!(
            text.contains("passed, ") && text.contains("skipped: the condition is false"),
            "{text}"
        );
    }
}

/// A rule that passed only near its own numbers gets a notice, which is no error.
#[test]
fn names_rules_that_passed_only_near_their_numbers() {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("only-near.rules");
    let rules = include_str!("../../../tests/unproved-rules/toymin.rules");
    let narrow = "select narrow\n (add $a #c)\n if c == 0x1235\n ADDI rd=$dst ra=$a imm=c\n";
    fs::write(&file, format!("{rules}\n{narrow}")).unwrap();
    let file = file.to_str().unwrap();
    let checked = vb(&["check-rules", "toymin", file]);
    let text = String::from_utf8(checked.stdout).unwrap();
    assert!(checked.status.success(), "{text}");
    let notice = "it passed only near its own numbers: 1000 inputs passed there, and with other \
                  inputs, 0 passed and 5000 were skipped";
    let named = format!("Notice, no error: narrow: {notice}\n");
    assert!(text.contains(&named), "{text}");

    fs::write(file, narrow).unwrap();
    let proved = vb(&["prove", "toymin", file, "--seconds", "60", "--again"]);
    let text = String::from_utf8(proved.stdout).unwrap();
    assert!(proved.status.success(), "{text}");
    let named = format!("\n  random inputs, no error: {notice}\n");
    assert!(text.contains(&named), "{text}");
}

/// Every target has a complete set of rules that pass random tests.
#[test]
fn stand_in_rules_are_complete() {
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("expected");
    let isas = fs::read_dir(expected).unwrap();
    std::thread::scope(|scope| {
        for isa in isas {
            let isa = isa.unwrap().path().file_stem().unwrap().to_owned();
            let file = hand_written::rule_file(isa.to_str().unwrap());
            scope.spawn(move || {
                let output = vb(&["check-rules", isa.to_str().unwrap(), file.to_str().unwrap()]);
                assert!(output.status.success(), "{output:?}");
                let text = String::from_utf8(output.stdout).unwrap();
                assert!(text.contains("\nMost inputs skipped: "), "{text}");
                let most = "skipped: add_too_high_first, 2000 passed, ";
                assert_eq!(text.contains(most), isa == "arm7tdmi", "{text}");
            });
        }
    });
}

#[test]
fn prints_what_an_agent_gets() {
    let output = vb(&["prompt", "rv32im", "`add`", "`mul`"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for part in ["(mul $a $b)", "submit_rule", "`rv32im`", "# Rule format"] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!vb(&["prompt", "rv32im", "nothing"]).status.success());
    assert!(!vb(&["prompt", "rv32im"]).status.success());
}

#[test]
fn prints_what_the_agents_of_an_optimization_get() {
    let print = |arguments: &[&str]| {
        let output = vb(&[&["prompt", "optimization", "rv32im"], arguments].concat());
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let [with, without] = [print(&[]), print(&["--without-search"])];
    for text in [&with, &without] {
        for part in ["submit_change", "wait_for_news", "write_report", "`rv32im`"] {
            assert!(text.contains(part), "{part}");
        }
    }
    assert!(!with.contains("No search has looked"));
    assert!(without.contains("No search has looked"));
    let options = ["--with-shares", "--without-search"];
    let both = print(&options);
    assert_eq!(both, print(&[options[1], options[0]]));
    for (text, before) in [(print(&options[..1]), &with), (both, &without)] {
        for tool in ["time_shares", "pattern_cycles"] {
            assert!(text.contains(tool) && !before.contains(tool), "{tool}");
        }
        let searched = "No search has looked";
        assert_eq!(text.contains(searched), before.contains(searched));
    }
    for wrong in [
        &["--without"][..],
        &["--with-shares", "--with-shares"],
        &["--with-shares", "1"],
        &["--keep-start-rules", "1"],
    ] {
        let arguments = [&["prompt", "optimization", "rv32im"], wrong].concat();
        assert!(!vb(&arguments).status.success(), "{wrong:?}");
    }
    assert!(!vb(&["prompt", "optimization", "toyflags"]).status.success());
}

#[test]
fn answers_a_client_until_the_input_ends() {
    let runs = Path::new(env!("CARGO_TARGET_TMPDIR")).join("runs");
    let _ = fs::remove_dir_all(&runs);
    let mut command = command(&["mcp", "selection", "toymin", "test", "--seconds", "10"]);
    // Without LLVM's source, so its build only fails. It is deleted in any case.
    let root = runs.join("llvm");
    let build = root.join("build/run-test");
    fs::create_dir_all(&build).unwrap();
    command
        .env("VB_RUNS", &runs)
        .env("VB_ROOT", &root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut server = command.spawn().unwrap();
    let mut file = String::new();
    let mut output = BufReader::new(server.stdout.take().unwrap());
    output.read_line(&mut file).unwrap();
    let file = Path::new(file.trim_end());
    let mode = fs::metadata(file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "nobody else may read the key");
    let client = client::Client::new(&fs::read_to_string(file).unwrap());
    let list = client.call("work_list", serde_json::json!({})).unwrap();
    assert_eq!(list["yours"].as_array().unwrap().len() as u64, list["all"]);
    drop(server.stdin.take());
    assert!(server.wait().unwrap().success());
    assert!(!file.exists() && runs.join("test/log.jsonl").exists());
    assert!(!build.exists() && runs.join("test/compiler/targets").exists());
}

/// With the program that pretends to be Claude Code. The tests of the runner cover the rest.
#[test]
fn starts_and_continues_a_run() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("agents");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("steps")).unwrap();
    let claude = concat!(env!("CARGO_MANIFEST_DIR"), "/../runner/tests/claude.sh");
    let step = |last: &str| {
        let first = r#"{"type": "system", "subtype": "init", "session_id": "s",
            "model": "claude-haiku-5-5", "claude_code_version": "1.2.3",
            "tools": ["mcp__vb__check"], "mcp_servers": [{"name": "vb", "status": "connected"}]}"#;
        let [first, last] = [first, last].map(|message| message.replace('\n', " "));
        let script = format!("echo '{first}'\necho '{last}'\n");
        fs::write(folder.join("steps/default.sh"), script).unwrap();
    };
    let options = |options: &str| {
        let start = ["run", "selection", "toymin", "test", "--claude", claude];
        // A search would cover `add`, and then no agent starts.
        let start = start.into_iter().chain(["--without-search"]);
        let options = options.split_whitespace();
        let mut command = command(&start.chain(options).collect::<Vec<_>>());
        command.env("VB_RUNS", &folder).current_dir(&folder);
        command.output().unwrap()
    };
    const ALL: &str = "--claude-version 1.2.3 --model claude-haiku-5-5 --effort xhigh --budget 1000 \
        --entry-limit 100 --agents 1 --group-size 1 --attempts 2 --stuck-seconds 60 \
        --stop-seconds 60 --seconds 10";
    let error = |arguments: &str| {
        let output = options(arguments);
        assert!(!output.status.success() && output.stdout.is_empty());
        String::from_utf8(output.stderr).unwrap()
    };
    // No value is assumed, and nothing starts with a wrong one.
    let words: Vec<_> = ALL.split_whitespace().collect();
    for pair in words.chunks(2) {
        let others = ALL.replace(&pair.join(" "), "");
        assert!(error(&others).contains(&format!("{} is missing", pair[0])));
    }
    for (change, message) in [
        ("--other 1", "no option --other"),
        ("--agents 2", "--agents is there twice"),
        ("--agents", "--agents needs a value"),
        ("--entries", "at least one entry"),
        ("--raise-budget-to 2000", "requires --continue"),
    ] {
        assert!(
            error(&format!("{ALL} {change}")).contains(message),
            "{change}"
        );
    }
    let without_budget = ALL.replace("--budget 1000", "--budget 0");
    assert!(error(&without_budget).contains("--budget must be"));
    let invalid_effort = ALL.replace("--effort xhigh", "--effort extreme");
    assert!(error(&invalid_effort).contains("--effort must be one of"));
    assert!(error(&ALL.replace("haiku", "other")).contains("nobody wrote down"));
    let unknown = format!("{ALL} --entries add");
    assert!(error(&unknown).contains("no entry named add"));
    assert!(!folder.join("test").exists());

    step(r#"{"type": "result", "subtype": "success", "is_error": true, "api_error_status": 401}"#);
    let started = format!("{ALL} --entries `add`");
    let continued = format!("--continue {started}");
    for arguments in [&started, &continued] {
        let stopped = error(arguments);
        assert!(stopped.contains("error 401"), "{stopped}");
        assert!(!stopped.contains("Agents worked") && !folder.join("rules").exists());
        assert!(error(ALL).contains("has already started"));
    }
    step(
        r#"{"type": "result", "subtype": "success", "is_error": false, "result": "",
            "modelUsage": {"claude-haiku-5-5": {"inputTokens": 0, "outputTokens": 0}}}"#,
    );
    let output = options(&continued);
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success() && report.contains("Agents worked on all entries."),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(report.contains("no rule covers `add`") && report.contains("0 of 1 entries solved"));
    assert!(folder.join("rules/toymin/test/INCOMPLETE.txt").exists());

    // The program ran outside of the checkout that it was built in, and still knows it.
    let log = fs::read_to_string(folder.join("test/log.jsonl")).unwrap();
    let lines = log
        .lines()
        .map(|line| -> serde_json::Value { serde_json::from_str(line).unwrap() });
    let options: Vec<_> = lines
        .filter_map(|line| {
            line.pointer("/event/runner/began/settings/options")
                .cloned()
        })
        .collect();
    assert!(options.len() > 1);
    let mut git = Command::new("git");
    let folder = env!("CARGO_MANIFEST_DIR");
    let head = git.args(["rev-parse", "HEAD"]).current_dir(folder).output();
    let head = head.ok().filter(|output| output.status.success());
    for options in options {
        match &head {
            Some(head) => {
                let hash = String::from_utf8_lossy(&head.stdout);
                assert_eq!(options["commit"]["hash"], hash.trim_end());
                assert!(options["commit"]["is_changed"].is_boolean());
            }
            None => assert_eq!(options.get("commit"), Some(&serde_json::Value::Null)),
        }
    }
}
