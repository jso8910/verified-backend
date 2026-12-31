//! What the tool `compile` does: it compiles a sample program with the rules of the run,
//! and runs it in the simulator.
//!
//! - The compiler is one for trials, see [`emit::trial`]. It loads the rules from a small
//!   library, so LLVM is built again only if a rule needs a new pseudo-instruction.
//! - Such a build is a program of its own in the background. It holds a lock until it ends,
//!   so there is never a second one for the same run, also after this program was killed.
//! - Everything else happens one call at a time.
//!
//! The files are in a folder beside the log. No tool shows them, and an error for an agent
//! never has a path or a message that nobody has looked at: see [`Failed`].
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use emit::trial::{self, Outcome, Target};
use model::TargetModel;
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use programs::{
    ElfFile, Output, Tools, check, compile_file, functions, host_output, in_parallel,
    library_files, link, load, options_of, outside, prevent_core_dumps, programs, stem, unseen,
};
use rules::RuleSet;
use sim::{Options, Reason, Simulator};

use crate::{
    log::CompilerNote,
    tools::{Answer, Building, CompileArguments, Compiled, FunctionAssembly, Level},
};

/// A program that runs longer is stopped.
const MOST_INSTRUCTIONS: u64 = 20_000_000;
/// How long a call with `wait` waits for a build.
const WAIT: Duration = Duration::from_secs(120);
/// Between two looks at a build.
const PAUSE: Duration = Duration::from_millis(200);
/// How long the assembly in an answer can be.
const MOST_CHARACTERS: usize = 100_000;
/// How many errors of the compiler an answer shows.
const MOST_ERRORS: usize = 20;
/// How long to wait for the last programs of a build that was stopped.
const END: Duration = Duration::from_secs(10);
/// The time for a build. `build-llvm.sh` counts from when it has got its place and the lock
/// of all builds. It is a guess.
const BUILD_LIMIT: &str = "2h";

/// How a run gets its compiler.
#[derive(Clone)]
pub struct Compiler {
    /// Of the ELF files for this target.
    pub machine_number: u16,
    /// LLVM's source, which has compiler-rt.
    pub source: PathBuf,
    /// The folder that `command` makes. It is deleted when the run has ended for good.
    pub build: PathBuf,
    /// Builds LLVM with the targets in this folder.
    pub command: Arc<dyn Fn(&Path) -> Command + Send + Sync>,
    /// What a program prints on this computer, compiled without our rules.
    pub expected: Arc<Expected>,
}

/// Gives the output, or why there is none.
type Expected = dyn Fn(&Tools, &Path) -> Result<Vec<u8>, String> + Send + Sync;

impl Compiler {
    /// The usual one for the run with this name in `folder`: a build of its own beside all
    /// others.
    pub fn of_run(folder: &Path, name: &str, machine_number: u16) -> Result<Self, String> {
        let root = outside("VB_ROOT", "llvm-verified-backend")?;
        Self::with_source(root, folder, name, machine_number)
    }

    /// `root` has LLVM's source and its builds. The files of a run about an unseen ISA are in
    /// a protected folder, so its build gets one too.
    pub fn with_source(
        root: PathBuf,
        folder: &Path,
        name: &str,
        machine_number: u16,
    ) -> Result<Self, String> {
        let builds = root.join("build");
        let mut name = format!("run-{name}");
        let mut temporary = None;
        if unseen::is_in_protected_folder(folder) {
            unseen::protect(&builds.join(unseen::FOLDER), folder)?;
            name = format!("{}/{name}", unseen::FOLDER);
            let folder = builds.join(unseen::FOLDER).join("tmp");
            fs::create_dir_all(&folder).map_err(|error| at(&folder, error))?;
            temporary = Some(folder);
        }
        let build = builds.join(&name);
        let scripts = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts"));
        let command = move |targets: &Path| {
            let mut command = Command::new(scripts.join("heavy.sh"));
            // As in `scripts/e2e.sh`: programs put files of their own there, and nothing about
            // this ISA may be stored in the cache, which is outside of the folder.
            if let Some(folder) = &temporary {
                command
                    .env("TMPDIR", folder)
                    .env("CCACHE_TEMPDIR", folder)
                    .env("CCACHE_READONLY", "1");
            }
            command
                .env("VB_BUILD_LIMIT", BUILD_LIMIT)
                .arg(scripts.join("build-llvm.sh"))
                .arg("--targets")
                .arg(targets)
                .args([&name, "clang", "lld"]);
            command
        };
        Ok(Self {
            machine_number,
            source: root,
            build,
            command: Arc::new(command),
            expected: Arc::new(|tools, file| {
                host_output(tools, stem(file), &[file.to_owned()], &[])
            }),
        })
    }
}

