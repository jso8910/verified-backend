//! Runs the same CLI entry point with a synthetic unseen target. The test owns
//! its main so the quiet worker can re-enter it with its original arguments.
#[path = "unseen-isa/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "../src/main.rs"]
mod vb;

use std::{
    ffi::OsString,
    fs,
    os::unix::{ffi::OsStringExt, fs::symlink},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output},
    time::Duration,
};

use cli::unseen::{self, Scope};
use fixture::{ADD, NAME, REGISTER, TARGETS};

const DETAILS: &str = "--show-unseen-details";
const WORKER: &str = "VB_UNSEEN_WORKER";
const FILES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/unseen-isa");
const CORRECT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/unseen-isa/correct.rules"
);
const WRONG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/unseen-isa/wrong.rules");
const MALFORMED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/unseen-isa/malformed.rules"
);

fn main() -> ExitCode {
    let mut args = std::env::args_os();
    let called_as = args.next().unwrap_or_default();
    let first = args.next();
    let first = first.as_deref().and_then(|arg| arg.to_str());
    if Path::new(&called_as)
        .file_name()
        .is_some_and(|name| name == "cargo")
        && first != Some("run")
    {
        return ExitCode::FAILURE;
    }
    match first {
        Some("--fixture-command" | "run") => unseen::run(TARGETS, dispatch),
        _ => {
            warning_files();
            normal_searches();
            model_and_list();
            malformed_arguments();
            bad_rules();
            crashes();
            generated_files();
            e2e();
            ExitCode::SUCCESS
        }
    }
}

fn dispatch(scope: &Scope<'_>, args: &[&str]) -> anyhow::Result<()> {
    match args {
        ["run", "--quiet", "--package", "cli", "--", rest @ ..] => vb::dispatch(scope, rest),
        ["--fixture-command", "test-public-target", isa] => unseen::require_public(TARGETS, isa),
        ["--fixture-command", "solve-wrong", isa, file] => {
            scope.with_model(isa, model::QUESTION_LIMIT, |model, _| {
                let text = fs::read_to_string(file)?;
                let set = rules::RuleSet::parse(model, &text).map_err(anyhow::Error::msg)?;
                let result = prover::prove(model, &set.rules[0], Duration::from_secs(60))
                    .map_err(anyhow::Error::msg)?;
                match result {
                    prover::Answer::Wrong(example) => anyhow::bail!("wrong: {example}"),
                    _ => anyhow::bail!("the solver did not find the expected mistake"),
                }
            })
        }
        ["--fixture-command", command @ ("panic" | "abort"), isa] => {
            vb::dispatch(scope, &["model", isa])?;
            eprintln!("{REGISTER} {ADD}");
            if *command == "panic" {
                panic!("{REGISTER} {ADD}");
            }
            std::process::abort();
        }
        ["--fixture-command", rest @ ..] => vb::dispatch(scope, rest),
        _ => anyhow::bail!("unexpected fixture arguments"),
    }
}

fn test_command(args: &[&str]) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .env_remove(WORKER)
        .arg("--fixture-command")
        .args(args);
    command
}

fn run(args: &[&str]) -> Output {
    test_command(args).output().unwrap()
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window.eq_ignore_ascii_case(text.as_bytes()))
}

fn contains_no_details(bytes: &[u8], check: &str) {
    for secret in [
        NAME,
        ADD,
        "unseenreg",
        "unseen_wrong_rule",
        FILES,
        "wrong.rules",
        "malformed.rules",
    ] {
        assert!(!contains(bytes, secret), "{check}: protected text escaped");
    }
}

fn status(output: Output, passed: bool, check: &str) {
    contains_no_details(&output.stdout, check);
    contains_no_details(&output.stderr, check);
    let (machine, abi) = (TARGETS[0].specification)();
    let names = machine
        .isa
        .instructions
        .iter()
        .map(|instruction| instruction.name.as_str())
        .chain(abi.registers.roles.iter().map(|role| role.name.as_str()));
    let combined = [output.stdout.as_slice(), output.stderr.as_slice()].concat();
    for name in names {
        let leaked = combined
            .split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
            .any(|word| word.eq_ignore_ascii_case(name.as_bytes()));
        assert!(!leaked, "{check}: instruction or register name escaped");
    }
    let expected: &[u8] = if passed { b"passed\n" } else { b"not passed\n" };
    assert!(
        output.status.success() == passed && output.stdout == expected && output.stderr.is_empty(),
        "{check}: expected only the fixed status and matching exit status"
    );
}

