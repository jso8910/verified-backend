//! Runs LLVM's programs, with limits.
use std::{
    ffi::OsStr,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::LazyLock,
    time::{Duration, Instant},
};

use crate::{at, create, unseen};

/// How the error about a program that used up its time begins.
const TIME_IS_OVER: &str = "more than ";

/// The most data that a program may have, in bytes.
const MEMORY: u64 = 4 << 30;

/// Sets the limit for this process and those that it starts. A limit of 1 byte
/// also stops programs that collect core dumps, such as systemd-coredump. With 0,
/// Linux still starts them, and they log the crash with its command line. If the
/// limit is 0 already, it cannot be raised to 1.
pub fn prevent_core_dumps() -> bool {
    [1, 0].into_iter().any(limit_core_dumps)
}

/// The same with exactly this limit, for a caller for whom 0 is not enough.
pub fn limit_core_dumps(bytes: u64) -> bool {
    Command::new("prlimit")
        .arg(format!("--pid={}", std::process::id()))
        .arg(format!("--core={bytes}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Runs a program that must neither use up the computer's memory nor run
/// forever. If it does, this is an error that names the program and its
/// arguments, and so the file that it was working on.
///
/// The limit is for data and not for addresses, because QEMU reserves 4 GB of
/// addresses for a 32-bit program without using them.
pub fn run_limited<A: AsRef<OsStr>>(
    program: &Path,
    arguments: impl IntoIterator<Item = A>,
    seconds: u32,
) -> Result<Output, String> {
    output_of(limited(program, seconds).args(arguments), seconds)
}

/// The command for a program with the limits of [`run_limited`], for a caller that adds
/// more than arguments. [`output_of`] runs it.
pub fn limited(program: &Path, seconds: u32) -> Command {
    killed_after(program, seconds, 5)
}

/// Kills a program that goes on for `more` seconds after its time is over.
fn killed_after(program: &Path, seconds: u32, more: u32) -> Command {
    let mut command = Command::new("timeout");
    // Finding the names for LLVM's stack traces takes longer than all the rest.
    command.env("LLVM_DISABLE_SYMBOLIZATION", "1");
    command.args([
        &format!("--kill-after={more}"),
        &seconds.to_string(),
        "prlimit",
    ]);
    command.arg(format!("--data={MEMORY}")).arg(program);
    command
}

/// Runs a command from [`limited`] with this time limit.
pub fn output_of(command: &mut Command, seconds: u32) -> Result<Output, String> {
    // A limit for this process also holds for all that it starts.
    static NO_CORE_DUMPS: LazyLock<bool> = LazyLock::new(prevent_core_dumps);
    if !*NO_CORE_DUMPS {
        return Err("cannot switch off core dumps".into());
    }
    let start = Instant::now();
    let output = command.output().map_err(|error| error.to_string())?;
    // `timeout` ends with 124 if the time is over. If it has to kill the program, it kills
    // itself too, and then its status is the same as for a program that something else
    // killed. Only the time tells them apart. A program that something else kills after its
    // time is over has used up its time too.
    let was_killed = output.status.signal() == Some(9) || output.status.code() == Some(137);
    let is_late = start.elapsed() >= Duration::from_secs(seconds.into());
    match output.status.code() == Some(124) || was_killed && is_late {
        true => Err(format!("{TIME_IS_OVER}{seconds} seconds: {command:?}")),
        false => Ok(output),
    }
}

/// Whether the error of [`Tools::try_run`] is about its time limit, or about a program that
/// something else killed, such as the kernel without enough memory. Then it says nothing about
/// the input, and the same call can work the next time.
pub fn is_from_outside(error: &str) -> bool {
    error.starts_with(TIME_IS_OVER) || error.contains(" crashed, signal: 9 ")
}

#[test]
fn programs_have_limits() {
    let shell = |script, seconds| run_limited(Path::new("sh"), ["-c", script], seconds);
    let limits = shell("ulimit -d; ulimit -c", 10).unwrap();
    assert_eq!(limits.stdout, format!("{}\n0\n", MEMORY >> 10).as_bytes());
    let error = shell("sleep 9", 1).unwrap_err();
    assert!(error.starts_with("more than 1 seconds") && error.contains("sleep 9"));
    // A program that a signal ends has not used up its time.
    let killed = shell("kill -KILL $$", 10).unwrap();
    assert_eq!(killed.status.code(), None);
    // The same way as `Tools::with_processor_time` does it.
    let busy = ["--cpu=1", "sh", "-c", "while :; do :; done"];
    let stopped = run_limited(Path::new("prlimit"), busy, 60).unwrap();
    assert_eq!(stopped.status.code(), None);
}

/// It must be named as one that used up its time, like all others.
#[test]
fn a_program_that_ignores_the_end_of_its_time_is_killed() {
    let script = "trap '' TERM; while :; do sleep 1; done";
    let error = output_of(killed_after(Path::new("sh"), 1, 1).args(["-c", script]), 1).unwrap_err();
    assert!(error.starts_with("more than 1 seconds") && error.contains("trap"));
    // The same if something else kills it after its time is over.
    let script = "trap '' TERM; sleep 2; kill -9 $$";
    let error = output_of(killed_after(Path::new("sh"), 1, 5).args(["-c", script]), 1).unwrap_err();
    assert!(error.starts_with("more than 1 seconds"));
    // This one says itself that something was killed, long before its time is over.
    let early = output_of(
        killed_after(Path::new("sh"), 10, 1).args(["-c", "exit 137"]),
        10,
    )
    .unwrap();
    assert_eq!(early.status.code(), Some(137));
}

/// What a tool did.
pub struct Run {
    pub success: bool,
    pub output: String,
    pub errors: String,
}

impl Run {
    /// Panics if the tool failed or complained.
    pub fn succeeded(&self) {
        let clean = self.success && self.errors.is_empty();
        assert!(clean, "{}", self.errors);
    }

    /// Line numbers of the errors or warnings about the input `file`, with
    /// their messages. The first line that `Tools::write` got has number 1.
    pub fn complaints(&self, file: &Path) -> Vec<(usize, &str)> {
        let prefix = format!("{}:", file.display());
        let lines = self.errors.lines();
        lines
            .filter_map(|line| {
                let mut parts = line.strip_prefix(&prefix)?.splitn(3, ':');
                let number: usize = parts.next()?.parse().ok()?;
                let number = number.checked_sub(unseen::added_lines(file))?;
                Some((number, parts.nth(1)?.trim()))
            })
            .collect()
    }
}

/// LLVM's programs for one target, and a directory for the files of the caller.
#[derive(Clone)]
pub struct Tools {
    /// Where the programs are.
    pub bin: PathBuf,
    triple: String,
    /// For temporary files.
    directory: PathBuf,
    /// If it compiles the C programs, instead of the Clang in `bin`.
    other_clang: Option<OtherClang>,
    /// The ELF machine number that object files get, instead of the one from Clang.
    pub(crate) machine_number: Option<u16>,
    /// What limits a program further, before its path.
    limits: Vec<String>,
}

#[derive(Clone)]
struct OtherClang {
    path: PathBuf,
    target: String,
}

impl Tools {
    /// Makes the directory if it does not exist. Its path must be text, because it becomes
    /// a part of arguments.
    pub fn new(bin: PathBuf, triple: String, directory: PathBuf) -> Result<Self, String> {
        if directory.to_str().is_none() {
            return Err(at(&directory, "the path is not UTF-8"));
        }
        create(&directory)?;
        Ok(Self {
            bin,
            triple,
            directory,
            other_clang: None,
            machine_number: None,
            limits: vec![],
        })
    }

    /// The same tools, but with another Clang and a directory of its own.
    pub fn with_clang(&self, path: &Path, target: &str, directory: &str) -> Result<Self, String> {
        Ok(Self {
            other_clang: Some(OtherClang {
                path: path.to_owned(),
                target: target.to_owned(),
            }),
            ..self.in_directory(self.directory.join(directory))?
        })
    }

    /// The same tools, but with another directory, as for [`Self::new`].
    pub fn in_directory(&self, directory: PathBuf) -> Result<Self, String> {
        let new = Self::new(self.bin.clone(), self.triple.clone(), directory)?;
        Ok(Self {
            directory: new.directory,
            ..self.clone()
        })
    }

    /// The same tools, but the object files of C programs get this ELF machine number. The linker
    /// of our LLVM knows an ISA only by the number of our target.
    pub fn with_machine_number(self, number: u16) -> Self {
        Self {
            machine_number: Some(number),
            ..self
        }
    }

    /// The same tools, which get only so many seconds of processor time. Unlike the
    /// time on the clock, this does not depend on what else the computer does.
    pub fn with_processor_time(&self, seconds: u32) -> Self {
        Self {
            limits: vec!["prlimit".to_owned(), format!("--cpu={seconds}")],
            ..self.clone()
        }
    }

    /// The target as LLVM's programs call it.
    pub fn triple(&self) -> &str {
        &self.triple
    }

    /// The path of a temporary file.
    pub fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// The path of one of LLVM's programs.
    pub fn program(&self, name: &str) -> PathBuf {
        self.bin.join(name)
    }

    /// Writes a temporary file, and returns its path. In a folder for an unseen ISA, it
    /// starts with the warning.
    pub fn write(&self, name: &str, contents: &str) -> Result<PathBuf, String> {
        let path = self.path(name);
        unseen::write(&path, contents)?;
        Ok(path)
    }

    /// Returns an error if the tool crashes, exceeds a limit or prints something that is
    /// not UTF-8.
    pub fn try_run(&self, tool: &str, arguments: &[&str], files: &[&Path]) -> Result<Run, String> {
        self.try_run_at(&self.program(tool), arguments, files)
    }

    fn try_run_at(&self, tool: &Path, arguments: &[&str], files: &[&Path]) -> Result<Run, String> {
        let mut command: Vec<_> = self.limits.iter().map(OsStr::new).collect();
        command.push(tool.as_os_str());
        command.extend(arguments.iter().map(OsStr::new));
        command.extend(files.iter().map(|file| file.as_os_str()));
        let output = run_limited(Path::new(command[0]), &command[1..], 120)?;
        let text = |bytes| {
            let text = String::from_utf8(bytes);
            text.map_err(|error| format!("{} {files:?}: {error}", tool.display()))
        };
        let run = Run {
            success: output.status.success(),
            output: text(output.stdout)?,
            errors: text(output.stderr)?,
        };
        // LLVM can print an error and crash later. Only its verifier ends with a
        // signal on purpose.
        let is_verifier = run.errors.contains("*** Bad machine code");
        let crashed = output.status.code().is_none() && !is_verifier;
        match crashed {
            true => Err(format!(
                "{} {files:?} crashed, {}: {}",
                tool.display(),
                output.status,
                run.errors
            )),
            false => Ok(run),
        }
    }

    /// Returns an error if Clang crashes.
    pub fn try_clang(&self, arguments: &[&str], file: &Path) -> Result<Run, String> {
        let (clang, target) = match &self.other_clang {
            Some(clang) => (clang.path.clone(), &clang.target),
            None => (self.program("clang"), &self.triple),
        };
        let target = format!("--target={target}");
        let arguments = [&[target.as_str()], arguments].concat();
        self.try_run_at(&clang, &arguments, &[file])
    }

    /// Returns an error if llc crashes.
    pub fn try_llc(&self, arguments: &[&str], file: &Path) -> Result<Run, String> {
        let triple = format!("-mtriple={}", self.triple);
        let arguments = [&[triple.as_str()], arguments].concat();
        self.try_run("llc", &arguments, &[file])
    }
}