/// Why there is no result.
#[derive(Debug)]
pub enum Failed {
    /// What the agent hears. It has no path.
    Agent(String),
    /// A mistake of the tool or a problem of this computer. Only the log says what, because
    /// the text can have paths.
    Tool(String),
    /// LLVM could not be built. Only the log says why, too.
    Build(String),
    /// The same for the last build, but other rules have started another one.
    BuildAgain(String),
    /// The compiled program did something else than it should, although all rules are
    /// proved. The run stops.
    WrongResult {
        program: String,
        level: Level,
        /// Also only for the log.
        why: String,
    },
}

/// Everything without a kind of its own is no mistake of the agent.
impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self::Tool(why)
    }
}

/// The compiler of a run.
pub struct Trials<'m> {
    model: &'m TargetModel<'m>,
    compiler: Compiler,
    folder: PathBuf,
    simulator: OnceLock<Result<Simulator<'m>, String>>,
    work: Mutex<Work>,
    /// Whether the call that has `work` compiles something, which can take minutes.
    is_busy: AtomicBool,
}

/// While this exists, other calls do not wait for `work`.
struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn new(is_busy: &'a AtomicBool) -> Self {
        is_busy.store(true, Ordering::Relaxed);
        Self(is_busy)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// The lock of all builds of a run. If no build has taken it, it ends here, although a
/// process that another thread is starting can still have the file open.
struct Lock(Option<File>);

impl Lock {
    /// None if somebody has it.
    fn take(path: &Path) -> Result<Option<Self>, String> {
        if !path.exists() {
            unseen::write(path, "")?;
        }
        let mut options = OpenOptions::new();
        let file = options.read(true).append(true).create(true).open(path);
        let file = file.map_err(|error| at(path, error))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(Some(file)))),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(at(path, error)),
        }
    }

    /// For the build, which then keeps it until its last process has ended.
    fn give(mut self) -> Stdio {
        self.0.take().map_or_else(Stdio::null, Stdio::from)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            // If this fails, it ends as soon as nobody has the file open any more.
            let _ = file.unlock();
        }
    }
}

#[derive(Default)]
struct Work {
    build: Option<Child>,
    /// The rules for which the last build began, by their version, and why it failed.
    tried: Option<(u64, Option<String>)>,
    /// Why the last build failed, until the log and an agent hear about it.
    unreported: Option<String>,
    made: Option<Made>,
    /// What programs print on this computer.
    expected: BTreeMap<PathBuf, Vec<u8>>,
}

/// What all programs need with the same rules.
struct Made {
    /// Of the rules.
    version: u64,
    /// The options that load the rules.
    options: [String; 2],
    /// The functions that programs can call.
    objects: Vec<PathBuf>,
    /// Those that do not compile, with the errors.
    failed: Vec<(String, String)>,
}

impl Work {
    fn stop_build(&mut self) {
        if let Some(mut build) = self.build.take()
            && let Ok(None) = build.try_wait()
            && let Ok(id) = i32::try_from(build.id())
        {
            // It has a group of its own, and nobody has waited for it yet, so this is no other.
            let _ = killpg(Pid::from_raw(id), Signal::SIGTERM);
            let _ = build.wait();
        }
    }
}

