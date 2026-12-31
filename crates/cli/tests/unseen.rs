//! Runs the same CLI entry point with a synthetic unseen target. The test owns
//! its main so the quiet worker can re-enter it with its original arguments.
#[path = "../../harness/tests/common/compiler.rs"]
#[allow(dead_code, reason = "the tests of `harness` need more of it")]
mod compiler;
#[path = "unseen-isa/fixture.rs"]
mod fixture;
// Without the test harness, the tests inside the CLI are left out.
#[allow(dead_code, unused_imports)]
#[path = "../src/main.rs"]
mod vb;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::Write,
    os::unix::{
        ffi::OsStringExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use cli::unseen::{self, Scope};
use compiler::{PROGRAM, StandIn};
use fixture::{ADD, NAME, REGISTER, TARGETS};
use harness::{Compiler, Run};
use serde_json::json;

const DETAILS: &str = "--show-unseen-details";
const WORKER: &str = "VB_UNSEEN_WORKER";
/// Makes the stub of cargo fail with this error.
const BROKEN_BUILD: &str = "VB_UNSEEN_BROKEN_BUILD";
/// The step at which a stub stops, and how. See `stub`.
const BROKEN_STEP: &str = "VB_UNSEEN_BROKEN_STEP";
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
    let called_as = Path::new(&called_as).file_name().unwrap_or_default();
    // The end-to-end script starts these through links to this program.
    if let Some(program) = called_as.to_str().filter(|name| STUBS.contains(name)) {
        return stub(program, &args.collect::<Vec<_>>());
    }
    match args.next() {
        Some(first) if first == "--fixture-command" => unseen::run(TARGETS, dispatch),
        _ if called_as == "vb" || std::env::var_os(WORKER).is_some() => {
            unseen::run(TARGETS, vb::dispatch)
        }
        _ => {
            warning_files();
            git_attributes();
            model_and_list();
            malformed_arguments();
            bad_rules();
            protected_files();
            rules_from_stdin();
            crashes();
            core_dumps_and_signals();
            generated_files();
            files_of_tests();
            compiler_of_a_run();
            searches();
            commands_without_protected_output();
            warnings_of_cargo();
            breakdown_of_a_run();
            e2e();
            tracked_files();
            match check_tracked(&repository(), unseen::WARNING_NAMES) {
                Ok(0) => {}
                Ok(_) => println!(
                    "NOT CHECKED: Git leaves out files for the unseen ISA in this sparse \
                     checkout, so nothing checked their warnings."
                ),
                Err(problem) => panic!("files for the unseen ISA: {problem}"),
            }
            normal_searches();
            ExitCode::SUCCESS
        }
    }
}

/// The programs that the end-to-end script needs besides `vb`.
const STUBS: [&str; 3] = ["cargo", "cmake", "ninja"];