/// Merge stdout and stderr in the child. Checking them separately would not
/// check that the warning reaches the reader first.
fn with_details(args: &[&str]) -> Output {
    Command::new("sh")
        .args(["-c", "exec prlimit --core=0 -- \"$@\" 2>&1", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--fixture-command", DETAILS])
        .args(args)
        .env_remove(WORKER)
        .output()
        .unwrap()
}

fn detail(args: &[&str], passed: bool, expected: &[&str]) {
    let output = with_details(args);
    let warning = unseen::warning(TARGETS[0].warning_name) + "\n";
    let after_warning = output.stdout.strip_prefix(warning.as_bytes());
    assert!(after_warning.is_some(), "the warning must come first");
    let after_warning = after_warning.unwrap();
    assert!(
        contains(after_warning, "displays restricted ISA details"),
        "the details option must explain the warning"
    );
    assert!(
        expected.iter().all(|item| contains(after_warning, item)),
        "missing detailed output"
    );
    assert!(
        output.status.success() == passed && output.stderr.is_empty(),
        "wrong detailed exit status"
    );
}

fn warning_files() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (directory, targets) in [
        (PathBuf::from(FILES), TARGETS),
        (repository.join("docs/unseen-isa"), unseen::TARGETS),
    ] {
        let bad = unseen::files_without_warning(&directory, targets);
        for path in &bad {
            let name = path.file_name().unwrap_or(path.as_os_str());
            eprintln!("{}", name.to_string_lossy());
        }
        assert!(bad.is_empty(), "protected files need a warning");
    }

    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("unseen-headers-{}", std::process::id()));
    let nested = scratch.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let bad_header = nested.join("late-warning.rules");
    let link = scratch.join("link.rules");
    let good = scratch.join("valid.rules");
    let header = unseen::warning(TARGETS[0].warning_name);
    fs::write(&bad_header, format!("not a warning\n{header}\n")).unwrap();
    let mut text = format!("; {header}\r\n").into_bytes();
    text.extend([0xff, 0xfe]);
    fs::write(&good, text).unwrap();
    symlink(&good, &link).unwrap();
    let bad = unseen::files_without_warning(&scratch, TARGETS);
    fs::remove_dir_all(&scratch).unwrap();
    assert!(bad == [link, bad_header], "first-line and symlink checks");
}

fn normal_searches() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new("rg")
        .args(["--files", "crates/cli/tests"])
        .current_dir(repository)
        .output()
        .unwrap();
    assert!(output.status.success(), "rg could not list the CLI tests");
    assert!(
        contains(&output.stdout, "crates/cli/tests/unseen.rs"),
        "rg did not visit the tests"
    );
    assert!(
        !contains(&output.stdout, "unseen-isa/"),
        "rg listed a protected directory"
    );
}

fn model_and_list() {
    let model = ["model", NAME];
    status(run(&model), true, "model");
    detail(&model, true, &[ADD, REGISTER]);
    let output = run(&[DETAILS, "model", NAME]);
    let warning = unseen::warning(TARGETS[0].warning_name);
    assert!(
        [output.stdout, output.stderr]
            .iter()
            .all(|stream| stream.starts_with(warning.as_bytes())),
        "each independently redirected stream needs the warning"
    );
    let output = test_command(&model).env("PATH", "").output().unwrap();
    status(output, false, "quiet worker unavailable");
    let list = run(&["list"]);
    assert!(
        list.status.success() && list.stderr.is_empty(),
        "public list failed"
    );
    contains_no_details(&list.stdout, "public list");
    let ordinary = Command::new(env!("CARGO_BIN_EXE_vb"))
        .arg("list")
        .output()
        .unwrap();
    assert!(
        ordinary.status.success() && ordinary.stdout == list.stdout,
        "the fixture changed the public list"
    );

    let output = test_command(&model).env(WORKER, "1").output().unwrap();
    status(output, false, "direct worker entry with visible output");
    status(
        run(&["test-public-target", NAME]),
        false,
        "direct public test",
    );
}