impl Drop for Work {
    /// A build without its run would only use up the computer. The next start goes on with it.
    fn drop(&mut self) {
        self.stop_build();
    }
}

impl<'m> Trials<'m> {
    /// `folder` belongs only to this.
    pub fn new(model: &'m TargetModel<'m>, folder: PathBuf, compiler: Compiler) -> Self {
        Self {
            model,
            compiler,
            folder,
            simulator: OnceLock::new(),
            work: Mutex::default(),
            is_busy: AtomicBool::new(false),
        }
    }

    /// `rules` are all rules of the run, and `version` changes with them. `notes` gets what
    /// the log should say, also if this fails.
    pub fn compile(
        &self,
        rules: &RuleSet,
        version: u64,
        arguments: &CompileArguments,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<Answer, Failed> {
        let file = find(&arguments.program)?;
        let wait = if arguments.wait { WAIT } else { Duration::ZERO };
        let start = Instant::now();
        loop {
            let building = match self.work_unless_busy() {
                Some(mut work) => {
                    if self.is_ready(&mut work, rules, version, notes)? {
                        let _busy = Busy::new(&self.is_busy);
                        let answer = self.program(&mut work, &file, arguments);
                        if let Ok(Answer::Compiled(compiled)) = &answer
                            && compiled.stopped.is_some()
                        {
                            let program = run_of(&compiled.program, compiled.level);
                            notes.push(CompilerNote::Stopped(program));
                        }
                        return answer;
                    }
                    Building::new()
                }
                None => Building::busy(),
            };
            if start.elapsed() >= wait {
                return Ok(Answer::Building(building));
            }
            thread::sleep(PAUSE);
        }
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        // After a crash, only a result can be missing.
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None if another call compiles something. Everything else takes only a moment.
    fn work_unless_busy(&self) -> Option<MutexGuard<'_, Work>> {
        loop {
            match self.work.try_lock() {
                Ok(work) => return Some(work),
                Err(TryLockError::Poisoned(error)) => return Some(error.into_inner()),
                Err(TryLockError::WouldBlock) if self.is_busy.load(Ordering::Relaxed) => {
                    return None;
                }
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    /// Starts a build if these rules need one, so that agents seldom wait for it.
    pub fn prepare(
        &self,
        rules: &RuleSet,
        version: u64,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<(), Failed> {
        let is_ready = self.is_ready(&mut self.work(), rules, version, notes);
        is_ready.map(|_| ())
    }

    /// Deletes the build of LLVM, after the run has ended for good. The generated files and
    /// the rules stay. Also returns why the last build failed, if nobody has heard it yet.
    pub fn remove_build(&self) -> (Option<String>, Result<(), String>) {
        let mut work = self.work();
        let ended = self.end_build(&mut work);
        work.stop_build();
        work.made = None;
        let failed = work.unreported.take();
        (failed, ended.and_then(|_| self.remove_files()))
    }

    fn remove_files(&self) -> Result<(), String> {
        // Without a target, no build of this run has ever begun.
        if !self.targets().exists() {
            return Ok(());
        }
        let build = &self.compiler.build;
        let start = Instant::now();
        let _lock = loop {
            match self.lock()? {
                Some(lock) => break lock,
                None if start.elapsed() < END => thread::sleep(PAUSE),
                None => return Err(format!("{} is still being built", build.display())),
            }
        };
        remove(&self.complete())?;
        match fs::remove_dir_all(build) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(build, error)),
            _ => Ok(()),
        }
    }

    /// Exists after a build that has ended well, until the next one begins.
    fn complete(&self) -> PathBuf {
        self.folder.join("complete.txt")
    }

    fn targets(&self) -> PathBuf {
        self.folder.join("targets")
    }

    /// Looks whether the build has ended. Returns false while it goes on.
    fn end_build(&self, work: &mut Work) -> Result<bool, String> {
        let Some(build) = &mut work.build else {
            return Ok(true);
        };
        let Some(status) = build.try_wait().map_err(|error| error.to_string())? else {
            return Ok(false);
        };
        work.build = None;
        if status.success() {
            unseen::write(&self.complete(), "")?;
            return Ok(true);
        }
        let log = fs::read(self.folder.join("build.log")).unwrap_or_default();
        let log = String::from_utf8_lossy(&log[log.len().saturating_sub(4000)..]);
        let why = format!("{status}: {log}");
        work.unreported = Some(why.clone());
        if let Some((_, reason)) = &mut work.tried {
            *reason = Some(why);
        }
        Ok(true)
    }

    /// Prepares everything that all programs need with these rules. If LLVM must be built
    /// for that, starts it, and returns false until it has ended.
    fn is_ready(
        &self,
        work: &mut Work,
        rules: &RuleSet,
        version: u64,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<bool, Failed> {
        if !self.end_build(work)? {
            return Ok(false);
        }
        if work
            .made
            .as_ref()
            .is_some_and(|made| made.version == version)
        {
            return Ok(true);
        }
        // Everything below changes files that a build uses, also one of an earlier start.
        let Some(lock) = self.lock()? else {
            return Ok(false);
        };
        let targets = self.targets();
        let directory = targets.join(&self.model.names.id);
        let target = Target::new(
            self.model,
            self.compiler.machine_number,
            rules,
            "",
            &directory,
        );
        let target = target.map_err(|error| {
            let error = without_paths(&error);
            Failed::Agent(format!(
                "the compiler cannot use the current rules: {error}"
            ))
        })?;
        let complete = self.complete();
        // The programs of a build that was stopped can be older than the target. And somebody
        // can delete a build, but not this file, which is beside the log.
        let commands = trial::commands_file(&self.compiler.build);
        let why = if complete.exists() && commands.exists() {
            let _busy = Busy::new(&self.is_busy);
            let library = self.folder.join("rules.so");
            // The old library disappears.
            work.made = None;
            match trial::build(&target, &directory, &self.compiler.build, &library)? {
                Outcome::Library(library) => {
                    if let Some(warning) = target.warning() {
                        notes.push(CompilerNote::UnneededClasses { version, warning });
                    }
                    work.made = Some(self.make(library.path(), version)?);
                    return Ok(true);
                }
                Outcome::BuildAgain(why) => why,
            }
        } else {
            "there is no complete build".to_owned()
        };
        if let Some((tried, reason)) = &work.tried
            && *tried == version
        {
            let reason = reason.as_ref().unwrap_or(&why).clone();
            work.unreported = None;
            return Err(Failed::Build(reason));
        }
        remove(&complete)?;
        emit::write(&directory, &target.files).map_err(|error| at(&directory, error))?;
        work.build = Some(self.start_build(&targets, lock)?);
        work.tried = Some((version, None));
        match work.unreported.take() {
            Some(why) => Err(Failed::BuildAgain(why)),
            None => Ok(false),
        }
    }

    /// None if a build of this run goes on, whoever started it.
    fn lock(&self) -> Result<Option<Lock>, String> {
        fs::create_dir_all(&self.folder).map_err(|error| at(&self.folder, error))?;
        Lock::take(&self.folder.join("lock.txt"))
    }

    /// The build has the lock as its input, so it keeps it until all of its programs have
    /// ended, also if this program is killed.
    fn start_build(&self, targets: &Path, lock: Lock) -> Result<Child, String> {
        let path = self.folder.join("build.log");
        unseen::write(&path, "")?;
        let log = OpenOptions::new().append(true).open(&path);
        let log = log.map_err(|error| at(&path, error))?;
        // They have the whole memory of a program. The limit also holds for the build.
        if !prevent_core_dumps() {
            return Err("cannot switch off core dumps".into());
        }
        let errors = log.try_clone().map_err(|error| at(&path, error))?;
        let mut command = (self.compiler.command)(targets);
        command
            .stdin(lock.give())
            .stdout(log)
            .stderr(Stdio::from(errors));
        let child = command.process_group(0).spawn();
        child.map_err(|error| format!("cannot start {command:?}: {error}"))
    }

    fn tools(&self) -> Result<Tools, String> {
        let triple = self.model.names.triple.clone();
        Tools::new(
            self.compiler.build.join("bin"),
            triple,
            self.folder.join("files"),
        )
    }

    /// Compiles the functions that programs can call, always at -O2, as our tests do.
    fn make(&self, library: &Path, version: u64) -> Result<Made, String> {
        let tools = self.tools()?;
        let rules = format!("-{}-rules={}", tools.triple(), library.display());
        let options = ["-mllvm".to_owned(), rules];
        let files = library_files(&self.compiler.source)?;
        let compiled = in_parallel(&files, |file| {
            let options = [&options[0], &options[1], "-O2"];
            compile_file(&tools, "library-", file, Output::Object, &options)
        });
        let mut made = Made {
            version,
            options: options.clone(),
            objects: vec![],
            failed: vec![],
        };
        for (file, compiled) in files.iter().zip(compiled) {
            match compiled {
                Ok((object, _)) => made.objects.push(object),
                Err(errors) => made.failed.push((stem(file).to_owned(), errors)),
            }
        }
        Ok(made)
    }

    fn program(
        &self,
        work: &mut Work,
        file: &Path,
        arguments: &CompileArguments,
    ) -> Result<Answer, Failed> {
        let Work { made, expected, .. } = work;
        let made = made.as_ref().ok_or_else(|| "nothing is made".to_owned())?;
        let tools = self.tools()?;
        let level = arguments.level;
        let used = tools.path("used-rules");
        remove(&used)?;
        let note = format!("-{}-test-used-rules={}", tools.triple(), used.display());
        let compile = |output| {
            let [first, second] = &made.options;
            let options = [first, second, "-mllvm", &note, level.option()];
            let options = [&options, options_of(file)].concat();
            let compiled = compile_file(&tools, "", file, output, &options);
            compiled.map_err(|errors| not_compiled(stem(file), &errors))
        };
        let (assembly, _) = compile(Output::Assembly)?;
        let assembly = fs::read_to_string(&assembly).map_err(|error| at(&assembly, error))?;
        let functions = functions(&assembly);
        let names: Vec<_> = functions
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        if let Some(wanted) = &arguments.function {
            let found = functions.into_iter().find(|(name, _)| name == wanted);
            let (name, lines) = found.ok_or_else(|| {
                let names = names.join(", ");
                Failed::Agent(format!(
                    "the compiled program has no such function. Small functions can become a \
                     part of others. It has: {names}"
                ))
            })?;
            let (assembly, lines_left_out) = shorten(&lines, MOST_CHARACTERS);
            return Ok(Answer::Function(FunctionAssembly {
                function: name.to_owned(),
                assembly,
                lines_left_out,
            }));
        }
        let (object, _) = compile(Output::Object)?;
        let program = link(&tools, stem(file), &[object], &made.objects, &[]);
        let program = program.map_err(|errors| not_linked(&errors, &made.failed))?;
        let size = ElfFile::read(&program)?.text.len();
        let instructions = self.run(&tools, file, level, &program, expected)?;
        let used = match fs::read_to_string(&used) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(at(&used, error).into()),
        };
        let rules: BTreeSet<_> = used.lines().map(str::to_owned).collect();
        Ok(Answer::Compiled(Compiled {
            program: stem(file).to_owned(),
            level,
            size,
            instructions,
            stopped: instructions
                .is_none()
                .then(|| format!("the program was stopped after {MOST_INSTRUCTIONS} instructions")),
            rules: rules.into_iter().collect(),
            functions: names,
        }))
    }

    /// How many instructions a program runs, or None if it runs too long. Compares what it
    /// prints with the output on this computer.
    fn run(
        &self,
        tools: &Tools,
        file: &Path,
        level: Level,
        program: &Path,
        expected: &mut BTreeMap<PathBuf, Vec<u8>>,
    ) -> Result<Option<u64>, Failed> {
        let wrong = |why| Failed::WrongResult {
            program: stem(file).to_owned(),
            level,
            why,
        };
        let simulator = self.simulator.get_or_init(|| {
            let simulator = Simulator::new(self.model.machine, self.model.abi)?;
            Ok(simulator.with_syntax(&self.model.syntax))
        });
        let program = load(simulator.as_ref().map_err(Clone::clone)?, program)?;
        let exit = match program.run_with(Options::steps(MOST_INSTRUCTIONS)) {
            Ok(exit) => exit,
            Err(failure) if failure.reason == Reason::StepLimit => return Ok(None),
            Err(failure) => return Err(wrong(failure.to_string())),
        };
        if !expected.contains_key(file) {
            let output = (self.compiler.expected)(tools, file)?;
            expected.insert(file.to_owned(), output);
        }
        let expected = Ok(expected[file].clone());
        check(&exit, Some(&expected)).map_err(wrong)?;
        Ok(Some(exit.steps))
    }
}

/// How the log names a program with its options.
pub fn run_of(program: &str, level: Level) -> String {
    format!("{program} at {}", level.option())
}

/// The sample program with this name. Any other name gets the same answer, before anything
/// makes a path of it.
fn find(name: &str) -> Result<PathBuf, Failed> {
    let files = programs()?;
    let names: Vec<_> = files.iter().map(|file| stem(file)).collect();
    match names.iter().position(|known| *known == name) {
        Some(index) => Ok(files[index].clone()),
        None => Err(Failed::Agent(format!(
            "there is no sample program with this name. The programs are: {}",
            names.join(", ")
        ))),
    }
}

/// If the compiler says clearly that it cannot translate something, the agent sees where.
/// So it is while required entries are open. Everything else, such as a crash, is a mistake of
/// the tool.
fn not_compiled(program: &str, errors: &str) -> Failed {
    match unsupported(errors) {
        Some(errors) => Failed::Agent(format!(
            "`{program}` does not compile with the current rules: {errors}"
        )),
        None => Failed::Tool(errors.to_owned()),
    }
}

/// `failed` are the functions of the library that do not compile, with the errors.
fn not_linked(errors: &str, failed: &[(String, String)]) -> Failed {
    let reasons = failed.iter().map(|(name, errors)| {
        let errors = unsupported(errors)?;
        Some(format!("{name}: {errors}"))
    });
    match reasons.collect::<Option<Vec<_>>>() {
        Some(reasons) if !reasons.is_empty() => Failed::Agent(format!(
            "the program needs functions of the C library that do not compile with the current \
             rules: {}",
            shown(&reasons)
        )),
        _ => {
            let failed = failed
                .iter()
                .map(|(name, errors)| format!("\n{name}: {errors}"));
            Failed::Tool(format!("{errors}{}", failed.collect::<String>()))
        }
    }
}

/// The errors of the compiler about what it does not support, without paths. None if it
/// crashed or reports anything else.
fn unsupported(errors: &str) -> Option<String> {
    let lines = errors.lines().filter_map(|line| line.split_once("error: "));
    let lines: BTreeSet<_> = lines.map(|(_, error)| without_paths(error)).collect();
    let is_clear = |line: &String| line.contains("is not supported");
    let is_crash = errors.contains(" crashed, ");
    let lines: Vec<_> = lines.into_iter().collect();
    (!is_crash && !lines.is_empty() && lines.iter().all(is_clear)).then(|| shown(&lines))
}

/// The first errors, and how many more there are.
fn shown(errors: &[String]) -> String {
    let first = &errors[..errors.len().min(MOST_ERRORS)];
    let more = match errors.len() - first.len() {
        0 => String::new(),
        more => format!("\nand {more} more"),
    };
    first.join("\n") + more.as_str()
}

/// Replaces everything that looks like the path of a file on this computer. Divisions and
/// words such as "and/or" stay.
fn without_paths(text: &str) -> String {
    let ends = |c: char| c.is_whitespace() || "'\"`:;,()<>".contains(c);
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('/') {
        let (before, path) = rest.split_at(start);
        result.push_str(before);
        let length = path.find(ends).unwrap_or(path.len());
        let (path, after) = path.split_at(length);
        let is_inside = before.ends_with(|c: char| c.is_ascii_alphanumeric());
        let is_path = path.len() > 1 && !is_inside || path[1..].contains('/');
        result.push_str(if is_path { "(a file)" } else { path });
        rest = after;
    }
    result + rest
}

/// As many whole lines as fit, and how many are left out.
fn shorten(lines: &[&str], most: usize) -> (String, usize) {
    let mut left = most;
    let fits = |line: &&&str| {
        let length = line.chars().count() + 1;
        let fits = length <= left;
        left -= length.min(left);
        fits
    };
    let shown: Vec<_> = lines.iter().take_while(fits).copied().collect();
    (shown.join("\n"), lines.len() - shown.len())
}

/// Removes a file, if it is there.
fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(path, error)),
        _ => Ok(()),
    }
}