/// Does nothing but talk about the made-up ISA, like a compiler about its input. Only the
/// build of `vb` itself is quiet. A step is a program with its first argument, and it can
/// fail or crash.
fn stub(program: &str, arguments: &[OsString]) -> ExitCode {
    let step = match program {
        "cargo" => format!("{program} {}", arguments[0].to_string_lossy()),
        _ => program.to_owned(),
    };
    if step == "cargo build" {
        if let Some(error) = std::env::var_os(BROKEN_BUILD) {
            eprintln!("{}", error.to_string_lossy());
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    println!("{NAME}: {ADD} {REGISTER}");
    eprintln!("{NAME}: {REGISTER} {ADD}");
    // The example `test-targets` makes the folder for the generated targets.
    let example = arguments.iter().position(|word| word == "test-targets");
    if let Some(index) = example {
        fs::create_dir_all(&arguments[index + 1]).unwrap();
    }
    // Like a compiler that crashes.
    let file = std::env::temp_dir().join(format!("{program}-{REGISTER}"));
    fs::write(file, ADD).unwrap();
    // Like ccache, which Ninja starts. It writes the preprocessed code into a folder of its
    // own, whatever TMPDIR is, and the result into the cache.
    if program == "ninja" && is_unseen(&std::env::temp_dir()) {
        let root = PathBuf::from(std::env::var_os("VB_ROOT").unwrap());
        let folder = std::env::var_os("CCACHE_TEMPDIR").map(PathBuf::from);
        let mut folders = vec![folder.unwrap_or_else(|| root.clone())];
        if std::env::var_os("CCACHE_READONLY").is_none() {
            folders.push(root);
        }
        for folder in folders {
            fs::write(folder.join(format!("ccache-{REGISTER}")), ADD).unwrap();
        }
    }
    match std::env::var(BROKEN_STEP)
        .unwrap_or_default()
        .split_once(':')
    {
        Some((broken, "fail")) if broken == step => ExitCode::FAILURE,
        Some((broken, "abort")) if broken == step => std::process::abort(),
        _ => ExitCode::SUCCESS,
    }
}

fn dispatch(scope: &Scope<'_>, args: &[&str]) -> anyhow::Result<()> {
    match args {
        // Without the name as an argument, so that only this function can refuse it.
        ["--fixture-command", "test-public-target"] => cli::with_model(NAME, |_, _| Ok(())),
        // Stands for a long proof. Says which process to look for, and its limit.
        ["--fixture-command", "wait", _isa, file] => {
            let new = format!("{file}.new");
            fs::write(&new, format!("{}\n{}", std::process::id(), core_limits()))?;
            fs::rename(new, file)?;
            std::thread::sleep(Duration::from_secs(60));
            Ok(())
        }
        ["--fixture-command", "folder-for-tests", isa] => {
            let folder = unseen::folder_for_tests(isa, Path::new("/elsewhere/tmp"));
            let expected = repository().canonicalize()?.join("target/unseen-isa/tests");
            anyhow::ensure!(folder == expected, "another folder");
            Ok(())
        }
        // One file of a target, whose kind the name says.
        ["--fixture-command", "write-target", _isa, folder, file] => {
            let files = emit::Files::from([(file.to_string(), "text\n".to_owned())]);
            cli::generate::write(scope, Path::new(folder), files)
        }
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
        "unseen-isa",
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
        output.status.code() == Some(i32::from(!passed))
            && output.stdout == expected
            && output.stderr.is_empty(),
        "{check}: expected only the fixed status and matching exit status"
    );
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A new folder for one test.
fn scratch(name: &str) -> PathBuf {
    let name = format!("unseen-{name}-{}", std::process::id());
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    fs::create_dir_all(&directory).unwrap();
    directory
}

/// What the tool `compile` writes about a run in a protected folder, without LLVM. No command
/// starts such a run yet.
fn compiler_of_a_run() {
    let scratch = scratch("compile");
    let names = [TARGETS[0].warning_name];
    let warning = unseen::warning(names[0]);
    let top = scratch.join("target/unseen-isa");
    let runs = top.join("runs");
    fs::create_dir_all(&runs).unwrap();
    let (machine, abi) = (TARGETS[0].specification)();
    let model = model::TargetModel::derive(&machine, &abi).unwrap();
    let number = abi.elf.machine;
    let root = scratch.join("llvm");
    let usual = |folder: &Path| Compiler::with_source(root.clone(), folder, "one", number);
    assert!(usual(&runs).is_err(), "a build without a warning");
    assert!(!root.exists(), "a folder without a warning");
    fs::write(top.join("README.md"), format!("> {warning}\n")).unwrap();

    let public = usual(&scratch.join("runs")).unwrap();
    assert!(public.build == root.join("build/run-one"), "a public build");
    let protected = usual(&runs).unwrap();
    let builds = root.join("build/unseen-isa");
    assert!(protected.build == builds.join("run-one"), "a build");
    let command = (protected.command)(Path::new("targets"));
    let is_named = command.get_args().any(|word| word == "unseen-isa/run-one");
    assert!(is_named, "the command of a build");
    let bad = unseen::files_without_warning(&builds, &names).len();
    assert!(bad == 0, "{bad} files beside a build have no warning");

    let stand_in = scratch.join("stand-in");
    let stand_in = StandIn::with_build(&model, &stand_in, Some(protected.build));
    let settings = harness::Settings::new(Duration::from_secs(60));
    let run = Run::start(&model, &runs, "one", settings).unwrap();
    let run = run.with_compiler(stand_in.compiler.clone());
    // Twice, so that the second one reads the files of the first.
    for _ in 0..2 {
        let arguments = json!({ "program": PROGRAM, "function": "main", "wait": true });
        let answer = run.call_json("a", "compile", &arguments);
        assert!(answer.is_ok(), "no assembly");
    }
    assert!(stand_in.builds().len() == 1, "the number of builds");
    let files = runs.join("one/compiler");
    let bad = unseen::files_without_warning(&files.join("targets"), &names).len();
    assert!(bad == 0, "{bad} generated files have no warning");
    // Each set of rules has a folder of its own, and there is only one set here.
    let folders = programs::entries(&files.join("rules")).unwrap();
    let [folder] = &folders[..] else {
        panic!("{} folders with rules", folders.len());
    };
    let library = folder.join("rules.so");
    // The stand-in for the library is the text of the table.
    for name in ["lock.txt", "complete.txt", "build.log", "rules.so"] {
        let path = match name {
            "rules.so" => library.clone(),
            _ => files.join(name),
        };
        let text = fs::read_to_string(path).unwrap();
        let line = text.lines().next().unwrap_or_default();
        assert!(line.ends_with(&warning), "{name} has no warning");
    }
    assert!(
        ["0 0", "1 1"].contains(&&*core_limits()),
        "core dumps are possible"
    );
    // The stand-in is outside, and nothing about the ISA may be there.
    for file in programs::entries(&stand_in.place).unwrap() {
        let text = fs::read(&file).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        assert!(
            !text.contains(NAME) && !text.contains(&warning),
            "a file outside"
        );
    }
    drop(run);
    fs::remove_dir_all(&scratch).unwrap();
}

/// The usual error for a mistyped public name says nothing about unseen ISAs.
fn mistyped(output: Output, check: &str) {
    contains_no_details(&output.stdout, check);
    contains_no_details(&output.stderr, check);
    let public: Vec<_> = cli::targets().into_iter().map(|(m, _)| m.name).collect();
    let expected = format!(
        "Error: unknown ISA toymn, expected one of: {}",
        public.join(", ")
    );
    assert!(
        output.status.code() == Some(1)
            && output.stdout.is_empty()
            && String::from_utf8_lossy(&output.stderr).trim_end() == expected,
        "{check}: expected the usual error for a mistyped name"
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

/// Every folder for the unseen ISA, wherever it is.
const PROTECTED: &str = ":(top,glob)**/unseen-isa/**";
/// The made-up ISA of these tests. Its warning has another name.
const MADE_UP: &str = "crates/cli/tests/unseen-isa";

/// Checks the warnings of all files in the folders `unseen-isa` of a repository, and that
/// no file of Git's index is missing. Returns how many files Git leaves out because of a
/// sparse checkout: all or none of a folder. **Errors only have a number,** because
/// everybody sees them, and names of files are details too.
fn check_tracked(repository: &Path, names: &[&str]) -> Result<usize, String> {
    let index = git(repository, &["ls-files", "-t", "-z", "--", PROTECTED]);
    // For each folder, whether Git leaves out a file, and the file.
    let mut folders = BTreeMap::<&str, Vec<(bool, &str)>>::new();
    for line in index.split_terminator('\0') {
        let (tag, file) = line.split_once(' ').unwrap();
        // Git gives paths from the root, so the first folder with this name is the top.
        let start = format!("/{file}").find("/unseen-isa/").unwrap();
        let folder = &file[..start + "unseen-isa".len()];
        folders.entry(folder).or_default().push((tag == "S", file));
    }
    if folders.is_empty() {
        return Err("Git has none".into());
    }
    let (mut all_left_out, mut bad) = (0, 0);
    for (folder, files) in folders {
        let left_out = files.iter().filter(|(is_left_out, _)| *is_left_out).count();
        if left_out != 0 && left_out != files.len() {
            return Err("Git leaves out only some files of a folder".into());
        }
        let made_up = [TARGETS[0].warning_name];
        let names = if folder == MADE_UP { &made_up } else { names };
        bad += unseen::files_without_warning(&repository.join(folder), names).len();
        if left_out == 0 {
            let missing = |(_, file): &&(bool, &str)| !repository.join(file).is_file();
            bad += files.iter().filter(missing).count();
        }
        all_left_out += left_out;
    }
    match bad {
        0 => Ok(all_left_out),
        _ => Err(format!("{bad} are missing or have no warning")),
    }
}

/// Tests `check_tracked` with a repository of its own.
fn tracked_files() {
    let scratch = scratch("repository");
    let names = [TARGETS[0].warning_name];
    let check = || check_tracked(&scratch, &names);
    let folder = scratch.join("docs/unseen-isa");
    let (one, two) = (folder.join("one.md"), folder.join("two.md"));
    let text = format!("> {}\n", unseen::warning(names[0]));
    fs::create_dir_all(&folder).unwrap();
    for file in [&one, &two, &scratch.join("public.md")] {
        fs::write(file, &text).unwrap();
    }
    git(&scratch, &["init", "--quiet"]);
    assert!(check().is_err(), "files that Git does not know");
    git(&scratch, &["add", "."]);
    assert!(check() == Ok(0), "a normal checkout");

    // The whole message, so it has no name, no folder and no text of a file.
    let counts = |count: usize| {
        let expected = format!("{count} are missing or have no warning");
        check().is_err_and(|error| error == expected)
    };
    fs::write(&one, "no warning\n").unwrap();
    assert!(counts(1), "a file without a warning");
    fs::write(&two, "no warning\n").unwrap();
    assert!(counts(2), "two files without a warning");
    fs::write(&two, &text).unwrap();
    fs::remove_file(&one).unwrap();
    assert!(counts(1), "a missing file");
    fs::write(&one, &text).unwrap();

    // Other folders with this name count too, and folders inside them.
    let nested = scratch.join("crates/new/unseen-isa/src/unseen-isa");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("deep.rs"), "// no warning\n").unwrap();
    git(&scratch, &["add", "."]);
    assert!(counts(1), "a folder in another place");
    fs::write(nested.join("deep.rs"), text.replacen('>', "//", 1)).unwrap();
    assert!(check() == Ok(0), "the other folder has its warning");
    fs::write(nested.join("new.rs"), "// no warning\n").unwrap();
    assert!(counts(1), "a file that Git does not know yet");
    fs::remove_file(nested.join("new.rs")).unwrap();
    git(&scratch, &["add", "."]);
    fs::remove_dir_all(&folder).unwrap();
    assert!(check().is_err(), "a missing folder without sparse checkout");
    git(&scratch, &["checkout-index", "--all", "--index"]);
    assert!(check() == Ok(0), "the files are back");

    let leave_out = |pattern: &str| {
        let set = ["sparse-checkout", "set", "--no-cone", "/*", pattern];
        git(&scratch, &set);
    };
    leave_out("!/docs/unseen-isa/one.md");
    assert!(!one.exists() && two.exists(), "the partial checkout");
    assert!(check().is_err(), "a part of the files is left out");
    leave_out("!/docs/unseen-isa/");
    assert!(!folder.exists(), "the sparse checkout");
    assert!(check() == Ok(2), "all files are left out");
    // Somebody can still put a file there.
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("new.md"), "no warning\n").unwrap();
    assert!(check().is_err(), "a new file in a sparse checkout");
    fs::remove_dir_all(&scratch).unwrap();
}

fn warning_files() {
    let names = [TARGETS[0].warning_name];
    let bad = unseen::files_without_warning(Path::new(FILES), &names);
    assert!(bad.is_empty(), "the made-up files need a warning");

    let scratch = scratch("headers");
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
    fs::write(scratch.join("quoted.md"), format!("> {header}\n")).unwrap();
    symlink(&good, &link).unwrap();
    let bad = unseen::files_without_warning(&scratch, &names);
    fs::remove_dir_all(&scratch).unwrap();
    assert!(bad == [link, bad_header], "first-line and symlink checks");
}

fn git(repository: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    command.args(arguments).current_dir(repository);
    let output = command.output().unwrap();
    assert!(output.status.success(), "git {} failed", arguments[0]);
    // The error of `from_utf8` would show the names of protected files.
    let text = String::from_utf8(output.stdout).ok();
    text.expect("the answer of git is not UTF-8")
}

/// Git must not print the content of protected files. This prints no paths.
fn git_attributes() {
    let files = git(
        &repository(),
        &["ls-files", "-z", "--cached", "--others", "--", PROTECTED],
    );
    let mut files: Vec<_> = files.split_terminator('\0').collect();
    assert!(!files.is_empty(), "git does not list the made-up files");
    // Files that somebody adds later, in any folder.
    files.extend(["unseen-isa/new", "new/unseen-isa/deep/new.rs"]);
    // Not as arguments: everybody can see those of a running program.
    let mut command = Command::new("git");
    command.args(["check-attr", "--stdin", "-z", "binary"]);
    command.current_dir(repository());
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut command = command.spawn().unwrap();
    let mut input = command.stdin.take().unwrap();
    let names = files.join("\0") + "\0";
    // While Git answers, so that neither waits for the other.
    let writer = thread::spawn(move || input.write_all(names.as_bytes()));
    let output = command.wait_with_output().unwrap();
    let is_written = writer.join().unwrap().is_ok();
    assert!(output.status.success() && is_written, "git check-attr");
    // For each file: its name, the attribute and the value.
    let answer: Vec<_> = output.stdout.split(|byte| *byte == 0).collect();
    let values = answer.chunks_exact(3).map(|answer| answer[2]);
    assert!(
        values.len() == files.len() && values.into_iter().all(|value| value == b"set"),
        "a protected file is not binary for Git"
    );
}

fn normal_searches() {
    let output = Command::new("rg")
        .args(["--files", "crates/cli/tests"])
        .current_dir(repository())
        .output()
        .expect("this test needs ripgrep (rg)");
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

    let own = std::process::id().to_string();
    let worker = || {
        let mut command = test_command(&["panic", NAME]);
        command.env(WORKER, &own);
        command
    };
    let output = worker().output().unwrap();
    status(output, false, "direct worker entry with visible output");
    let output = worker().stderr(Stdio::null()).output().unwrap();
    status(output, false, "direct worker entry with visible stdout");
    let output = worker().stdout(Stdio::null()).output().unwrap();
    assert!(
        output.status.code() == Some(1) && output.stderr.is_empty(),
        "direct worker entry with visible stderr"
    );
    // With discarded output, only the wrong parent can be the reason.
    let quiet = |parent: &str| {
        let mut command = test_command(&model);
        command.env(WORKER, parent);
        command.stdout(Stdio::null()).stderr(Stdio::null());
        command.status().unwrap().code()
    };
    assert!(quiet(&own) == Some(0), "a worker of this process");
    assert!(quiet("1") == Some(1), "a worker whose parent has ended");

    status(run(&["test-public-target"]), false, "direct public test");
    for command in ["model", "public-target"] {
        mistyped(run(&[command, "toymn"]), command);
    }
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

/// Commands for a public ISA must not quote protected files, however they get them.
fn protected_files() {
    let refused = |arguments: &[&str], directory: &Path, check: &str| {
        let output = test_command(arguments)
            .current_dir(directory)
            .output()
            .unwrap();
        status(output, false, check);
    };
    let scratch = scratch("files");
    let path = |name: &str| scratch.join(name).to_str().unwrap().to_owned();
    let write = |name: &str, text: &str| fs::write(scratch.join(name), text).unwrap();
    symlink(FILES, scratch.join("folder")).unwrap();
    symlink(MALFORMED, scratch.join("link.rules")).unwrap();
    fs::copy(MALFORMED, scratch.join("copy.rules")).unwrap();
    // Without the warning, only the name can show what they are.
    let bad_line = "0unseenreg15.UNSEEN_ADD\n";
    let named = format!("{NAME}.rules");
    let capitals = format!("old-{}.txt", NAME.to_uppercase());
    let real_name = format!("{}.rules", unseen::WARNING_NAMES[0].to_lowercase());
    for name in [&named, &capitals, &real_name] {
        write(name, bad_line);
    }
    symlink(path(&named), scratch.join("renamed.rules")).unwrap();

    // Without a warning or a name, only the resolved path can show what this is.
    let folder = scratch.join("unseen-isa");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plain.rules"), bad_line).unwrap();
    symlink(folder.join("plain.rules"), scratch.join("away.rules")).unwrap();

    for (file, check) in [
        ("away.rules", "link to a protected file without a warning"),
        ("folder/malformed.rules", "link to the folder"),
        ("folder/missing.rules", "missing file in a linked folder"),
        ("link.rules", "link to a protected file"),
        ("copy.rules", "copy with the warning"),
        (&named, "copy with the name"),
        (&capitals, "copy with the name in capitals"),
        (&real_name, "copy with the name of the warning"),
        ("renamed.rules", "link to a copy with the name"),
    ] {
        let file = path(file);
        refused(&["check-rules", "toymin", &file], &scratch, check);
        refused(&["work-list", "toymin", &file], &scratch, check);
        let prove = ["prove", "toymin", &file, "--seconds", "9"];
        refused(&prove, &scratch, check);
    }
    let relative = ["check-rules", "toymin", "malformed.rules"];
    refused(&relative, Path::new(FILES), "name from inside the folder");

    // `generate` finds the file itself.
    for source in ["link.rules", "copy.rules", &named] {
        let rules = scratch.join("rules");
        fs::create_dir(&rules).unwrap();
        symlink(path(source), rules.join("toymin.rules")).unwrap();
        let (output, rules_path) = (path("generated"), path("rules"));
        let generate = [
            "generate",
            &output,
            "--rules",
            &rules_path,
            "--allow-unproved",
            "toymin",
        ];
        refused(&generate, &scratch, "rules of generate");
        assert!(!Path::new(&output).exists(), "generation wrote files");
        fs::remove_dir_all(&rules).unwrap();
    }

    // Public files keep their errors.
    write("public.rules", bad_line);
    let output = run(&["check-rules", "toymin", &path("public.rules")]);
    assert!(
        output.status.code() == Some(1)
            && output.stdout.is_empty()
            && contains(&output.stderr, "public.rules: line 1"),
        "the error for a public file changed"
    );
    fs::remove_dir_all(&scratch).unwrap();
}

fn rules_from_stdin() {
    let with_file = |arguments: &[&str], file: &str| {
        let file = fs::File::open(file).unwrap();
        test_command(arguments).stdin(file).output().unwrap()
    };
    let prove = ["prove", NAME, "/dev/stdin", "--seconds", "60"];
    status(with_file(&prove, CORRECT), true, "correct rules from stdin");
    status(with_file(&prove, WRONG), false, "wrong rules from stdin");
    let list = ["work-list", NAME, "/dev/stdin"];
    status(with_file(&list, MALFORMED), false, "bad rules from stdin");
    let public = ["check-rules", "toymin", "/dev/stdin"];
    status(with_file(&public, MALFORMED), false, "protected stdin");

    // A pipe has no name, so only the warning can show what it is.
    let mut cat = Command::new("cat");
    let mut cat = cat.arg(MALFORMED).stdout(Stdio::piped()).spawn().unwrap();
    let mut command = test_command(&public);
    let output = command.stdin(cat.stdout.take().unwrap()).output().unwrap();
    cat.wait().unwrap();
    status(output, false, "protected text from a pipe");
}

/// The soft and the hard limit of this process.
fn core_limits() -> String {
    let limits = fs::read_to_string("/proc/self/limits").unwrap();
    let line = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max core file size"));
    let words: Vec<_> = line.unwrap().split_whitespace().take(2).collect();
    words.join(" ")
}

/// Core dumps contain the whole memory, so neither way to run a marked command may
/// leave one. If the command ends, its worker must end too. Otherwise a long proof
/// goes on where nobody sees it.
fn core_dumps_and_signals() {
    // The outer command can have forbidden core dumps completely already.
    let expected = if core_limits().ends_with(" 0") {
        "0 0"
    } else {
        "1 1"
    };
    let scratch = scratch("signals");
    let file = scratch.join("worker");
    let is_running = |process: &str| {
        // The state follows the name in parentheses. Z is a process that has ended.
        let stat = fs::read_to_string(format!("/proc/{process}/stat"));
        stat.is_ok_and(|stat| !stat.rsplit(") ").next().unwrap().starts_with('Z'))
    };
    let wait_until = |condition: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !condition() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        condition()
    };
    // Ctrl-C is INT. A background shell can ignore it, and children inherit that. So
    // Perl sets it back first: only newer versions of `env` can do this.
    for (signal, options) in [
        ("INT", &[][..]),
        ("TERM", &[]),
        ("KILL", &[]),
        ("INT", &[DETAILS]),
    ] {
        let mut command = Command::new("perl")
            .args(["-e", "$SIG{INT} = 'DEFAULT'; exec @ARGV or die", "--"])
            .arg(std::env::current_exe().unwrap())
            .arg("--fixture-command")
            .args(options)
            .args(["wait", NAME, file.to_str().unwrap()])
            .env_remove(WORKER)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = wait_until(&|| file.exists());
        // Only the command gets the signal, not the worker.
        let sent = Command::new("kill")
            .args(["-s", signal, &command.id().to_string()])
            .status()
            .unwrap();
        command.wait().unwrap();
        assert!(started && sent.success(), "the command did not start");
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        let (worker, limits) = text.split_once('\n').unwrap();
        let is_own_process = worker == command.id().to_string();
        assert!(is_own_process == !options.is_empty(), "which process works");
        let ended = wait_until(&|| !is_running(worker));
        if !ended {
            Command::new("kill").arg(worker).status().unwrap();
        }
        assert!(ended, "the worker went on after {signal}");
        assert!(limits == expected, "a crash could leave a core dump");
    }
    fs::remove_dir_all(&scratch).unwrap();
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
    let scratch = scratch("generation");
    let directory = scratch.join("targets");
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

    // The only folder where such files may be. A link must not lead out of it.
    let folder = scratch.join("target/unseen-isa");
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    for name in ["../out", "a/../../out"] {
        status(run(&["generate", &path(name), NAME]), false, "a way out");
    }
    fs::create_dir_all(&folder).unwrap();
    symlink(&scratch, folder.join("link")).unwrap();
    let link = ["generate", &path("link/out"), NAME];
    status(run(&link), false, "a link out of the folder");
    fs::remove_file(folder.join("link")).unwrap();
    // Without `target` before it, Git does not ignore the folder.
    let elsewhere = scratch.join("unseen-isa/out");
    let elsewhere = ["generate", elsewhere.to_str().unwrap(), NAME];
    status(run(&elsewhere), false, "another folder");
    assert!(files_in(&scratch).is_empty(), "a refusal wrote files");

    status(run(&["generate", &path("quiet"), NAME]), true, "generation");
    detail(&["generate", &path("details"), "toymin", NAME], true, &[]);
    let names = [TARGETS[0].warning_name];
    let bad = unseen::files_without_warning(&folder, &names).len();
    assert!(bad == 0, "{bad} generated files have no warning");
    let written = files_in(&scratch);
    let is_inside = written.iter().all(|file| file.starts_with(&folder));
    assert!(is_inside, "generated files in another folder");
    assert!(folder.join("README.md").is_file(), "the file at the top");
    // Three targets, so this has not checked empty folders.
    assert!(written.len() > 30, "only {} files", written.len());
    let public = ["generate", &path("quiet"), "toymin"];
    status(run(&public), false, "a public ISA in the protected folder");
    assert!(files_in(&scratch) == written, "a public ISA changed files");
    let path = path("kinds");
    let write = |file| run(&["write-target", NAME, &path, file]);
    status(write("a.cpp"), true, "a known kind of file");
    let before = files_in(&folder);
    status(write("a.new"), false, "no warning is possible in this file");
    assert!(
        files_in(&folder) == before,
        "it wrote a file without a warning"
    );
    links_in_generated_files(&scratch);
    fs::remove_dir_all(&scratch).unwrap();
}

/// `generate` deletes what does not belong into the folder of a target, so it must not
/// follow a link there, also for a public ISA.
fn links_in_generated_files(scratch: &Path) {
    let outside = scratch.join("outside");
    let kept = outside.join("kept");
    fs::create_dir(&outside).unwrap();
    fs::write(&kept, "kept").unwrap();
    let is_same = || files_in(&outside) == [&*kept] && fs::read(&kept).unwrap() == b"kept";
    let protected = scratch.join("target/unseen-isa");
    let public = scratch.join("public");
    for (isa, folder) in [(NAME, protected.join("links")), ("toymin", public)] {
        let is_public = isa != NAME;
        let generate = || run(&["generate", folder.to_str().unwrap(), isa]);
        let passed = |passed, check| {
            let output = generate();
            match is_public {
                true => assert!(output.status.success() == passed, "{check}"),
                false => status(output, passed, check),
            }
        };
        passed(true, "a folder without links");
        let files = files_in(&folder);
        let target = fs::read_dir(&folder).unwrap().next().unwrap();
        let target = target.unwrap().path();

        // A link in the place of a file, of a folder, and of something else.
        let (file, part) = (target.join("CMakeLists.txt"), target.join("MCTargetDesc"));
        fs::remove_file(&file).unwrap();
        fs::remove_dir_all(&part).unwrap();
        symlink(&kept, &file).unwrap();
        symlink(&outside, &part).unwrap();
        symlink(&outside, target.join("more")).unwrap();
        passed(true, "links inside the folder of a target");
        assert!(is_same(), "it followed a link inside the folder");
        let has_link = files.iter().any(|file| file.is_symlink()) || part.is_symlink();
        assert!(files_in(&folder) == files && !has_link, "the links stay");

        fs::remove_dir_all(&target).unwrap();
        symlink(&outside, &target).unwrap();
        passed(false, "the folder of a target is a link");
        assert!(is_same(), "it followed the link to the folder");
        fs::remove_file(&target).unwrap();
        if is_public {
            // No files of a public ISA between the protected ones, also not in a new folder.
            for inside in ["", "links"] {
                symlink(protected.join(inside), &target).unwrap();
                let before = files_in(&protected);
                status(generate(), false, "a link to the protected folder");
                assert!(files_in(&protected) == before, "it changed protected files");
                fs::remove_file(&target).unwrap();
            }
        }
    }
    let top = protected.join("README.md");
    fs::remove_file(&top).unwrap();
    symlink(&kept, &top).unwrap();
    let path = protected.join("links");
    let output = run(&["generate", path.to_str().unwrap(), NAME]);
    status(output, false, "the file with the warning is a link");
    assert!(is_same(), "it wrote the warning through a link");
}

fn is_unseen(file: &Path) -> bool {
    file.components()
        .any(|part| part.as_os_str() == "unseen-isa")
}

/// All files and links below a folder, sorted.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut files = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        match entry.file_type().unwrap().is_dir() {
            true => files.extend(files_in(&entry.path())),
            false => files.push(entry.path()),
        }
    }
    files.sort();
    files
}

