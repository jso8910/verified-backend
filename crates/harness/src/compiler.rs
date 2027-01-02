//! What the tool `compile` does: it compiles a sample program with the rules of the run,
//! and runs it in the simulator.
//!
//! - The compiler is one for trials, see [`emit::trial`]. It loads the rules from a small
//!   library, so LLVM is built again only if a rule needs a new pseudo-instruction.
//! - Such a build is a program of its own in the background. It holds a lock until it ends,
//!   so there is never a second one for the same run, also after this program was killed.
//! - Everything else happens one call at a time, except that a measurement uses what was made
//!   for it beside all calls. Until it has ended, nothing of that is deleted, and LLVM is not
//!   built again.
//!
//! The files are in a folder beside the log. No tool shows them, and an error for an agent
//! never has a path or a message that nobody has looked at: see [`Failed`].
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io, mem,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use emit::trial::{self, Outcome, Target};
use isa_abi::Abi;
use model::TargetModel;
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use programs::{
    ElfFile, Output, Tools, check, compile_file, entries, functions, host_output, is_from_outside,
    link, load,
    measure::{self, Cost, OMIT_FRAME_POINTER},
    options_of, outside, prevent_core_dumps, programs, stem, unseen,
};
use rules::RuleSet;
use sim::{Options, Reason, Simulator};

use crate::{
    log::CompilerNote,
    texts::{answer, fill},
    tools::{Answer, Building, CompileArguments, Compiled, FunctionAssembly, Level},
};