fn at(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    use super::*;
    use crate::common::folder;

    fn agent(failed: Failed) -> String {
        match failed {
            Failed::Agent(text) => text,
            other => panic!("{other:?}"),
        }
    }

    fn environment(command: &Command, name: &str) -> Option<String> {
        let (_, value) = command.get_envs().find(|(key, _)| *key == name)?;
        Some(value?.to_str().unwrap().into())
    }

    #[test]
    fn a_build_has_a_limit_and_a_protected_one_leaves_nothing_outside() {
        let root = folder("builds");
        let of = |runs: &Path| {
            Compiler::with_source(root.clone(), runs, "test", 1)
                .map(|compiler| (compiler.command)(Path::new("targets")))
        };
        let usual = of(&root.join("runs")).unwrap();
        assert_eq!(environment(&usual, "VB_BUILD_LIMIT").unwrap(), "2h");
        assert_eq!(environment(&usual, "TMPDIR"), None);

        let protected = root.join("runs").join(unseen::FOLDER);
        fs::create_dir_all(&protected).unwrap();
        fs::write(
            protected.join("README.md"),
            format!("> This {}.\n", unseen::MARK),
        )
        .unwrap();
        let protected = of(&protected).unwrap();
        assert_eq!(environment(&protected, "VB_BUILD_LIMIT").unwrap(), "2h");
        assert_eq!(environment(&protected, "CCACHE_READONLY").unwrap(), "1");
        for name in ["TMPDIR", "CCACHE_TEMPDIR"] {
            let folder = environment(&protected, name).unwrap();
            assert!(unseen::is_in_protected_folder(Path::new(&folder)));
            assert!(Path::new(&folder).is_dir());
        }
    }

    /// The real script, with one that waits in place of the first step after the lock.
    #[test]
    fn waiting_for_other_builds_does_not_count_for_the_limit() {
        let root = folder("limit");
        let scripts = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts"));
        fs::create_dir_all(root.join("build")).unwrap();
        fs::copy(scripts.join("build-llvm.sh"), root.join("build-llvm.sh")).unwrap();
        let step = "#!/bin/sh\ntouch \"$VB_ROOT/started\"\nsleep 60\n";
        fs::write(root.join("patch-llvm.sh"), step).unwrap();
        fs::set_permissions(root.join("patch-llvm.sh"), Permissions::from_mode(0o700)).unwrap();
        let lock = File::create(root.join("build/lock")).unwrap();
        lock.lock().unwrap();
        let mut build = Command::new("sh")
            .arg(root.join("build-llvm.sh"))
            .arg("test")
            .env("VB_ROOT", &root)
            .env("VB_HEAVY", "1")
            .env("VB_BUILD_LIMIT", "1")
            .process_group(0)
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_secs(2));
        assert!(build.try_wait().unwrap().is_none());
        assert!(!root.join("started").exists());
        lock.unlock().unwrap();
        // `timeout` says that the time is over.
        assert_eq!(build.wait().unwrap().code(), Some(124));
        assert!(root.join("started").exists());
    }

    /// A second handle has the same lock, as in a process that another thread starts.
    #[test]
    fn the_lock_ends_unless_a_build_has_it() {
        let root = folder("lock");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("lock.txt");
        let take = || Lock::take(&path).unwrap();
        let lock = take().unwrap();
        let _of_a_process = lock.0.as_ref().unwrap().try_clone().unwrap();
        assert!(take().is_none());
        drop(lock);
        let lock = take().unwrap();
        let _of_a_build = lock.0.as_ref().unwrap().try_clone().unwrap();
        drop(lock.give());
        assert!(take().is_none());
    }

    #[test]
    fn only_sample_programs_have_a_name() {
        assert!(find("crc32").unwrap().ends_with("tests/c/crc32.c"));
        let answer = |name| agent(find(name).unwrap_err());
        let expected = answer("nothing");
        assert!(expected.contains("crc32, ") && !expected.contains('/'));
        // The first two are in Embench and TACLeBench, the third is the runtime.
        let names = [
            "picojpeg",
            "statemate",
            "runtime",
            "",
            "crc32.c",
            "../c/crc32",
            "./crc32",
            "CRC32",
            "crc32\0",
            "qemu",
            "/etc/passwd",
        ];
        for name in names {
            assert_eq!(answer(name), expected, "{name}");
        }
    }

    #[test]
    fn answers_have_no_paths() {
        for (text, expected) in [
            ("/home/me/a.c:3:1: error", "(a file):3:1: error"),
            ("in '/home/me/a b'", "in '(a file) b'"),
            ("-I/home/me -L=/x/y", "-I(a file) -L=(a file)"),
            ("../me/a.c", "..(a file)"),
            ("a / b and/or 7/2", "a / b and/or 7/2"),
        ] {
            assert_eq!(without_paths(text), expected);
        }
    }

    #[test]
    fn only_clear_errors_are_for_agents() {
        let clear = "/home/me/a.c:7:1: error: in function 'f': this operation is not supported: \
                     G_ADD\n1 error generated.\n";
        let text = agent(not_compiled("a", clear));
        assert!(text.ends_with("rules: in function 'f': this operation is not supported: G_ADD"));
        let internal = "error: internal error in /home/me\n";
        for errors in ["", internal, &format!("{clear}{internal}")] {
            let failed = not_compiled("a", errors);
            assert!(matches!(failed, Failed::Tool(_)), "{failed:?}");
        }
        let crash = format!("/bin/clang [] crashed, signal 6: {clear}");
        assert!(matches!(not_compiled("a", &crash), Failed::Tool(_)));

        let undefined = "ld.lld: error: undefined symbol: g\n>>> referenced by /home/me/a.o";
        assert!(matches!(not_linked(undefined, &[]), Failed::Tool(_)));
        let failed = ("g".to_owned(), clear.to_owned());
        let text = agent(not_linked(undefined, std::slice::from_ref(&failed)));
        assert!(
            text.contains("g: in function 'f'") && !text.contains('/'),
            "{text}"
        );
        let crashed = [failed, ("h".to_owned(), crash)];
        assert!(matches!(not_linked(undefined, &crashed), Failed::Tool(_)));
    }

    #[test]
    fn long_assembly_ends_after_a_whole_line() {
        let lines = ["f:", "\tadd", "\tret"];
        assert_eq!(shorten(&lines, 100), ("f:\n\tadd\n\tret".into(), 0));
        assert_eq!(shorten(&lines, 8), ("f:\n\tadd".into(), 1));
        assert_eq!(shorten(&lines, 7), ("f:".into(), 2));
        // Nothing after a line that is left out.
        assert_eq!(shorten(&["f:", "a long line", "b"], 6), ("f:".into(), 2));
    }
}