/// Runs a command in a folder that is also its home, its folder for temporary files and
/// the one for the logs of runs. So every file that it writes shows up there.
fn run_in(folder: &Path, arguments: &[&str]) -> Output {
    let mut command = test_command(arguments);
    command.current_dir(folder);
    for name in ["HOME", "TMPDIR", "VB_RUNS"] {
        command.env(name, folder);
    }
    for name in ["XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"] {
        command.env_remove(name);
    }
    command.stdin(Stdio::null()).output().unwrap()
}

/// How the tests of generated compilers write their files.
fn files_of_tests() {
    let scratch = scratch("tests");
    let folder = scratch.join("target/unseen-isa/tests");
    fs::create_dir_all(&folder).unwrap();
    let names = [TARGETS[0].warning_name];
    let warning = unseen::warning(names[0]);
    let top = scratch.join("target/unseen-isa/README.md");
    assert!(
        programs::unseen::write(&folder.join("a.c"), "x\n").is_err(),
        "no top"
    );
    fs::write(&top, "something else\n").unwrap();
    assert!(
        programs::unseen::write(&folder.join("a.c"), "x\n").is_err(),
        "no mark"
    );
    fs::write(&top, format!("> {warning}\n")).unwrap();

    for name in [
        "a.ll",
        "a.mir",
        "a.s",
        "a.yaml",
        "a.txt",
        "a.problems",
        "a.skipped",
    ] {
        let file = folder.join(name);
        programs::unseen::write(&file, "one\ntwo\n").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let line = text.lines().position(|line| line == "one").unwrap();
        assert!(
            line == programs::unseen::added_lines(&file),
            "{name}: line numbers"
        );
    }
    let file = folder.join("a.c");
    programs::unseen::write(&file, "one\n").unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text == format!("// {warning}\n#line 1\none\n"), "a C file");
    assert!(
        programs::unseen::added_lines(&file) == 0,
        "#line corrects the numbers"
    );
    assert!(
        programs::unseen::write(&folder.join("a.new"), "x").is_err(),
        "unknown"
    );
    // Whoever compiles programs writes through this.
    let tools = programs::Tools::new(PathBuf::new(), String::new(), folder.clone()).unwrap();
    let file = tools.write("b.s", "one\n").unwrap();
    let messages = programs::Run {
        success: false,
        output: String::new(),
        errors: format!("{}:2:1: error: x\n", file.display()),
    };
    assert!(messages.complaints(&file) == [(1, "error: x")], "a message");
    assert!(tools.write("b.new", "x").is_err(), "unknown, with tools");
    let bad = unseen::files_without_warning(&scratch, &names).len();
    assert!(bad == 0, "{bad} files of tests have no warning");

    let public = scratch.join("a.new");
    programs::unseen::write(&public, "one\n").unwrap();
    let same = fs::read(&public).unwrap() == b"one\n";
    assert!(
        same && programs::unseen::added_lines(&public) == 0,
        "a public file"
    );
    fs::remove_dir_all(&scratch).unwrap();
    // This process has no registry of its own, so no ISA is unseen here.
    let temporary = Path::new("target/tmp");
    assert!(unseen::folder_for_tests("toymin", temporary) == temporary);
    status(
        run(&["folder-for-tests", NAME]),
        true,
        "the folder of tests",
    );
}

