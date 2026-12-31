//! Output and file-header checks for unseen targets.
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{self, Component, Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::OnceLock,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;

/// The one registry for unseen targets. Add the specification here when it is
/// ready. The test binary supplies its own registry.
#[cfg(not(feature = "unseen-toy"))]
pub const TARGETS: &[Target] = &[];

/// Only the tests of a compiler for an unseen ISA use this feature.
#[cfg(feature = "unseen-toy")]
pub const TARGETS: &[Target] = &[Target {
    name: "toysecret",
    warning_name: "ToySecret",
    specification: || {
        let mut machine = toy_isas::toymin::machine();
        machine.name = "toysecret".into();
        (machine, toy_isas::toymin::abi())
    },
}];

/// The crates that describe unseen ISAs, after the names of the ISAs.
pub(crate) const CRATES: &[(&str, &str)] = &[
    #[cfg(feature = "unseen-toy")]
    ("toysecret", "toy-isas"),
];

/// Names that a warning may have. A file can need its warning before the
/// specification is in the registry.
pub const WARNING_NAMES: &[&str] = &["MicroBlaze"];

/// The registry that `run` got. All checks use it, so tests with a registry of
/// their own test the same functions.
static REGISTRY: OnceLock<&'static [Target]> = OnceLock::new();

fn registry() -> &'static [Target] {
    REGISTRY.get().copied().unwrap_or(TARGETS)
}

/// The command would use protected material without naming its ISA. `run` prints
/// only the fixed status for this error.
#[derive(Debug)]
struct Protected;

impl std::fmt::Display for Protected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not passed")
    }
}

impl std::error::Error for Protected {}

/// Searches leave out every folder with this name.
const FOLDER: &str = "unseen-isa";
/// The file with the warning at the top of a folder with generated files.
const TOP_FILE: &str = "README.md";

pub struct Target {
    pub name: &'static str,
    pub warning_name: &'static str,
    pub specification: fn() -> (Machine, Abi),
}

pub struct Scope<'a> {
    marked: &'a [&'a Target],
}

/// For a caller that has no arguments, such as a test. It has no access to unseen targets.
pub const PUBLIC: Scope<'static> = Scope { marked: &[] };

impl Scope<'_> {
    /// Whether the command names no unseen target.
    pub fn is_public(&self) -> bool {
        self.marked.is_empty()
    }

    pub fn with_model<T>(
        &self,
        isa: &str,
        limit: Duration,
        action: impl FnOnce(&TargetModel, u16) -> Result<T>,
    ) -> Result<T> {
        let Some(index) = registry().iter().position(|target| target.name == isa) else {
            return crate::with_model_within(isa, limit, action);
        };
        if !self.marked.iter().any(|target| target.name == isa) {
            bail!(Protected);
        }
        let (machine, abi) = (registry()[index].specification)();
        crate::use_model(
            isa,
            crate::targets().len() + index,
            machine,
            abi,
            limit,
            action,
        )
    }

    /// Reads a file that a command names. Without a marked target, it refuses
    /// protected files, because errors can quote them.
    pub fn read(&self, file: impl AsRef<Path>) -> Result<String> {
        let file = file.as_ref();
        if self.is_public() && is_protected_file(file) {
            bail!(Protected);
        }
        let text = fs::read_to_string(file);
        let text = text.with_context(|| format!("cannot read {}", file.display()))?;
        // Also finds copies with another name, and text from a pipe.
        if self.is_public() && text.contains(MARK) {
            bail!(Protected);
        }
        Ok(text)
    }

    /// Call this before a command writes files into a folder, or deletes some there, with
    /// exactly that folder: a link inside a folder can lead somewhere else. Files about an
    /// unseen ISA must be in `target/unseen-isa`, which gets a file with the warning. Those
    /// about a public one must not be in a protected folder.
    pub fn prepare_folder(&self, folder: &Path) -> Result<()> {
        let folder = path::absolute(folder)?;
        // The link `target` can lead to a folder with another name, but `unseen-isa` must
        // stay in the path, because searches leave out this name.
        let parts: Vec<_> = folder.components().collect();
        let is_inside = parts
            .windows(2)
            .any(|pair| pair[0].as_os_str() == "target" && pair[1].as_os_str() == FOLDER);
        // Create nothing before this: a link could lead out of the folder.
        let existing = folder.ancestors().find(|path| path.exists());
        let existing = existing.context("there is no such folder")?;
        let rest = folder.strip_prefix(existing).expect("an ancestor");
        let resolved = existing.canonicalize()?.join(rest);
        if self.is_public() {
            if is_in_protected_folder(&folder) || is_in_protected_folder(&resolved) {
                bail!(Protected);
            }
            return Ok(());
        }
        let goes_up = parts.contains(&Component::ParentDir);
        if !is_inside || goes_up || !is_in_protected_folder(&resolved) {
            bail!("files about an unseen ISA must be in target/{FOLDER}");
        }
        let top = resolved.ancestors().filter(|path| path.ends_with(FOLDER));
        let top = top.last().expect("the folder is in the path");
        fs::create_dir_all(top)?;
        let lines = self.warnings().map(|warning| format!("> {warning}\n"));
        let top_file = top.join(TOP_FILE);
        if top_file.is_symlink() {
            bail!("{TOP_FILE} in {FOLDER} is a link");
        }
        fs::write(top_file, lines.collect::<String>())?;
        Ok(())
    }

    /// Puts the warning before the text of a generated file about an unseen ISA. A kind of
    /// file whose comments are not known here is an error, so none is without a warning.
    pub fn add_warning(&self, path: &str, text: &mut String) -> Result<()> {
        if self.is_public() {
            return Ok(());
        }
        let comment = comment(Path::new(path))?;
        let lines = self.warnings().map(|line| format!("{comment} {line}\n"));
        text.insert_str(0, &lines.collect::<String>());
        Ok(())
    }

    fn warnings(&self) -> impl Iterator<Item = String> {
        let targets = self.marked.iter();
        targets.map(|target| warning(target.warning_name))
    }

    pub fn require_public_arguments(&self) -> Result<()> {
        if !self.is_public() {
            bail!(Protected);
        }
        Ok(())
    }
}