fn malformed_arguments() {
    status(run(&["unknown-verb", NAME]), false, "unknown command");
    status(
        run(&["model", NAME, "--question-seconds", "bad"]),
        false,
        "bad global option",
    );
    let output = test_command(&["model", NAME])
        .arg(OsString::from_vec(vec![0xff]))
        .output()
        .unwrap();
    status(output, false, "non-UTF-8 argument");
}

fn bad_rules() {
    let check = ["check-rules", NAME, MALFORMED];
    status(run(&check), false, "rule parser error");
    detail(
        &check,
        false,
        &["0unseenreg15.UNSEEN_ADD", "line 2", MALFORMED],
    );
    status(
        run(&["check-rules", NAME, WRONG]),
        false,
        "failed random test",
    );
    status(
        run(&["check-rules", "toymin", MALFORMED]),
        false,
        "protected path with public ISA",
    );
    let correct = ["prove", NAME, CORRECT, "--seconds", "60"];
    status(run(&correct), true, "successful proof");
    let proof = ["prove", NAME, WRONG, "--seconds", "60"];
    status(run(&proof), false, "failed proof");
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("quiet-proof-{}.log", std::process::id()));
    let log = fs::File::create(&path).unwrap();
    let exit = test_command(&proof)
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .status()
        .unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    status(
        Output {
            status: exit,
            stdout: bytes,
            stderr: Vec::new(),
        },
        false,
        "failed proof redirected to a log",
    );
    detail(
        &proof,
        false,
        &["unseen_wrong_rule", "wrong:", "instead of", "1 wrong"],
    );

    let solver = ["solve-wrong", NAME, WRONG];
    status(run(&solver), false, "solver counterexample");
    detail(&solver, false, &["wrong:", "instead of"]);

    for options in [&[][..], &["--json"]] {
        let work = [&["work-list", NAME, WRONG], options].concat();
        status(run(&work), true, "work list");
        let invalid = [&["work-list", NAME, MALFORMED], options].concat();
        status(run(&invalid), false, "work list parser error");
    }
    status(
        run(&["prove", NAME, "unseen-missing.rules", "--seconds", "60"]),
        false,
        "missing input",
    );
}

fn crashes() {
    for command in ["panic", "abort"] {
        status(run(&[command, NAME]), false, command);
        if command == "panic" {
            detail(&[command, NAME], false, &["panicked at", ADD, REGISTER]);
        } else {
            use std::os::unix::process::ExitStatusExt;
            let output = with_details(&[command, NAME]);
            assert!(output.status.signal() == Some(6), "the fixture must abort");
        }
    }
}

fn generated_files() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unseen-generation");
    let path = directory.to_str().unwrap();
    for args in [
        vec!["generate", path, NAME],
        vec!["generate", path, "toymin", NAME],
        vec!["generate", path, "--rules", FILES, NAME],
        vec!["generate", path, "--rules", FILES, "--allow-unproved", NAME],
        vec![
            "generate",
            path,
            "--rules",
            FILES,
            "--allow-unproved",
            "--only-required",
            NAME,
        ],
    ] {
        status(run(&args), false, "generation");
    }
    assert!(!directory.exists(), "generation wrote files");
}

fn e2e() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unseen-script-stub");
    fs::create_dir_all(&directory).unwrap();
    let cargo = directory.join("cargo");
    if !cargo.exists() {
        symlink(std::env::current_exe().unwrap(), &cargo).unwrap();
    }
    let parent_path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(
        [directory.clone()]
            .into_iter()
            .chain(std::env::split_paths(&parent_path)),
    )
    .unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for args in [
        vec![NAME, "model"],
        vec![NAME, "model", "--update"],
        vec![NAME, "mc"],
        vec![NAME, "required"],
        vec![NAME, REGISTER],
        vec![NAME],
        vec!["toymin", NAME],
        vec!["toymin", MALFORMED],
    ] {
        let output = Command::new("bash")
            .arg("scripts/e2e.sh")
            .args(args)
            .current_dir(&repository)
            .env("PATH", &path)
            .env("TMPDIR", &directory)
            // If the gate breaks, the stub still cannot start LLVM or its tests.
            .env("VB_HEAVY", "1")
            .env_remove(WORKER)
            .output()
            .unwrap();
        status(output, false, "public script gate");
    }
}