/// The search for single instructions prints only the status, and stores nothing.
fn searches() {
    let scratch = scratch("search");
    let search = ["find-operations", NAME, "--seconds", "60"];
    let list = ["work-list", NAME, CORRECT, "--seconds", "60", "--json"];
    // The list names the operations without a rule.
    for (arguments, expected) in [
        (&search[..2], ADD),
        (&search, ADD),
        // It names each instruction on the stream for errors.
        (&[&search[..], &["--log"]].concat(), ADD),
        (&list[..5], "mulhu"),
        (&list, "mulhu"),
    ] {
        let check = arguments[0];
        status(run_in(&scratch, arguments), true, check);
        let output = run_in(&scratch, &[&[DETAILS], arguments].concat());
        let warning = unseen::warning(TARGETS[0].warning_name);
        assert!(
            output.status.success()
                && output.stdout.starts_with(warning.as_bytes())
                && contains(&output.stdout, expected),
            "{check}: the details"
        );
        let entries = fs::read_dir(&scratch).unwrap().count();
        assert!(entries == 0, "{check}: it wrote files");
    }
    for (arguments, check) in [
        (
            &["find-operations", NAME, "--seconds", "bad"][..],
            "a bad limit",
        ),
        (&["find-operations", NAME, "--unknown"], "a bad option"),
        (
            &["work-list", NAME, MALFORMED, "--seconds", "60"],
            "bad rules for the search",
        ),
        (
            &["work-list", "toymin", MALFORMED, "--seconds", "60"],
            "protected rules with a public ISA",
        ),
    ] {
        status(run_in(&scratch, arguments), false, check);
    }
    fs::remove_dir_all(&scratch).unwrap();
}