/// Use this before opening files or running checks from a public test suite.
pub fn require_public(isa: &str) -> Result<()> {
    if registry().iter().any(|target| target.name == isa) || is_in_protected_folder(Path::new(isa))
    {
        bail!(Protected);
    }
    Ok(())
}

/// Set by `scripts/e2e.sh` for an unseen ISA: all output goes to a log in the folder for it,
/// or comes after the warning.
const PROTECTED_OUTPUT: &str = "VB_UNSEEN_OUTPUT";

/// For the tests of a generated compiler. Gives access to an unseen ISA, but only if nobody
/// sees by accident what the tests print.
pub fn with_test_scope<T>(isa: &str, action: impl FnOnce(&Scope<'_>) -> Result<T>) -> Result<T> {
    let marked = registry().iter().find(|target| target.name == isa);
    let marked: Vec<_> = marked.into_iter().collect();
    if !marked.is_empty() && std::env::var_os(PROTECTED_OUTPUT).is_none() {
        bail!(Protected);
    }
    action(&Scope { marked: &marked })
}

/// How a comment starts in this kind of file. LLVM's assembler accepts `#` at the start of a
/// line for every target.
fn comment(path: &Path) -> Result<&'static str> {
    match path.extension().and_then(OsStr::to_str) {
        Some("c" | "cpp" | "h" | "inc" | "def" | "td") => Ok("//"),
        Some("txt" | "cmake" | "mir" | "yaml" | "s" | "problems" | "quality" | "skipped") => {
            Ok("#")
        }
        Some("ll") => Ok(";"),
        _ => bail!(
            "{}: no warning is possible in this kind of file",
            path.display()
        ),
    }
}

/// Where the tests of a generated compiler write their files. For a public ISA this is
/// `temporary`, Cargo's folder `target/tmp`. For an unseen one, it is the folder that
/// `scripts/e2e.sh` has made in this repository, also if `CARGO_TARGET_DIR` is another one.
pub fn folder_for_tests(isa: &str, temporary: &Path) -> PathBuf {
    match registry().iter().any(|target| target.name == isa) {
        true => {
            let repository = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
            let target = repository.expect("crates/cli").join("target");
            target.join(FOLDER).join("tests")
        }
        false => temporary.to_owned(),
    }
}

