//! Output and file-header checks for unseen targets.
use std::{
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};

use anyhow::{Result, bail};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;

/// The one registry for unseen targets. Add the specification here when it is
/// ready. The test binary supplies its own registry.
pub const TARGETS: &[Target] = &[];

pub struct Target {
    pub name: &'static str,
    pub warning_name: &'static str,
    pub specification: fn() -> (Machine, Abi),
}

pub struct Scope<'a> {
    targets: &'a [Target],
    marked: &'a [&'a Target],
}

impl Scope<'_> {
    pub fn with_model<T>(
        &self,
        isa: &str,
        limit: Duration,
        action: impl FnOnce(&TargetModel, u16) -> Result<T>,
    ) -> Result<T> {
        let Some(index) = self.targets.iter().position(|target| target.name == isa) else {
            return crate::with_model_within(isa, limit, action);
        };
        if !self.marked.iter().any(|target| target.name == isa) {
            bail!("not passed");
        }
        let (machine, abi) = (self.targets[index].specification)();
        crate::use_model(
            isa,
            crate::targets().len() + index,
            machine,
            abi,
            limit,
            action,
        )
    }

    pub fn require_public_arguments(&self) -> Result<()> {
        if !self.marked.is_empty() {
            bail!("not passed");
        }
        Ok(())
    }
}

/// Use this before opening files or running checks from a public test suite.
pub fn require_public(targets: &[Target], isa: &str) -> Result<()> {
    if is_unseen(targets, isa) || is_protected_path(Path::new(isa)) {
        bail!("not passed");
    }
    Ok(())
}

fn is_unseen(targets: &[Target], name: &str) -> bool {
    targets.iter().any(|target| target.name == name)
}

fn is_protected_path(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str() == "unseen-isa")
}

const DETAILS: &str = "--show-unseen-details";
const WORKER: &str = "VB_UNSEEN_WORKER";

pub fn warning(name: &str) -> String {
    format!(
        "**⚠ {name} is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. The rules: \"The ISA that nobody used\" in docs/decisions.md of verified-backend."
    )
}

/// Enter before parsing options or constructing any specification. Match whole
/// arguments regardless of command syntax so future commands get the same guard.
pub fn run(targets: &[Target], action: impl FnOnce(&Scope<'_>, &[&str]) -> Result<()>) -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let marked: Vec<_> = targets
        .iter()
        .filter(|target| arguments.iter().any(|arg| arg == target.name))
        .collect();
    if marked.is_empty()
        && arguments
            .iter()
            .any(|arg| is_protected_path(Path::new(arg)))
    {
        return status(false);
    }
    let details = arguments.iter().any(|arg| arg == DETAILS);

    if !marked.is_empty() && !details {
        if std::env::var_os(WORKER).is_none() {
            return status(run_quietly(&arguments));
        }
        if !output_is_discarded() {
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
    let scope = Scope {
        targets,
        marked: &marked,
    };
    match arguments.and_then(|args| action(&scope, &args)) {
        Ok(()) => ExitCode::SUCCESS,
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

/// Use the process boundary for Rust and native diagnostics, even on abort.
/// prlimit is also used by the LLVM tests to keep crashes from writing cores.
fn run_quietly(arguments: &[OsString]) -> bool {
    std::env::current_exe().is_ok_and(|executable| {
        Command::new("prlimit")
            .arg("--core=0")
            .arg("--")
            .arg(executable)
            .args(arguments)
            .env(WORKER, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

// The re-entry marker cannot by itself enable diagnostics. Check the actual
// descriptors before letting the worker load a protected specification.
#[cfg(unix)]
fn output_is_discarded() -> bool {
    use std::os::{fd::AsFd, unix::fs::MetadataExt};

    fn metadata(stream: impl AsFd) -> io::Result<Metadata> {
        File::from(stream.as_fd().try_clone_to_owned()?).metadata()
    }
    let Ok(null) = fs::metadata("/dev/null") else {
        return false;
    };
    [metadata(io::stdout()), metadata(io::stderr())]
        .into_iter()
        .all(|stream| {
            stream.is_ok_and(|stream| stream.dev() == null.dev() && stream.ino() == null.ino())
        })
}

#[cfg(not(unix))]
fn output_is_discarded() -> bool {
    false
}

/// Checks only the first line of each regular file. A missing folder is allowed
/// in a checkout without private materials. Symlinks and other entries fail.
pub fn files_without_warning(directory: &Path, targets: &[Target]) -> Vec<PathBuf> {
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
    let headers: Vec<_> = targets
        .iter()
        .map(|target| warning(target.warning_name))
        .collect();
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
    let line = [b"// ".as_slice(), b"# ", b"; "]
        .iter()
        .find_map(|prefix| line.strip_prefix(*prefix))
        .unwrap_or(line);
    headers.iter().any(|header| header.as_bytes() == line)
}