fn in_two(name: &str, separator: &str) -> String {
    let (start, end) = name.split_at(name.len() / 2);
    format!("{start}{separator}{end}")
}

/// The command names only the run, and its log says which ISA it is for.
fn breakdown_of_a_run() {
    let scratch = scratch("breakdown");
    let start = |isa: &str| {
        format!(
            r#"{{"number":0,"milliseconds":1,"event":{{"started":{{"isa":"{isa}","proof_seconds":1.0,"question_seconds":1.0}}}}}}"#
        )
    };
    let damaged = |isa: &str| start(isa).replace("proof_seconds", ADD);
    for (name, log) in [
        ("whole", start(NAME)),
        ("warning-name", start(TARGETS[0].warning_name)),
        ("damaged", damaged(NAME)),
        ("spelled", start(&in_two(TARGETS[0].warning_name, "-"))),
        ("spaced", start(&in_two(TARGETS[0].warning_name, " "))),
        (
            "line-break",
            start(&format!("x\\n{}", TARGETS[0].warning_name)),
        ),
        ("cut", start(NAME).replace("1.0}}}", "")),
    ] {
        let folder = scratch.join(name);
        fs::create_dir_all(&folder).unwrap();
        let end = if name == "cut" { "" } else { "\n" };
        fs::write(folder.join("log.jsonl"), log + end).unwrap();
        let mut command = test_command(&["breakdown", name]);
        let output = command.env("VB_RUNS", &scratch).output().unwrap();
        status(output, false, name);
    }
    fs::remove_dir_all(&scratch).unwrap();
}