/// Writes a text file of a test. In a folder for an unseen ISA, it starts with the warning
/// from the file at the top of that folder.
pub fn write(path: &Path, text: &str) -> Result<()> {
    let folders = path.ancestors().filter(|folder| folder.ends_with(FOLDER));
    let Some(top) = folders.last() else {
        return Ok(fs::write(path, text)?);
    };
    let warning = fs::read_to_string(top.join(TOP_FILE))?;
    let warning = warning
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("> "));
    let warning = warning.filter(|line| line.contains(MARK));
    let warning = warning.context("the folder has no warning")?;
    let line = format!("{} {warning}\n", comment(path)?);
    // So that messages of the compiler have the same line numbers as without the warning.
    let number = if is_c(path) { "#line 1\n" } else { "" };
    Ok(fs::write(path, line + number + text)?)
}

/// By how much `write` makes the line numbers in messages about a file larger.
pub fn added_lines(path: &Path) -> usize {
    usize::from(is_in_protected_folder(path) && !is_c(path))
}

fn is_c(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "c")
}

pub(crate) fn is_in_protected_folder(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == FOLDER)
}

/// Whether a path leads into a protected folder, also through links or from
/// inside the folder, or an existing file has the name of an unseen ISA in its
/// own name. Arguments that are no files, such as mistyped ISAs, are not
/// protected: errors only repeat what was typed.
fn is_protected_file(path: &Path) -> bool {
    if is_in_protected_folder(path) {
        return true;
    }
    let Ok(resolved) = path.canonicalize() else {
        // A missing file in a folder that a link names.
        return path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .and_then(|parent| parent.canonicalize().ok())
            .is_some_and(|parent| is_in_protected_folder(&parent));
    };
    let has_marked_name = |path: &Path| {
        let file = path.file_name().unwrap_or_default();
        let file = file.to_string_lossy().to_lowercase();
        let targets = registry().iter();
        targets
            .flat_map(|target| [target.name, target.warning_name])
            .chain(WARNING_NAMES.iter().copied())
            .any(|name| file.contains(&name.to_lowercase()))
    };
    is_in_protected_folder(&resolved) || has_marked_name(path) || has_marked_name(&resolved)
}

const DETAILS: &str = "--show-unseen-details";
/// Holds the process ID of the command that started the quiet worker.
const WORKER: &str = "VB_UNSEEN_WORKER";
/// Every warning has these words, whatever the name.
const MARK: &str = "is our unseen test ISA";

pub fn warning(name: &str) -> String {
    format!(
        "**⚠ {name} {MARK}. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. The rules: \"The ISA that nobody used\" in docs/decisions.md of verified-backend."
    )
}