/// A program that runs longer is stopped.
const MOST_INSTRUCTIONS: u64 = 20_000_000;
/// How long a call with `wait` waits at most.
pub const WAIT: Duration = Duration::from_secs(120);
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

    /// The ABI of the programs from this compiler, for the simulator. Their machine number is
    /// not that of the processor, because LLVM's own target may use that one.
    pub fn abi(&self, model: &TargetModel) -> Abi {
        let mut abi = model.abi.clone();
        abi.elf.machine = self.machine_number;
        abi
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

impl Failed {
    pub fn why(self) -> String {
        match self {
            Self::Agent(why)
            | Self::Tool(why)
            | Self::Build(why)
            | Self::BuildAgain(why)
            | Self::WrongResult { why, .. } => why,
        }
    }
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
    /// Whether there can be `combine` rules. Only then, the limit of combining steps is an
    /// error: otherwise only LLVM's own rules can reach it, and no agent can change that.
    has_combines: bool,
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

/// The rules that something was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Which {
    /// Those of the run, by their version.
    Accepted(u64),
    /// Those of this version, changed as the submission with this number wants it.
    Changed { version: u64, submission: u64 },
    /// Those of this version without the rules of one operation, which the tool tries by itself
    /// before the agents start. The number is the place of the operation in the list of that
    /// version. It is no submission, so none can ever get a compiler that was made for this.
    Without { version: u64, operation: usize },
}

impl Which {
    fn is_accepted(self) -> bool {
        matches!(self, Self::Accepted(_))
    }
}

#[derive(Default)]
struct Work {
    build: Option<Child>,
    /// The rules for which the last build began, and why it failed.
    tried: Option<(Which, Option<String>)>,
    /// The accepted rules whose build has failed once. It begins once more by itself, because
    /// their instructions were built before.
    failed_once: Option<Which>,
    /// Why the last build for the rules of the run failed, until the log and an agent hear
    /// about it.
    unreported: Option<String>,
    /// The same for each change of them, until its measurement hears about it.
    broken: BTreeMap<Which, String>,
    /// All for the last build. A measurement that uses one of them has a second [`Arc`].
    made: Vec<Arc<Made>>,
    /// How many builds have begun.
    builds: u64,
    /// How many folders for [`Made`] this has begun.
    folders: u64,
    /// What programs print on this computer.
    expected: BTreeMap<PathBuf, Vec<u8>>,
}

/// For a trial: options for the next rules that are prepared, without `-TRIPLE`.
pub static TRIAL: Mutex<Vec<String>> = Mutex::new(vec![]);

/// What all programs need with the same rules.
struct Made {
    which: Which,
    /// The number of the build that this is for.
    build: u64,
    /// Everything below is there, and nothing else uses it.
    folder: PathBuf,
    /// The options that load the rules, and in an optimization, the one with which the limit of
    /// combining steps is an error. Without it, the compiler only stops combining there.
    options: Vec<String>,
    /// The functions that programs can call.
    objects: Vec<PathBuf>,
    /// Those that do not compile, with the errors.
    failed: Vec<(String, String)>,
    /// See [`Target::warning`].
    warning: Option<String>,
    /// See [`Self::forget`].
    is_forgotten: AtomicBool,
}

impl Made {
    /// The next question for these rules makes everything again, unless another build is needed.
    /// This is for a failure that the rules are not the reason for: a library function that
    /// failed would stay as it is. Whoever uses this can go on with it.
    fn forget(&self) {
        self.is_forgotten.store(true, Ordering::Relaxed);
    }
}

/// What [`measure::Measure::times`] needs.
pub struct SharesOf {
    /// The same rules as those of the [`Side`].
    pub normal: measure::Rules,
    /// The same with marks, also in the library functions.
    pub marked: measure::Rules,
}

/// One side of a measurement. While it exists, nothing of it changes or disappears.
pub struct Side {
    made: Arc<Made>,
    /// For the files of the measurement.
    tools: Tools,
}

impl Side {
    pub fn rules(&self) -> measure::Rules {
        measure::Rules {
            tools: self.tools.clone(),
            options: self.made.options.clone(),
            library: self.made.objects.clone(),
        }
    }

    /// Nothing else ever gets this folder. So with the same one, everything that comes from this
    /// program is the same: the rules, the compiler and the library functions.
    pub fn folder(&self) -> &Path {
        &self.made.folder
    }

    /// Whether these are the rules of the run, without a change.
    pub fn is_accepted(&self) -> bool {
        self.made.which.is_accepted()
    }

    /// Another measurement can go on with this side.
    pub fn forget(&self) {
        self.made.forget();
    }

    pub fn warning(&self) -> Option<&str> {
        self.made.warning.as_deref()
    }

    /// The library functions that do not compile, with the errors. A program that needs one
    /// cannot be linked.
    pub fn failed(&self) -> &[(String, String)] {
        &self.made.failed
    }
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

    /// Whether a measurement uses the last build.
    fn is_in_use(&self) -> bool {
        self.made.iter().any(|made| Arc::strong_count(made) > 1)
    }

    /// Forgets what was made for other rules, unless a measurement uses it. For a change of the
    /// accepted rules, that of these stays, because both are needed.
    fn make_room(&mut self, which: Which) {
        let is_other_side = |made: &Made| {
            let is_known = !made.is_forgotten.load(Ordering::Relaxed);
            is_known && !which.is_accepted() && made.which.is_accepted()
        };
        self.made
            .retain(|made| is_other_side(made) || Arc::strong_count(made) > 1);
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
    pub fn new(
        model: &'m TargetModel<'m>,
        folder: PathBuf,
        compiler: Compiler,
        has_combines: bool,
    ) -> Self {
        Self {
            model,
            compiler,
            has_combines,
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
                    let which = Which::Accepted(version);
                    if let Some(made) = self.make_ready(&mut work, which, rules, notes)? {
                        let _busy = Busy::new(&self.is_busy);
                        let answer = self.program(&mut work, &made, &file, arguments);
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
        let which = Which::Accepted(version);
        let made = self.make_ready(&mut self.work(), which, rules, notes);
        made.map(|_| ())
    }

    /// Prepares the rules of the run with this version for a measurement. None while LLVM is
    /// being built. Then somebody has to ask again later.
    pub fn accepted(
        &self,
        (rules, version): (&RuleSet, u64),
        notes: &mut Vec<CompilerNote>,
    ) -> Result<Option<Side>, Failed> {
        let mut work = self.work();
        let made = self.make_ready(&mut work, Which::Accepted(version), rules, notes)?;
        made.map(|made| self.side(&mut work, made)).transpose()
    }

    /// Prepares both sides of a measurement for one build of LLVM: the rules `old` of the run
    /// with this version, and `new`, which are the same with the change `changed`. None as for
    /// [`Self::accepted`]. [`Failed::Build`] is always about the change.
    pub(crate) fn sides(
        &self,
        old: (&RuleSet, u64),
        (new, changed): (&RuleSet, Which),
        notes: &mut Vec<CompilerNote>,
    ) -> Result<Option<[Side; 2]>, Failed> {
        let version = old.1;
        let mut work = self.work();
        let has_ended = self.end_build(&mut work)?;
        // Before anything starts another build.
        if let Some(why) = work.broken.remove(&changed) {
            return Err(Failed::Build(why));
        }
        if !has_ended {
            return Ok(None);
        }
        let accepted = |work: &mut Work, notes: &mut Vec<CompilerNote>| {
            let which = Which::Accepted(version);
            let mut made = self.make_ready(work, which, old.0, notes);
            if let Err(Failed::Build(why)) = &made
                && work.failed_once.replace(which) != Some(which)
            {
                work.tried = None;
                work.unreported = Some(why.clone());
                made = self.make_ready(work, which, old.0, notes);
            }
            made.map_err(|failed| match failed {
                Failed::Build(why) => Failed::Tool(why),
                other => other,
            })
        };
        // A build keeps the pseudo-instructions of the one before, and adds what is new. So
        // the accepted rules come first, and after a build for the change, both can use it.
        if accepted(&mut work, notes)?.is_none() {
            return Ok(None);
        }
        let Some(new) = self.make_ready(&mut work, changed, new, notes)? else {
            return Ok(None);
        };
        let Some(old) = accepted(&mut work, notes)? else {
            return Ok(None);
        };
        if old.build != new.build {
            return Err(Failed::Tool("the two sides have different builds".into()));
        }
        let mut side = |made: &Arc<Made>| self.side(&mut work, made.clone());
        let sides = side(&old).and_then(|old| Ok([old, side(&new)?]));
        if sides.is_err() {
            // Nobody gets these sides, so nobody else can see that one misses a function.
            let stopped = |made: &&Arc<Made>| stopped_function(&made.failed).is_some();
            [&old, &new]
                .into_iter()
                .filter(stopped)
                .for_each(|made| made.forget());
        }
        sides.map(Some)
    }

    /// An error if real time stopped a library function. The next call makes it again.
    fn side(&self, work: &mut Work, made: Arc<Made>) -> Result<Side, Failed> {
        let mut errors = made.failed.iter();
        if let Some((name, error)) = errors.find(|(_, error)| is_from_outside(error)) {
            work.made.retain(|other| !Arc::ptr_eq(other, &made));
            return Err(Failed::Tool(format!("{name}: {error}")));
        }
        let tools = self.tools(made.folder.join("measured"))?;
        Ok(Side { made, tools })
    }

    /// The rules of this side without and with marks, for the shares of the rules. Both have
    /// folders of their own, because a measurement can use the same side at the same time.
    /// Compiles the library functions without a lock. But while `side` exists, no build of LLVM
    /// starts, so this returns None as soon as `is_stopped`, after the functions that are being
    /// compiled then. Only one call at a time may use the same side, see
    /// [`crate::measuring::Measurer::shares`].
    pub fn for_shares(
        &self,
        side: &Side,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<Option<SharesOf>, String> {
        let folder = side.made.folder.join("shares");
        let normal = measure::Rules {
            tools: self.tools(folder.join("normal"))?,
            ..side.rules()
        };
        let tools = self.tools(folder.join("marked"))?;
        let mut options = normal.options.clone();
        let marks = format!("-{}-test-rule-marks", tools.triple());
        options.extend(["-mllvm".to_owned(), marks]);
        let source = &self.compiler.source;
        let Some(library) = measure::library_until(source, &tools, &options, is_stopped)? else {
            return Ok(None);
        };
        // Any other error was there without marks too. Otherwise a program does not link.
        let mut errors = library.failed.iter();
        if let Some((name, error)) = errors.find(|(_, error)| is_from_outside(error)) {
            return Err(format!("{name}: {error}"));
        }
        let marked = measure::Rules {
            tools,
            options,
            library: library.objects,
        };
        Ok(Some(SharesOf { normal, marked }))
    }

    /// Deletes the build of LLVM, after the run has ended for good. The generated files and
    /// the rules stay. Also returns why builds failed, if nobody has heard it yet.
    pub fn remove_build(&self) -> (Vec<String>, Result<(), String>) {
        let mut work = self.work();
        let ended = self.end_build(&mut work);
        work.stop_build();
        let failed = work.unreported.take().into_iter();
        let failed = failed.chain(mem::take(&mut work.broken).into_values());
        let failed = failed.collect();
        let removed = ended.and_then(|_| self.remove_files(&work));
        work.made.clear();
        (failed, removed)
    }

    fn remove_files(&self, work: &Work) -> Result<(), String> {
        // Without a target, no build of this run has ever begun.
        if !self.targets().exists() {
            return Ok(());
        }
        let build = &self.compiler.build;
        let start = Instant::now();
        let _lock = loop {
            match self.lock()?.filter(|_| !work.is_in_use()) {
                Some(lock) => break lock,
                None if start.elapsed() < END => thread::sleep(PAUSE),
                None => return Err(format!("{} is still in use", build.display())),
            }
        };
        remove(&self.complete())?;
        remove_folder(build)
    }

    /// Exists after a build that has ended well, until the next one begins.
    fn complete(&self) -> PathBuf {
        self.folder.join("complete.txt")
    }

    fn targets(&self) -> PathBuf {
        self.folder.join("targets")
    }

    /// What the last build that has ended well knows, while there is no [`Self::complete`].
    fn described(&self) -> PathBuf {
        self.folder.join("described.txt")
    }

    /// After a build that failed or was stopped, forgets the pseudo-instructions that were new
    /// in it. Otherwise every later build would have them too, although only one submission
    /// needs them, and could fail for the same reason.
    fn forget_failed(&self, directory: &Path) -> Result<(), String> {
        let (from, to) = (self.described(), trial::described_file(directory));
        if self.complete().exists() || !to.exists() {
            return Ok(());
        }
        match from.exists() {
            true => copy(&from, &to),
            false => remove(&to),
        }
    }

    /// A new folder for rules that are about to be made. Deletes all that nobody needs any
    /// more, also those of an earlier start.
    fn new_folder(&self, work: &mut Work) -> Result<PathBuf, String> {
        let all = self.folder.join("rules");
        fs::create_dir_all(&all).map_err(|error| at(&all, error))?;
        for folder in entries(&all)? {
            if work.made.iter().all(|made| made.folder != folder) {
                remove_folder(&folder)?;
            }
        }
        // With the number of this process, so that a compiler of an earlier start that still
        // runs writes to another one.
        work.folders += 1;
        let folder = all.join(format!("{}-{}", process::id(), work.folders));
        fs::create_dir_all(&folder).map_err(|error| at(&folder, error))?;
        Ok(folder)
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
        match &mut work.tried {
            Some((which, _)) if !which.is_accepted() => {
                work.broken.insert(*which, why);
            }
            tried => {
                work.unreported = Some(why.clone());
                if let Some((_, reason)) = tried {
                    *reason = Some(why);
                }
            }
        }
        Ok(true)
    }

    /// Prepares everything that all programs need with these rules. If LLVM must be built
    /// for that, starts it, and returns None until it has ended. A build does not start while
    /// a measurement uses the last one.
    fn make_ready(
        &self,
        work: &mut Work,
        which: Which,
        rules: &RuleSet,
        notes: &mut Vec<CompilerNote>,
    ) -> Result<Option<Arc<Made>>, Failed> {
        if !self.end_build(work)? {
            return Ok(None);
        }
        let is_wanted =
            |made: &&Arc<Made>| made.which == which && !made.is_forgotten.load(Ordering::Relaxed);
        if let Some(made) = work.made.iter().find(is_wanted) {
            return Ok(Some(Arc::clone(made)));
        }
        // Everything below changes files that a build uses, also one of an earlier start.
        let Some(lock) = self.lock()? else {
            return Ok(None);
        };
        let targets = self.targets();
        let directory = targets.join(&self.model.names.id);
        self.forget_failed(&directory)?;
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
            work.make_room(which);
            let folder = self.new_folder(work)?;
            let library = folder.join("rules.so");
            match trial::build(&target, &directory, &self.compiler.build, &library)? {
                Outcome::Library(library) => {
                    let warning = target.warning();
                    if let (Which::Accepted(version), Some(warning)) = (which, &warning) {
                        let warning = warning.clone();
                        notes.push(CompilerNote::UnneededClasses { version, warning });
                    }
                    let made = self.make(library.path(), (which, work.builds), folder, warning)?;
                    let made = Arc::new(made);
                    work.made.push(Arc::clone(&made));
                    return Ok(Some(made));
                }
                Outcome::BuildAgain(why) => why,
            }
        } else {
            "there is no complete build".to_owned()
        };
        if let Some((tried, reason)) = &work.tried
            && *tried == which
        {
            let reason = reason.as_ref().unwrap_or(&why).clone();
            work.unreported = None;
            return Err(Failed::Build(reason));
        }
        if work.is_in_use() {
            return Ok(None);
        }
        work.made.clear();
        let described = trial::described_file(&directory);
        if complete.exists() && described.exists() {
            copy(&described, &self.described())?;
        }
        remove(&complete)?;
        emit::write(&directory, &target.files).map_err(|error| at(&directory, error))?;
        work.build = Some(self.start_build(&targets, lock)?);
        work.builds += 1;
        work.tried = Some((which, None));
        match work.unreported.take() {
            Some(why) => Err(Failed::BuildAgain(why)),
            None => Ok(None),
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

    /// LLVM's programs, with a folder for their files.
    fn tools(&self, folder: PathBuf) -> Result<Tools, String> {
        let triple = self.model.names.triple.clone();
        Tools::new(self.compiler.build.join("bin"), triple, folder)
    }

    /// Compiles the functions that programs can call.
    fn make(
        &self,
        library: &Path,
        (which, build): (Which, u64),
        folder: PathBuf,
        warning: Option<String>,
    ) -> Result<Made, String> {
        let tools = self.tools(folder.join("functions"))?;
        let rules = format!("-{}-rules={}", tools.triple(), library.display());
        let limit = format!("-{}-test-PostLegalizer-steps-error", tools.triple());
        let options = [Some(rules), self.has_combines.then_some(limit)];
        let trial = TRIAL.lock().map_err(|error| error.to_string())?.clone();
        let trial = (trial.into_iter()).map(|option| Some(format!("-{}-{option}", tools.triple())));
        let options: Vec<_> = options
            .into_iter()
            .chain(trial)
            .flatten()
            .flat_map(|option| ["-mllvm".to_owned(), option])
            .collect();
        let library = measure::library(&self.compiler.source, &tools, &options)?;
        Ok(Made {
            which,
            build,
            folder,
            options,
            objects: library.objects,
            failed: library.failed,
            warning,
            is_forgotten: AtomicBool::new(false),
        })
    }

    fn program(
        &self,
        work: &mut Work,
        made: &Made,
        file: &Path,
        arguments: &CompileArguments,
    ) -> Result<Answer, Failed> {
        let expected = &mut work.expected;
        let tools = self.tools(self.folder.join("files"))?;
        let level = arguments.level;
        let used = tools.path("used-rules");
        remove(&used)?;
        let note = format!("-{}-test-used-rules={}", tools.triple(), used.display());
        let compile = |output| {
            // As in measurements, so that agents see the same kind of code.
            let options = made.options.iter().map(String::as_str);
            let options = options.chain(["-mllvm", &note, level.option(), OMIT_FRAME_POINTER]);
            let options: Vec<_> = options.chain(options_of(file).iter().copied()).collect();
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
        let program = program.map_err(|errors| {
            // The program may need a function that the next call can make.
            if errors.contains("undefined symbol") && stopped_function(&made.failed).is_some() {
                made.forget();
            }
            not_linked(&errors, &made.failed)
        })?;
        let size = ElfFile::read(&program)?.text.len();
        let cost = self.run(&tools, file, level, &program, expected)?;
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
            cycles: cost.map(|cost| cost.cycles),
            instructions: cost.map(|cost| cost.steps),
            stopped: cost
                .is_none()
                .then(|| format!("the program was stopped after {MOST_INSTRUCTIONS} instructions")),
            rules: rules.into_iter().collect(),
            functions: names,
        }))
    }

    /// The instructions and cycles of a program, or None if it runs too long. Compares what it
    /// prints with the output on this computer.
    fn run(
        &self,
        tools: &Tools,
        file: &Path,
        level: Level,
        program: &Path,
        expected: &mut BTreeMap<PathBuf, Vec<u8>>,
    ) -> Result<Option<Cost>, Failed> {
        let wrong = |why| Failed::WrongResult {
            program: stem(file).to_owned(),
            level,
            why,
        };
        let simulator = self.simulator.get_or_init(|| {
            let abi = self.compiler.abi(self.model);
            let simulator = Simulator::new(self.model.machine, &abi)?;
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
        Ok(Some(Cost {
            steps: exit.steps,
            cycles: exit.cycles,
        }))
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

/// If the compiler says clearly that it cannot translate something, or that it reached its
/// limit of combining steps, the agent sees where. The first happens while required entries are
/// open. Everything else, such as another crash, is a mistake of the tool.
fn not_compiled(program: &str, errors: &str) -> Failed {
    match about_the_rules(errors) {
        Some(errors) => Failed::Agent(format!(
            "`{program}` does not compile with the current rules: {errors}"
        )),
        None => Failed::Tool(errors.to_owned()),
    }
}

/// `failed` are the functions of the library that do not compile, with the errors.
pub fn not_linked(errors: &str, failed: &[(String, String)]) -> Failed {
    let reasons = failed.iter().map(|(name, errors)| {
        let errors = about_the_rules(errors)?;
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

/// Whether a program cannot be linked because of the limit of combining steps: some function
/// of the library reached it, and the others that do not compile have a clear reason too.
pub fn limit_of_library(failed: &[(String, String)]) -> bool {
    let is_limit = |errors: &str| step_limit(errors).is_some();
    let is_clear = |errors: &str| is_limit(errors) || unsupported(errors).is_some();
    failed.iter().any(|(_, errors)| is_limit(errors))
        && failed.iter().all(|(_, errors)| is_clear(errors))
}

/// The first of these library functions that failed although the rules are not the reason, for
/// example because there was not enough memory, with the error.
pub fn stopped_function(failed: &[(String, String)]) -> Option<&(String, String)> {
    let mut failed = failed.iter();
    failed.find(|(_, errors)| about_the_rules(errors).is_none())
}

/// Errors that the rules are the reason for, without paths.
pub fn about_the_rules(errors: &str) -> Option<String> {
    let limit =
        || step_limit(errors).map(|steps| format!("{}: {steps}", answer("program at the limit")));
    unsupported(errors).or_else(limit)
}

/// The errors of the compiler about what it does not support, without paths. None if it
/// crashed or reports anything else.
pub fn unsupported(errors: &str) -> Option<String> {
    let lines = errors.lines().filter_map(|line| line.split_once("error: "));
    let lines: BTreeSet<_> = lines.map(|(_, error)| without_paths(error)).collect();
    let is_clear = |line: &String| line.contains("is not supported");
    let is_crash = errors.contains(" crashed, ");
    let lines: Vec<_> = lines.into_iter().collect();
    (!is_crash && !lines.is_empty() && lines.iter().all(is_clear)).then(|| shown(&lines))
}

/// How Clang's last line begins after an internal error. It ends without a signal then.
const CLANG_CRASHED: &str = "clang: error: clang frontend command failed with exit code 70";

/// Where the compiler reached its limit of combining steps, and the last rules. Only the exact
/// error of `Combiner.cpp` and `InternalError.cpp` counts, and only from a crash: everything
/// else that sounds like it stays a problem of the tool. Clang says in its last line that it
/// crashed, and llc ends with a signal. Other names cannot look like it, because each step must
/// have the right form. With a limit of 0 steps, which only tests set,
/// there is no last rule, so that does not count.
pub fn step_limit(errors: &str) -> Option<String> {
    let of_clang = errors.lines().last()?.starts_with(CLANG_CRASHED);
    let (_, errors) = match of_clang {
        true => ("", errors),
        false => errors.split_once(" crashed, ")?,
    };
    let (_, error) = errors.split_once("internal check failed in function '")?;
    let (error, rest) = error.split_once('\n')?;
    let rest = rest.strip_prefix("The last rule changed: ")?;
    let (expression, rest) = rest.split_once(".\n")?;
    rest.starts_with("This is a bug in the compiler backend")
        .then_some(())?;
    let (function, error) =
        error.split_once("': the PostLegalizer combiner reached its limit of ")?;
    let (limit, steps) = error.split_once(" steps. The last rules were: ")?;
    let steps = steps.strip_suffix('.')?;
    let is_number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    let is_name = |text: &str| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
        !text.is_empty() && text.chars().all(is_part)
    };
    let is_step = |step: &str| {
        step.split_once(" by ").is_some_and(|(operation, rule)| {
            let of_llvm = rule.strip_prefix("LLVM's rule ").is_some_and(is_number);
            let is_ours = rule.strip_prefix("the rule ").is_some_and(is_name);
            is_name(operation) && (of_llvm || is_ours)
        })
    };
    let is_exact = is_number(limit)
        && is_name(function)
        && steps.split(", ").all(is_step)
        && is_expression(expression);
    is_exact.then(|| {
        let shown = fill(
            "step limit",
            &[
                ("function", &function),
                ("limit", &limit),
                ("steps", &steps),
            ],
        );
        let last = fill("last combining step", &[("expression", &expression)]);
        format!("{shown}. {last}")
    })
}

/// Whether this has the form of docs/testing.md, "The expression at the limit": an operation
/// with its operands, which can be operations again.
fn is_expression(text: &str) -> bool {
    let is_number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
    // One of a rule file, or one of LLVM.
    let is_operation = |name: &str| {
        let has_only = |is_letter: fn(&char) -> bool| {
            name.chars()
                .all(|c| is_letter(&c) || c.is_ascii_digit() || c == '_')
        };
        name.starts_with(|c: char| c.is_ascii_alphabetic())
            && (has_only(char::is_ascii_lowercase) || has_only(char::is_ascii_uppercase))
    };
    let is_operand = |word: &str| {
        let value = word.strip_prefix('%');
        let value = value.map(|value| value.strip_prefix("bb.").unwrap_or(value));
        word == "_" || value.is_some_and(is_number) || is_constant(word)
    };
    let mut open = 0_usize;
    for (at, word) in text.split(' ').enumerate() {
        // Nothing comes after the end of the first operation.
        if at > 0 && open == 0 {
            return false;
        }
        let inner = word.trim_end_matches(')');
        let is_right = match inner.strip_prefix('(') {
            Some(name) => {
                open += 1;
                is_operation(name)
            }
            None => at > 0 && is_operand(inner),
        };
        let Some(still_open) = open.checked_sub(word.len() - inner.len()) else {
            return false;
        };
        if !is_right {
            return false;
        }
        open = still_open;
    }
    open == 0
}

/// Whether the compiler would write a constant of 32 bits so.
fn is_constant(word: &str) -> bool {
    word.parse::<i32>()
        .is_ok_and(|number| number.to_string() == word)
}

/// The first errors, and how many more there are.
pub fn shown(errors: &[String]) -> String {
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

/// Removes a folder with everything in it, if it is there.
fn remove_folder(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(path, error)),
        _ => Ok(()),
    }
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let copied = fs::copy(from, to);
    copied.map(|_| ()).map_err(|error| at(from, error))
}

fn at(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    use rules::stack_pointer::StackPointer;

    use super::*;
    use crate::{
        common::{LIMIT, folder, model},
        stand_in::StandIn,
    };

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

    /// As in `Combiner.cpp` and `InternalError.cpp`, with the prefix of LLVM.
    const LIMIT_ERROR: &str = "clang [\"/home/me/a.c\"] crashed, signal: 6 (SIGABRT): fatal error: \
        error in backend: internal check failed in function 'f': the PostLegalizer combiner \
        reached its limit of 21 steps. The last rules were: G_ADD by the rule twice, G_SHL by \
        LLVM's rule 12.\nThe last rule changed: (branch (eq (add %0 -8) %1) %bb.2).\nThis is a \
        bug in the compiler backend, not in your program. No output was written.";

    #[test]
    fn only_the_exact_error_is_the_limit_of_combining() {
        let shown = step_limit(LIMIT_ERROR).unwrap();
        for part in [
            "`f`",
            "21 steps",
            "G_ADD by the rule twice, G_SHL by LLVM's rule 12",
            "`(branch (eq (add %0 -8) %1) %bb.2)`",
        ] {
            assert!(shown.contains(part), "{shown}");
        }
        assert!(!shown.contains("/home"), "{shown}");
        for (old, new) in [
            (" crashed, ", " failed, "),
            ("internal check failed", "check failed"),
            ("PostLegalizer", "PreLegalizer"),
            ("21 steps", "many steps"),
            ("G_SHL by LLVM's rule 12", ""),
            ("LLVM's rule 12", "LLVM's rule x"),
            ("the rule twice", "somebody"),
            ("G_ADD by", "G_ADD (a file) by"),
            ("This is a bug", "This is no bug"),
            ("%bb.2).", "%bb.2)"),
            ("The last rule changed", "It changed"),
            ("(add %0 -8)", "(add %0 /home/me)"),
            ("function 'f'", "function 'f g'"),
        ] {
            assert!(LIMIT_ERROR.contains(old), "{old}");
            assert_eq!(step_limit(&LIMIT_ERROR.replace(old, new)), None, "{new}");
        }
        // It is not an operation that is not supported either.
        assert_eq!(unsupported(LIMIT_ERROR), None);
        // The line with the expression is always there.
        let (before, line) = LIMIT_ERROR.split_once("The last rule changed").unwrap();
        let (_, after) = line.split_once('\n').unwrap();
        assert_eq!(step_limit(&format!("{before}{after}")), None);

        // For `compile`, it is about the rules too.
        for failed in [
            not_compiled("a", LIMIT_ERROR),
            not_linked("", &[("g".to_owned(), LIMIT_ERROR.to_owned())]),
        ] {
            let text = agent(failed);
            assert!(
                text.contains("undo each other") && text.contains("21 steps"),
                "{text}"
            );
        }
    }

    /// What Clang wrote in a real run, only with other paths.
    const CLANG_AT_THE_LIMIT: &str = include_str!("../tests/common/clang-at-the-limit.txt");

    #[test]
    fn clang_reaches_the_limit_without_a_signal() {
        let shown = step_limit(CLANG_AT_THE_LIMIT).unwrap();
        for part in [
            "`main`",
            "1 steps",
            "G_OR by LLVM's rule 25",
            "`(or 0 %22)`",
        ] {
            assert!(shown.contains(part), "{shown}");
        }
        assert!(!shown.contains("/build"), "{shown}");
        for (old, new) in [
            ("exit code 70", "exit code 1"),
            ("clang: error: clang frontend", "clang frontend"),
            ("(use -v to see invocation)\n", "\nand more"),
            ("internal check failed", "check failed"),
            ("reached its limit of 1 steps", "has no more memory"),
            ("LLVM's rule 25", "LLVM's rule x"),
            ("(or 0 %22)", "(or 0 /home/me)"),
            ("This is a bug", "This is no bug"),
        ] {
            assert!(CLANG_AT_THE_LIMIT.contains(old), "{old}");
            let other = CLANG_AT_THE_LIMIT.replace(old, new);
            assert_eq!(step_limit(&other), None, "{new}");
        }
        assert_eq!(unsupported(CLANG_AT_THE_LIMIT), None);
    }

    #[test]
    fn only_the_documented_form_is_an_expression() {
        for right in [
            "(load32 (add %1 8))",
            "(xor (sub (or (sub (or %3 %2) %1) %2) %1) -2147483648)",
            "(G_MERGE_VALUES %0 _ 2147483647)",
            "(G_FENCE)",
        ] {
            assert!(is_expression(right), "{right}");
        }
        for wrong in [
            "",
            "%1",
            "8",
            "()",
            "(add %1 8",
            "(add %1 8))",
            "(add %1 8) (add %1 8)",
            "(add %1  8)",
            "(add %1 8 )",
            "(add %1 08)",
            "(add %1 +8)",
            "(add %1 2147483648)",
            "(add %1 $a)",
            "(add %x 8)",
            "(add %bb. 8)",
            "(add (%1) 8)",
            "(add %1 a)",
            "(Add %1 8)",
            "(8 %1)",
            "(add\n%1 8)",
            "(add %1 /home)",
        ] {
            assert!(!is_expression(wrong), "{wrong}");
        }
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

    /// Another build would replace the compiler that the measurement still uses.
    #[test]
    fn llvm_stays_as_long_as_a_measurement_uses_it() {
        // Needs an instruction that LLVM does not know without it.
        const BRANCH: &str = "select branch_same\n  (branch (eq (add $a $c) (add $b $c)) @l)\n  \
                              MOV rd=$t ra=$a\n  BEQ ra=$t rb=$b target=@l";
        let model = model("toymin");
        let folder = folder("in-use");
        let stand_in = StandIn::new(model, &folder.join("stand-in"));
        let trials = Trials::new(
            model,
            folder.join("trials"),
            stand_in.compiler.clone(),
            true,
        );
        let none = RuleSet { rules: vec![] };
        let mut branch = RuleSet::parse(model, BRANCH).unwrap();
        branch.rules[0].moves_sp = Some(StackPointer::May);
        let builds = || trials.work().builds;
        let changed = Which::Changed {
            version: 0,
            submission: 1,
        };
        let sides = || {
            trials
                .sides((&none, 0), (&branch, changed), &mut vec![])
                .unwrap()
        };
        fn wait<T>(mut get: impl FnMut() -> Option<T>) -> T {
            let start = Instant::now();
            loop {
                if let Some(found) = get() {
                    return found;
                }
                assert!(start.elapsed() < LIMIT);
                thread::sleep(Duration::from_millis(20));
            }
        }

        let side = wait(|| trials.accepted((&none, 0), &mut vec![]).unwrap());
        assert_eq!(builds(), 1);
        for _ in 0..3 {
            assert!(sides().is_none());
            assert_eq!(builds(), 1, "a build began although the last one is in use");
        }
        // Another measurement gets a new side, and this one keeps its own files.
        side.forget();
        let new = wait(|| trials.accepted((&none, 0), &mut vec![]).unwrap());
        assert_ne!(new.folder(), side.folder());
        assert_eq!(builds(), 1);
        drop(new);
        assert!(side.folder().exists());
        drop(side);
        let sides = wait(sides);
        assert_eq!(builds(), 2);

        thread::scope(|scope| {
            let removed = scope.spawn(|| trials.remove_build());
            thread::sleep(Duration::from_millis(500));
            let is_there = stand_in.compiler.build.exists();
            drop(sides);
            assert!(is_there, "the build was deleted although it is in use");
            assert_eq!(removed.join().unwrap(), (vec![], Ok(())));
        });
        assert!(!stand_in.compiler.build.exists());
    }
}