/// These commands refuse a marked target before they write any file, also with details:
/// they print no facts and start no program.
fn commands_without_protected_output() {
    let scratch = scratch("agents");
    let (program, started) = (scratch.join("claude"), scratch.join("started"));
    let text = format!("#!/bin/sh\ntouch '{}'\n", started.display());
    fs::write(&program, text).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let options = "--claude-version 1 --model none --budget 1 --entry-limit 1 --agents 1 \
                   --group-size 1 --attempts 1 --stuck-seconds 1 --stop-seconds 1 --seconds 1";
    let mut run = vec!["run", "selection", NAME, "unseen-test"];
    run.extend(["--claude", program.to_str().unwrap()]);
    run.extend(options.split_whitespace());
    let continued = [&run[..], &["--continue"]].concat();
    let mcp = ["mcp", "selection", NAME, "unseen-test", "--seconds", "1"];
    // This folder is allowed without rules.
    let folder = scratch.join("target/unseen-isa/out");
    let mut generate = vec!["generate", folder.to_str().unwrap(), "--rules", FILES];
    generate.extend(["--allow-hand-written", "--allow-unproved", NAME]);
    let refusal = "this command has no protected output workflow";
    let warning = unseen::warning(TARGETS[0].warning_name);
    for arguments in [
        &["prompt", NAME, "add"][..],
        &["breakdown", NAME],
        &["run", "search", NAME, "unseen-test"],
        &["breakdown", "a-run", "--hand-written", NAME],
        &mcp,
        &run,
        &continued,
        &generate,
    ] {
        status(run_in(&scratch, arguments), false, arguments[0]);
        let output = run_in(&scratch, &[&[DETAILS], arguments].concat());
        assert!(
            output.status.code() == Some(1)
                && output.stdout.starts_with(warning.as_bytes())
                && output.stdout.split(|byte| *byte == b'\n').count() == 3
                && contains(&output.stderr, refusal),
            "{}: only the warning and the refusal",
            arguments[0]
        );
        contains_no_details(&output.stdout, arguments[0]);
        contains_no_details(&output.stderr, arguments[0]);
        assert!(!started.exists(), "{}: a program started", arguments[0]);
        let entries = fs::read_dir(&scratch).unwrap().count();
        assert!(entries == 1, "{}: it wrote files", arguments[0]);
    }
    fs::remove_dir_all(&scratch).unwrap();
}