/// Enter before parsing options or constructing any specification. Match whole
/// arguments regardless of command syntax so future commands get the same guard.
pub fn run(
    targets: &'static [Target],
    action: impl FnOnce(&Scope<'_>, &[&str]) -> Result<()>,
) -> ExitCode {
    let targets = *REGISTRY.get_or_init(|| targets);
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let marked: Vec<_> = targets
        .iter()
        .filter(|target| arguments.iter().any(|arg| arg == target.name))
        .collect();
    if marked.is_empty()
        && arguments
            .iter()
            .any(|arg| is_protected_file(Path::new(arg)))
    {
        return status(false);
    }
    let details = arguments.iter().any(|arg| arg == DETAILS);

    if !marked.is_empty() && !prevent_core_dumps() {
        return status(false);
    }
    if !marked.is_empty() && !details {
        let Some(parent) = std::env::var_os(WORKER) else {
            return status(run_quietly(&arguments));
        };
        if !is_quiet_worker(&parent) {
            return status(false);
        }
    } else if details && !marked.is_empty() {
        // Either stream can be redirected on its own. Put the warning on both
        // before letting the command or a library write any detailed output.
        if explain(io::stdout().lock(), &marked).is_err()
            || explain(io::stderr().lock(), &marked).is_err()
        {
            return ExitCode::FAILURE;
        }
    }
    let arguments = arguments
        .iter()
        .filter(|arg| *arg != DETAILS)
        .map(|arg| {
            arg.to_str()
                .ok_or_else(|| anyhow::anyhow!("arguments must be UTF-8"))
        })
        .collect::<Result<Vec<_>>>();
    // A command may only resolve unseen specifications after the guard selects
    // them. Direct library callers and public target iteration get public ISAs.
    let scope = Scope { marked: &marked };
    match arguments.and_then(|args| action(&scope, &args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if marked.is_empty() && error.is::<Protected>() => status(false),
        Err(error) => {
            let _ = writeln!(io::stderr(), "Error: {error:?}");
            ExitCode::FAILURE
        }
    }
}

fn explain(mut output: impl Write, targets: &[&Target]) -> io::Result<()> {
    for target in targets {
        writeln!(output, "{}", warning(target.warning_name))?;
    }
    writeln!(
        output,
        "{DETAILS} displays restricted ISA details. Continue only if the warning permits you to read them."
    )?;
    output.flush()
}

fn status(passed: bool) -> ExitCode {
    let message = if passed { "passed" } else { "not passed" };
    if writeln!(io::stdout(), "{message}").is_ok() && passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Sets the limit for this process and those that it starts. A limit of 1 byte
/// also stops programs that collect core dumps, such as systemd-coredump. With 0,
/// Linux still starts them, and they log the crash with its command line. If the
/// limit is 0 already, it cannot be raised to 1.
pub fn prevent_core_dumps() -> bool {
    ["1", "0"].iter().any(|limit| {
        Command::new("prlimit")
            .arg(format!("--pid={}", std::process::id()))
            .arg(format!("--core={limit}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Use the process boundary for Rust and native diagnostics, even on abort.
/// setpriv makes Linux end the worker with this process, so that no long proof
/// goes on after Ctrl-C or a signal that only this process gets.
fn run_quietly(arguments: &[OsString]) -> bool {
    std::env::current_exe().is_ok_and(|executable| {
        Command::new("setpriv")
            .args(["--pdeathsig", "KILL", "--"])
            .arg(executable)
            .args(arguments)
            .env(WORKER, std::process::id().to_string())
            // The rules can come from a pipe.
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// The re-entry marker cannot by itself enable diagnostics. Check the actual
/// descriptors before letting the worker load a protected specification. If the
/// parent has ended already, nothing would end the worker.
#[cfg(unix)]
fn is_quiet_worker(parent: &OsStr) -> bool {
    use std::os::unix::{fs::MetadataExt, process::parent_id};

    let is_same = |stream: Metadata, null: &Metadata| {
        stream.dev() == null.dev() && stream.ino() == null.ino()
    };
    let Ok(null) = fs::metadata("/dev/null") else {
        return false;
    };
    *parent == *parent_id().to_string()
        && [metadata(io::stdout()), metadata(io::stderr())]
            .into_iter()
            .all(|stream| stream.is_ok_and(|stream| is_same(stream, &null)))
}

#[cfg(unix)]
fn metadata(stream: impl std::os::fd::AsFd) -> io::Result<Metadata> {
    File::from(stream.as_fd().try_clone_to_owned()?).metadata()
}

#[cfg(not(unix))]
fn is_quiet_worker(_: &OsStr) -> bool {
    false
}

/// Checks only the first line of each regular file. A missing folder is allowed
/// in a checkout without private materials. Symlinks and other entries fail.
pub fn files_without_warning(directory: &Path, names: &[&str]) -> Vec<PathBuf> {
    fn walk(directory: &Path, headers: &[String], failed: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if walk(&path, headers, failed).is_err() {
                        failed.push(path);
                    }
                }
                Ok(kind) if kind.is_file() && has_warning(&path, headers) => {}
                _ => failed.push(path),
            }
        }
        Ok(())
    }
    let headers: Vec<_> = names.iter().map(|name| warning(name)).collect();
    let mut failed = Vec::new();
    match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.is_dir() && walk(directory, &headers, &mut failed).is_ok() => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        _ => failed.push(directory.to_owned()),
    }
    failed.sort();
    failed
}

fn has_warning(path: &Path, headers: &[String]) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    // Read no bytes after the first line, even when the warning is missing.
    let max = headers.iter().map(String::len).max().unwrap_or(0) + 5;
    let mut line = Vec::new();
    for _ in 0..max {
        let mut byte = [0];
        match file.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => line.push(byte[0]),
            Err(_) => return false,
        }
    }
    let line = line.strip_suffix(b"\r").unwrap_or(&line);
    let line = [b"// ".as_slice(), b"# ", b"; ", b"> "]
        .iter()
        .find_map(|prefix| line.strip_prefix(*prefix))
        .unwrap_or(line);
    headers.iter().any(|header| header.as_bytes() == line)
}