/// Cargo repeats the warnings of crates at each call, also if it has built them already. The
/// end-to-end script runs here with the real Cargo and a small workspace, in which a crate in
/// a folder for the unseen ISA has a warning.
fn warnings_of_cargo() {
    let directory = scratch("cargo");
    let write = |name: &str, text: &str| {
        let file = directory.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        let mode = if name.ends_with(".sh") { 0o755 } else { 0o644 };
        fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
    };
    let script = fs::read_to_string(repository().join("scripts/e2e.sh")).unwrap();
    write("scripts/e2e.sh", &script);
    for name in ["build-llvm.sh", "fetch-programs.sh"] {
        write(&format!("scripts/{name}"), "#!/bin/sh\n");
    }
    write(
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"cli\", \"unseen-isa/other\"]\n",
    );
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
    };
    write("unseen-isa/other/Cargo.toml", &package("other"));
    let program = "[[bin]]\nname = \"vb\"\npath = \"src/main.rs\"\n\
                   [dependencies]\nother = { path = \"../unseen-isa/other\" }\n";
    write("cli/Cargo.toml", &(package("cli") + program));
    // It knows no unseen ISA.
    write(
        "cli/src/main.rs",
        "fn main() { other::f(); let ask = std::env::args().nth(1).unwrap(); \
         std::process::exit((ask == \"unseen-folder\") as i32) }",
    );
    write(
        "cli/examples/test-targets.rs",
        "fn main() { other::f(); println!(\"example 1\"); eprintln!(\"example 2\") }",
    );
    write(
        "cli/tests/mc.rs",
        "#[test] #[ignore] fn t() { other::f(); println!(\"test 1\"); eprintln!(\"test 2\"); \
         assert!(std::env::var_os(\"FAIL\").is_none()) }",
    );
    let quoted = format!("let x = {:?};", format!("{ADD} {REGISTER}"));
    let other = |code: &str| {
        let text = format!("pub fn f() {{ {code} }}\n");
        write("unseen-isa/other/src/lib.rs", &text);
    };
    let run = |program: &str, arguments: &[&str], fail: bool| {
        let mut command = Command::new(program);
        command.args(arguments).current_dir(&directory);
        command.env("CARGO_TARGET_DIR", directory.join("target"));
        command.env("VB_ROOT", &directory).env("VB_HEAVY", "1");
        for name in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "FAIL", "VB_BUILD"] {
            command.env_remove(name);
        }
        if fail {
            command.env("FAIL", "1");
        }
        command.output().unwrap()
    };
    let script = |fail| run("bash", &["scripts/e2e.sh", "toymin", "mc"], fail);

    other(&quoted);
    for fail in [false, true] {
        let output = script(fail);
        contains_no_details(&output.stdout, "a warning in an unseen crate");
        contains_no_details(&output.stderr, "a warning in an unseen crate");
        // What the programs themselves say is there, on the right stream.
        for text in ["example", "test"] {
            let is_there = contains(&output.stdout, &format!("{text} 1"))
                && contains(&output.stderr, &format!("{text} 2"));
            assert!(is_there, "the output of the {text} is missing");
        }
        assert!(output.status.success() != fail, "the exit status");
        assert!(contains(&output.stdout, "not passed") == fail, "the status");
    }
    // Without the script, Cargo still shows the line, so this test would notice it.
    let output = run("cargo", &["build", "--quiet"], false);
    let is_shown = output.status.success() && contains(&output.stderr, ADD);
    assert!(is_shown, "Cargo has not repeated the warning");

    other(&format!("{quoted} mistake"));
    status(script(false), false, "a mistake in an unseen crate");

    // Warnings about public code stay visible.
    other("");
    write("cli/src/main.rs", "fn main() { let public = 1; }");
    let output = script(false);
    assert!(
        contains(&output.stderr, "let public = 1"),
        "a public warning is missing"
    );
    fs::remove_dir_all(&directory).unwrap();
}

fn e2e() {
    // A copy of the scripts, so that every file that they write is in this folder.
    let directory = scratch("script-stub");
    let this = std::env::current_exe().unwrap();
    let (programs, scripts) = (directory.join("programs"), directory.join("scripts"));
    for folder in [&programs, &scripts, &programs.join("debug")] {
        fs::create_dir_all(folder).unwrap();
    }
    for name in ["e2e.sh", "build-llvm.sh", "heavy.sh"] {
        fs::copy(repository().join("scripts").join(name), scripts.join(name)).unwrap();
    }
    // These two need the network, and know nothing about the ISA.
    for name in ["patch-llvm.sh", "fetch-programs.sh"] {
        fs::write(scripts.join(name), "#!/bin/sh\n").unwrap();
        let executable = fs::Permissions::from_mode(0o755);
        fs::set_permissions(scripts.join(name), executable).unwrap();
    }
    // build-llvm.sh reads it.
    let url = "crates/emit/bug-report-url.txt";
    fs::create_dir_all(directory.join("crates/emit")).unwrap();
    fs::copy(repository().join(url), directory.join(url)).unwrap();
    for name in STUBS {
        symlink(&this, programs.join(name)).unwrap();
    }
    symlink(&this, programs.join("debug/vb")).unwrap();
    let llvm = directory.join("llvm-root");
    let parent_path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(
        [programs.clone()]
            .into_iter()
            .chain(std::env::split_paths(&parent_path)),
    )
    .unwrap();
    let script = |arguments: &[&str]| {
        let mut command = Command::new("bash");
        command
            .arg("scripts/e2e.sh")
            .args(arguments)
            .current_dir(&directory)
            .env("PATH", &path)
            .env("CARGO_TARGET_DIR", &programs)
            .env("TMPDIR", &directory)
            .env("VB_ROOT", &llvm)
            // If the gate breaks, the stub still cannot start LLVM or its tests.
            .env("VB_HEAVY", "1")
            .env_remove(WORKER);
        // They may be set for this test, and change what the script does.
        for name in ["VB_SMALL", "VB_FIRST", "VB_BACKGROUND", "VB_BUILD"] {
            command.env_remove(name);
        }
        command
    };
    for args in [
        vec![NAME, "model"],
        vec![NAME, "model", "--update"],
        vec![NAME, "mc", "--update"],
        vec![NAME, "unknown"],
        vec![NAME, REGISTER],
        vec![NAME],
        vec!["toymin", NAME],
        vec!["toymin", MALFORMED],
    ] {
        let output = script(&args).output().unwrap();
        status(output, false, "public script gate");
        assert!(!directory.join("target").exists(), "a refusal wrote files");
    }
    let before = files_in(&directory);
    // heavy.sh starts the script again, and has its locks in `VB_ROOT`.
    let waiting = |arguments: &[&str]| {
        let mut command = script(arguments);
        command.env_remove("VB_HEAVY").output().unwrap()
    };
    let output = waiting(&["toymin", "mc"]);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "a public ISA with stubs: {errors}");
    let public: BTreeSet<_> = files_in(&directory).into_iter().collect();
    let names = |files: &[PathBuf]| files.iter().any(|file| is_unseen(file));
    assert!(
        !names(&files_in(&directory)),
        "a public ISA used the folder"
    );

    // Mistakes that have nothing to do with an unseen ISA stay visible.
    let output = script(&["toymn", "model"]).output().unwrap();
    mistyped(output, "public script with a mistyped name");
    let broken = |error: &str| {
        let mut command = script(&["toymin", "model"]);
        command.env(BROKEN_BUILD, error).output().unwrap()
    };
    let output = broken("error: the build is broken");
    assert!(
        !output.status.success()
            && output.stdout.is_empty()
            && output.stderr == b"error: the build is broken\n",
        "the script must show why a build fails"
    );
    // The compiler quotes the line with the mistake.
    let error = format!("error: expected `;`\n --> x/unseen-isa/lib.rs:1:2\n1 | {ADD} {REGISTER}");
    status(
        broken(&error),
        false,
        "a mistake in an unseen specification",
    );

    let check_files = |check: &str| {
        for file in files_in(&directory) {
            if is_unseen(&file) || before.contains(&file) || public.contains(&file) {
                continue;
            }
            panic!("{check}: a file outside of the protected folders");
        }
        // The stubs' own files are in `tmp`, like those of a crash of a compiler.
        for folder in ["target/unseen-isa/logs", "llvm-root/build/unseen-isa"] {
            let names = [TARGETS[0].warning_name];
            let folder = directory.join(folder);
            let bad = unseen::files_without_warning(&folder, &names);
            // Only this file has it for what CMake, Ninja and LLVM write.
            let top = folder
                .ancestors()
                .find(|folder| folder.ends_with("unseen-isa"));
            let top = top.unwrap().join("README.md");
            let is_there = top.is_file() || !folder.exists();
            assert!(is_there, "{check}: no file with the warning at the top");
            // This file has only the arguments of CMake, and build-llvm.sh compares it.
            let bad = bad.iter().filter(|file| !file.ends_with("vb-arguments"));
            assert!(bad.count() == 0, "{check}: a file without a warning");
        }
    };
    for stage in ["mc", "mc-all", "required"] {
        let output = script(&[NAME, stage]).output().unwrap();
        status(output, true, stage);
        check_files(stage);
        // Otherwise the test would not notice if the stubs never ran.
        let log = directory.join(format!("target/unseen-isa/logs/{stage}.log"));
        let log = fs::read(log).unwrap();
        assert!(contains(&log, ADD) && contains(&log, ": ok"), "the log");
    }
    // An error of the script itself, which names the log.
    let log = directory.join("target/unseen-isa/logs/mc.log");
    fs::remove_file(&log).unwrap();
    fs::create_dir(&log).unwrap();
    let output = script(&[NAME, "mc"]).output().unwrap();
    status(output, false, "a log that it cannot write");
    fs::remove_dir(&log).unwrap();
    // The usual search from any folder leaves out the LLVM build.
    let build = llvm.join("build");
    for (folder, start) in [
        (&llvm, "build"),
        (&build, "."),
        (&build.join("unseen-isa"), "."),
    ] {
        let mut command = Command::new("rg");
        // Not the rules of our own repository, around this folder.
        command.args(["--files", "--no-ignore-parent", start]);
        command.current_dir(folder);
        let output = command.output().expect("this test needs ripgrep (rg)");
        let has_files = contains(&output.stdout, "vb-arguments");
        assert!(has_files != folder.ends_with("unseen-isa"), "the search");
        assert!(
            !contains(&output.stdout, "unseen-isa"),
            "rg finds the build"
        );
    }
    status(waiting(&[NAME, "mc"]), true, "with heavy.sh");
    check_files("with heavy.sh");
    for step in ["cargo run", "cmake", "ninja", "cargo test"] {
        for end in ["fail", "abort"] {
            // CMake does not run again with the same arguments.
            let _ = fs::remove_dir_all(llvm.join("build/unseen-isa"));
            let mut command = script(&[NAME, "mc"]);
            command.env(BROKEN_STEP, format!("{step}:{end}"));
            let check = format!("{step}, {end}");
            status(command.output().unwrap(), false, &check);
            // The usual build must not come into contact with the failure.
            check_files(&check);
        }
    }
    let output = script(&[NAME, "mc", DETAILS]).output().unwrap();
    let warning = unseen::warning(TARGETS[0].warning_name);
    for stream in [&output.stdout, &output.stderr] {
        assert!(
            stream.starts_with(warning.as_bytes()) && contains(stream, ADD),
            "the script must print the warning before the details"
        );
    }
    assert!(output.status.success(), "the script with details");
    fs::remove_dir_all(&directory).unwrap();
}
