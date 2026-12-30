//! One process of Claude Code: how it starts, what it prints and how it stops.
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, Read},
    marker::PhantomData,
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use nix::sys::signal::{SigSet, SigmaskHow, Signal as Blockable};
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process, kill_process_group, waitid,
};

/// Ends a process when the thread that started it ends. It is part of util-linux.
const SETPRIV: &str = "setpriv";
const DEATH_SIGNAL: &str = "--pdeathsig";

/// How much of the errors is kept, from the end.
const ERRORS: usize = 2000;

/// How long the runner waits for something that should come at once: the end of a process
/// after SIGKILL, and the last output of one that has ended. A program that left the
/// process group can hold the output open for as long as it wants.
pub const LAST_OUTPUT: Duration = Duration::from_secs(5);

/// How long Claude Code has to answer `/usage`.
pub(crate) const USAGE_TIME: Duration = Duration::from_secs(60);

/// What the options of Claude Code depend on. Claude Code saves none of them, so a
/// session that continues gets all of them again.
pub struct Options<'a> {
    pub program: &'a Path,
    pub model: &'a str,
    pub effort: Effort,
    pub system: &'a str,
    pub message: &'a str,
    /// The session to continue.
    pub session: Option<&'a str>,
    /// Has the key of the server.
    pub configuration: &'a Path,
    /// Where it runs. Nothing is there.
    pub folder: &'a Path,
    pub cache: CacheTime,
    /// See [`crate::Settings::dollars_for_a_million`].
    pub dollars: f64,
}

/// The effort levels accepted by Claude Code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const NAMES: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

impl std::str::FromStr for Effort {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max]
            .into_iter()
            .find(|effort| effort.name() == value)
            .ok_or_else(|| format!("--effort must be one of {}", Self::NAMES.join(", ")))
    }
}

/// How long the cache keeps what the LLM has read. A longer time costs more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheTime {
    FiveMinutes,
    OneHour,
}

impl CacheTime {
    /// The name that Claude Code uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5m",
            Self::OneHour => "1h",
        }
    }
}

/// The only variables that an agent gets from the environment of the runner. So a run
/// does not depend on who started it, and an API key never replaces the subscription.
const PASSED: [&str; 11] = [
    "HOME",
    "PATH",
    "CLAUDE_CONFIG_DIR",
    "LANG",
    "LANGUAGE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
];

/// The variables of the runner that an agent gets.
fn passed() -> impl Iterator<Item = (OsString, OsString)> {
    env::vars_os().filter(|(name, _)| {
        let name = name.to_string_lossy();
        PASSED.contains(&&*name) || name.starts_with("LC_")
    })
}

/// The shared environment of agents and the subscription check.
pub(crate) fn environment(cache: CacheTime) -> BTreeMap<OsString, OsString> {
    // The key of the server must not go through a proxy.
    let old = ["NO_PROXY", "no_proxy"].map(|name| env::var(name).unwrap_or_default());
    let direct = [&old[0], &old[1], "127.0.0.1"]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    passed()
        .chain(
            [
                ("NO_PROXY", &*direct),
                ("no_proxy", &*direct),
                ("CLAUDE_CODE_RETRY_WATCHDOG", "1"),
                ("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0"),
                ("CLAUDE_CODE_PROMPT_CACHE_TTL", cache.name()),
                ("DISABLE_AUTOUPDATER", "1"),
                ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
            ]
            .map(|(name, value)| (name.into(), value.into())),
        )
        .collect()
}

impl Options<'_> {
    /// "Connection to the LLM" in `docs/harnesses.md` explains the options.
    pub fn command(&self) -> Command {
        // If the runner is killed, nobody counts the tokens of its agents. So the system
        // kills them too.
        let mut command = Command::new(SETPRIV);
        command.args([DEATH_SIGNAL, "KILL", "--"]);
        command.arg(self.program);
        command.args(["-p", self.message]);
        command.arg("--mcp-config").arg(self.configuration);
        command.args(["--strict-mcp-config", "--tools", ""]);
        command.args(["--allowedTools", "mcp__vb__*"]);
        command.args(["--permission-mode", "dontAsk", "--setting-sources", ""]);
        command.args(["--disable-slash-commands", "--system-prompt", self.system]);
        command.args(["--autocompact", "150000", "--output-format", "stream-json"]);
        command.args(["--verbose", "--include-partial-messages"]);
        // The thinking is otherwise left out. The LLM thinks the same with and without it.
        command.args(["--settings", r#"{"showThinkingSummaries": true}"#]);
        command.args(["--model", self.model, "--effort", self.effort.name()]);
        // Rounded up to a cent, because 0.00 would stop everything. The small number keeps
        // 0.07 at 0.07, although 0.07 * 100 is a little more than 7.
        let cents = (self.dollars * 100.0 - 1e-6).ceil();
        command.args(["--max-budget-usd", &format!("{:.2}", cents / 100.0)]);
        if let Some(session) = self.session {
            command.args(["--resume", session]);
        }
        command.current_dir(self.folder);
        command.env_clear().envs(environment(self.cache));
        command
    }
}

/// Checks the subscription before any agent starts. Ends early if `is_interrupted`.
pub(crate) fn check_usage(
    program: &Path,
    cache: CacheTime,
    limit: Duration,
    is_interrupted: impl Fn() -> bool,
) -> Result<(), String> {
    let mut command = Command::new(SETPRIV);
    command.args([DEATH_SIGNAL, "KILL", "--"]);
    command.arg(program).args(["-p", "/usage"]);
    command.env_clear().envs(environment(cache));
    let problem = match Process::spawn(command) {
        Ok(process) => {
            let start = Instant::now();
            let mut lines = vec![];
            let is_in_time = loop {
                if is_interrupted() {
                    // Dropping the process kills it.
                    return Err("stopped by Ctrl-C while Claude Code answered /usage".into());
                }
                if start.elapsed() >= limit {
                    break false;
                }
                match process.next(Duration::from_millis(50)) {
                    Next::Line(line) => lines.push(line),
                    Next::Nothing => {}
                    Next::End if process.has_ended() => break true,
                    Next::End => thread::sleep(Duration::from_millis(10)),
                }
            };
            let (status, errors) = process.finish(Duration::ZERO);
            let text = lines.join("\n");
            if is_in_time
                && status.is_some_and(|status| status.success())
                && errors.as_deref() == Some("")
                // This stands for bytes that are not text.
                && !text.contains(char::REPLACEMENT_CHARACTER)
                && subscription_only(&text)
            {
                return Ok(());
            }
            let how = match is_in_time {
                true => describe_end(status),
                false => format!("no complete answer in {} seconds", limit.as_secs_f64()),
            };
            let errors = errors.unwrap_or_default();
            format!("{how}; stdout {text:?}; stderr {errors:?}")
        }
        Err(error) => error,
    };
    Err(format!(
        "Claude Code /usage could not confirm that paid credits are off. It returned {problem}. \
         Switch off extra usage in Claude Code and check that /usage shows your subscription \
         and current session before trying again"
    ))
}

fn subscription_only(text: &str) -> bool {
    const SUBSCRIPTION: &str =
        "You are currently using your subscription to power your Claude Code usage";
    let lower = text.to_ascii_lowercase();
    let words: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words
        .iter()
        .any(|word| matches!(*word, "credit" | "credits" | "overage"))
        || words.windows(2).any(|pair| pair == ["extra", "usage"])
    {
        return false;
    }
    let mut lines = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty());
    if lines.next() != Some(SUBSCRIPTION) {
        return false;
    }
    let mut session = false;
    for line in lines {
        if line.starts_with("Current session:") && !session {
            session = true;
        } else if !line.starts_with("Current week (all models):") {
            return false;
        }
    }
    session
}

/// Makes sure that no agent can go on without its runner.
pub fn check_setpriv() -> Result<(), String> {
    check_death_signal(SETPRIV)
}

fn check_death_signal(program: &str) -> Result<(), String> {
    let needed = "Agents need it, so that none goes on alone if the runner is killed. It is part \
                  of util-linux";
    let output = Command::new(program).arg("--help").output();
    let output = output.map_err(|error| format!("cannot start `{program}`: {error}. {needed}"))?;
    match String::from_utf8_lossy(&output.stdout).contains(DEATH_SIGNAL) {
        true => Ok(()),
        false => Err(format!(
            "`{program}` has no option {DEATH_SIGNAL}. {needed}"
        )),
    }
}

/// Lets `start` start a program that hears SIGINT, and returns what it returns.
///
/// A program inherits which signals are blocked, and an agent that does not hear SIGINT
/// would go on until SIGKILL, without its last message. It would also inherit that SIGINT
/// is ignored, as in a script that starts the runner in the background. But the runner has
/// a handler for it before it starts any agent, and then a new program gets the default
/// action.
fn hearing_interrupts<T>(start: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let interrupt = SigSet::from(Blockable::SIGINT);
    let old = interrupt.thread_swap_mask(SigmaskHow::SIG_UNBLOCK)?;
    let result = start();
    old.thread_set_mask()?;
    result
}

/// A process that is killed if nobody waits for it any more.
///
/// The system also kills it when the thread that started it ends, so it must stay in this
/// thread. The compiler checks this, because an `Rc` cannot go to another one.
pub struct Process {
    _stays_in_its_thread: PhantomData<Rc<()>>,
    child: Child,
    lines: Receiver<String>,
    /// The last errors that it printed, once nobody can print more.
    errors: Receiver<String>,
    /// Then its ID can belong to somebody else.
    is_reaped: bool,
}

pub enum Next {
    Line(String),
    /// Nothing came in this time.
    Nothing,
    /// Nothing comes any more.
    End,
}

impl Process {
    pub fn start(options: &Options) -> Result<Self, String> {
        Self::spawn(options.command())
    }

    fn spawn(mut command: Command) -> Result<Self, String> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Ctrl-C goes only to the runner, which then stops its processes itself.
            .process_group(0);
        let child = hearing_interrupts(|| command.spawn());
        let mut child = child.map_err(|error| format!("cannot start Claude Code: {error}"))?;
        let output = BufReader::new(child.stdout.take().expect("it is piped"));
        let mut errors = child.stderr.take().expect("it is piped");
        let (sender, lines) = channel();
        thread::spawn(move || {
            // Text that is not UTF-8 is an error when the line is read.
            for line in output.split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).into_owned();
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let (sender, errors_at_end) = channel();
        thread::spawn(move || {
            let mut kept = vec![];
            let mut part = [0; 4096];
            while let Ok(count @ 1..) = errors.read(&mut part) {
                kept.extend_from_slice(&part[..count]);
                kept.drain(..kept.len().saturating_sub(ERRORS));
            }
            // Nobody waits any more if this took too long.
            let _ = sender.send(String::from_utf8_lossy(&kept).trim().to_owned());
        });
        Ok(Self {
            _stays_in_its_thread: PhantomData,
            child,
            lines,
            errors: errors_at_end,
            is_reaped: false,
        })
    }

    pub fn next(&self, wait: Duration) -> Next {
        match self.lines.recv_timeout(wait) {
            Ok(line) => Next::Line(line),
            Err(RecvTimeoutError::Timeout) => Next::Nothing,
            Err(RecvTimeoutError::Disconnected) => Next::End,
        }
    }

    /// Asks it to end the turn. It still prints its last message, with the tokens.
    pub fn interrupt(&self) {
        // An error only says that it has ended already.
        let _ = kill_process(self.id(), Signal::INT);
    }

    /// Also what it has started, except for a program that left the process group.
    pub fn kill(&self) {
        let _ = kill_process_group(self.id(), Signal::KILL);
    }

    /// The ID stays valid until this process is reaped, which only `reap` does.
    fn id(&self) -> Pid {
        Pid::from_child(&self.child)
    }

    /// Whether it has ended. Its children may still run.
    pub fn has_ended(&self) -> bool {
        // It is not reaped here, so that nobody else can get its ID before `kill`.
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        // An error means that there is no such process.
        !matches!(waitid(WaitId::Pid(self.id()), options), Ok(None))
    }

    fn wait_for_end(&self, wait: Duration) -> bool {
        let start = Instant::now();
        while !self.has_ended() {
            if start.elapsed() >= wait {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// Kills it and its children, if any of them still run.
    fn reap(&mut self) -> Option<ExitStatus> {
        self.kill();
        // Only a problem of the system can hold it after SIGKILL.
        let has_ended = self.wait_for_end(LAST_OUTPUT);
        self.is_reaped = true;
        has_ended.then(|| self.child.wait().ok()).flatten()
    }

    /// How it ended, with the last errors that it printed. Kills it if it still runs
    /// after this time.
    pub fn end(self, wait: Duration) -> String {
        let (status, errors) = self.finish(wait);
        let how = describe_end(status);
        match errors {
            Some(errors) if !errors.is_empty() => format!("{how}: {errors}"),
            _ => how,
        }
    }

    /// The same as `end`, in parts. Each is `None` if nobody knows it.
    fn finish(mut self, wait: Duration) -> (Option<ExitStatus>, Option<String>) {
        self.wait_for_end(wait);
        let status = self.reap();
        (status, self.errors.recv_timeout(LAST_OUTPUT).ok())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.is_reaped {
            self.reap();
        }
    }
}

fn describe_end(status: Option<ExitStatus>) -> String {
    status.map_or("it did not end after SIGKILL".into(), describe)
}

fn describe(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (_, Some(signal)) => format!("killed by signal {signal}"),
        _ => status.to_string(),
    }
}

/// The version that `--version` prints.
pub fn version(program: &Path, cache: CacheTime) -> Result<String, String> {
    let output = Command::new(program)
        .arg("--version")
        .env_clear()
        .envs(environment(cache))
        .output();
    let output = output.map_err(|error| format!("cannot start {}: {error}", program.display()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().next();
    let version = version.filter(|_| output.status.success());
    version
        .map(str::to_owned)
        .ok_or_else(|| format!("{} does not print its version", program.display()))
}

/// The files that the processes of a run need. They have the key of the server, so only
/// this user can read them, and they are deleted at the end.
pub struct Files {
    folder: PathBuf,
}

impl Files {
    pub fn new(run: &Path) -> Result<Self, String> {
        let files = Self {
            folder: run.join("agents"),
        };
        // They stay if the runner is killed. Their key is worth nothing after that.
        files.remove();
        let created = fs::create_dir_all(files.empty_folder());
        created.map_err(|error| format!("{}: {error}", files.folder.display()))?;
        Ok(files)
    }

    pub fn empty_folder(&self) -> PathBuf {
        self.folder.join("empty")
    }

    /// Where the configuration of an agent belongs. Nothing is there yet.
    pub fn configuration(&self, agent: &str) -> PathBuf {
        self.folder.join(format!("{agent}.json"))
    }

    /// Deletes the configuration of an agent that has ended.
    pub fn forget(&self, agent: &str) {
        let _ = fs::remove_file(self.configuration(agent));
    }

    fn remove(&self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        self.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::take_turns;

    const KEYS: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

    fn options<'a>(program: &'a Path, session: Option<&'a str>) -> Options<'a> {
        Options {
            program,
            model: "a-model",
            effort: Effort::Xhigh,
            system: "the system prompt",
            message: "the message",
            session,
            configuration: Path::new("/configuration.json"),
            folder: Path::new("/"),
            cache: CacheTime::FiveMinutes,
            dollars: 0.5,
        }
    }

    fn arguments(session: Option<&str>) -> Vec<String> {
        let command = options(Path::new("claude"), session).command();
        let arguments = command.get_args().map(|part| part.to_string_lossy());
        arguments.map(|part| part.into_owned()).collect()
    }

    /// Whether a process still runs. One that nobody has reaped yet does not count.
    fn is_running(id: Pid) -> bool {
        let state = fs::read_to_string(format!("/proc/{}/stat", id.as_raw_nonzero()));
        state.is_ok_and(|state| !state.contains(") Z "))
    }

    #[test]
    fn nothing_starts_without_a_working_setpriv() {
        let _turn = take_turns();
        check_setpriv().unwrap();
        let missing = check_death_signal("/missing/setpriv").unwrap_err();
        assert!(missing.contains("/missing/setpriv") && missing.contains("util-linux"));
        // It ignores all options, so only its help can show that it does not know this one.
        let old = check_death_signal("true").unwrap_err();
        assert!(old.contains("`true` has no option --pdeathsig"), "{old}");
    }

    #[test]
    fn a_process_ends_when_its_thread_panics_or_forgets_it() {
        let _turn = take_turns();
        let program = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/never-ends.sh"));
        for forgets in [false, true] {
            let (sender, id) = channel();
            let thread = thread::spawn(move || {
                let process = Process::start(&options(program, None)).unwrap();
                assert!(matches!(
                    process.next(Duration::from_secs(10)),
                    Next::Line(_)
                ));
                assert!(is_running(process.id()));
                sender.send(process.id()).unwrap();
                match forgets {
                    true => std::mem::forget(process),
                    false => panic!("on purpose"),
                }
            });
            assert_eq!(thread.join().is_err(), !forgets);
            let id = id.recv().unwrap();
            let start = std::time::Instant::now();
            while is_running(id) {
                assert!(start.elapsed().as_secs() < 10, "forgets: {forgets}");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// `tests/swarm.rs` has the same for a runner that ignores it.
    #[test]
    fn an_agent_hears_interrupts_that_the_runner_blocks() {
        let _turn = take_turns();
        let folder = crate::common::folder("process_blocked");
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("prints-blocked.sh");
        // `self` is grep. The shell sometimes blocks signals for a moment while it starts grep.
        fs::write(&program, "#!/bin/sh\ngrep SigBlk /proc/self/status\n").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        fs::set_permissions(&program, mode).unwrap();
        // Only for this thread, which ends with the test.
        SigSet::from(Blockable::SIGINT).thread_block().unwrap();
        let process = Process::start(&options(&program, None)).unwrap();
        let Next::Line(line) = process.next(LAST_OUTPUT) else {
            panic!("it prints a line")
        };
        let blocked = line.strip_prefix("SigBlk:").unwrap().trim();
        // The lowest bit is for signal 1.
        let interrupt = 1 << (signal_hook::consts::SIGINT - 1);
        assert_eq!(
            u64::from_str_radix(blocked, 16).unwrap() & interrupt,
            0,
            "{line}"
        );
        // The runner itself is as before.
        assert!(
            SigSet::thread_get_mask()
                .unwrap()
                .contains(Blockable::SIGINT)
        );
    }

    #[test]
    fn usage_accepts_the_observed_subscription_answer() {
        let program = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/claude.sh"));
        let result = check_usage(program, CacheTime::FiveMinutes, USAGE_TIME, || false);
        assert_eq!(result, Ok(()));
    }

    /// The answer is right, but the program does not end.
    #[test]
    fn usage_has_a_time_limit() {
        let _turn = take_turns();
        let folder = crate::common::folder("process_usage");
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("claude.sh");
        let original = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/claude.sh");
        fs::copy(original, &program).unwrap();
        let script = "echo $$ >\"$(dirname \"$0\")/id\"
            echo 'You are currently using your subscription to power your Claude Code usage'
            echo 'Current session: 3% used'
            sleep 1000";
        fs::write(folder.join("usage.sh"), script).unwrap();
        let start = Instant::now();
        let limit = Duration::from_secs(2);
        let error = check_usage(&program, CacheTime::FiveMinutes, limit, || false).unwrap_err();
        assert!(error.contains("no complete answer in 2 seconds"), "{error}");
        assert!(error.contains("Current session"), "{error}");
        assert!((limit..USAGE_TIME).contains(&start.elapsed()));
        let id = fs::read_to_string(folder.join("id")).unwrap();
        assert!(!is_running(
            Pid::from_raw(id.trim().parse().unwrap()).unwrap()
        ));
    }

    #[test]
    fn a_continued_session_gets_all_options_again() {
        let first = arguments(None);
        for (option, value) in [
            ("-p", "the message"),
            ("--tools", ""),
            ("--allowedTools", "mcp__vb__*"),
            ("--setting-sources", ""),
            ("--permission-mode", "dontAsk"),
            ("--autocompact", "150000"),
            ("--output-format", "stream-json"),
            ("--settings", r#"{"showThinkingSummaries": true}"#),
            ("--mcp-config", "/configuration.json"),
            ("--system-prompt", "the system prompt"),
            ("--model", "a-model"),
            ("--effort", "xhigh"),
        ] {
            let place = first.iter().position(|part| part == option).unwrap();
            assert_eq!(first[place + 1], value, "{option}");
        }
        for option in [
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--verbose",
            "--include-partial-messages",
        ] {
            assert!(first.contains(&option.into()), "{option}");
        }
        let mut second = arguments(Some("a-session"));
        assert_eq!(second.split_off(first.len()), ["--resume", "a-session"]);
        assert_eq!(second, first);
    }

    #[test]
    fn a_process_has_a_limit_in_dollars() {
        for (dollars, expected) in [
            (0.5, "0.50"),
            (0.07, "0.07"),
            (0.0302, "0.04"),
            (1e-5, "0.01"),
        ] {
            let mut options = options(Path::new("claude"), None);
            options.dollars = dollars;
            let command = options.command();
            let arguments: Vec<_> = command.get_args().collect();
            let place = arguments
                .iter()
                .position(|part| *part == "--max-budget-usd");
            assert_eq!(arguments[place.unwrap() + 1], expected);
        }
    }

    /// Something that the program started stays in its group, or leaves it, and keeps its
    /// output open.
    #[test]
    fn nothing_stays_behind_and_nobody_waits_for_it() {
        let _turn = take_turns();
        let folder = crate::common::folder("process_children");
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("starts-children.sh");
        for (leaves, start) in [(false, ""), (true, "setsid ")] {
            let script = format!("#!/bin/sh\n{start}sleep 1000 &\necho $!\necho error >&2\n");
            fs::write(&program, script).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
            fs::set_permissions(&program, mode).unwrap();
            let process = Process::start(&options(&program, None)).unwrap();
            let Next::Line(id) = process.next(LAST_OUTPUT) else {
                panic!("it prints the ID of its child")
            };
            let id = Pid::from_raw(id.parse().unwrap()).unwrap();
            assert!(is_running(id));
            let start = Instant::now();
            let how = process.end(Duration::from_secs(60));
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "leaves: {leaves}"
            );
            assert!(how.starts_with("exit code 0"), "{how}");
            if leaves {
                // Nobody can find it. It is one of this test, so it ends here.
                kill_process(id, Signal::KILL).unwrap();
                continue;
            }
            assert_eq!(how, "exit code 0: error");
            while is_running(id) {
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "it was not killed"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// Starts this test again with false keys, because a test cannot change its own
    /// environment.
    #[test]
    fn keys_of_the_api_do_not_reach_an_agent() {
        let _turn = take_turns();
        if env::var(KEYS[0]).is_err() {
            let mut again = Command::new(env::current_exe().unwrap());
            again.args([
                "--exact",
                "process::tests::keys_of_the_api_do_not_reach_an_agent",
            ]);
            again.envs(KEYS.map(|name| (name, "false-key")));
            again.envs([("CLAUDE_AUTO_BACKGROUND_TASKS", "1"), ("LC_ALL", "C")]);
            again.envs([("HTTPS_PROXY", "secret"), ("NO_PROXY", "example.org")]);
            let output = again.output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && text.contains("1 passed"),
                "{text}"
            );
            return;
        }
        // `env` would read our options, so a shell ignores them.
        let command = options(Path::new("/bin/sh"), None).command();
        let program = command
            .get_args()
            .position(|part| part == "/bin/sh")
            .unwrap();
        let before: Vec<_> = command
            .get_args()
            .take(program + 1)
            .map(OsString::from)
            .collect();
        let mut printer = Command::new(command.get_program());
        printer.args(before).args(["-c", "env"]).env_clear();
        let variables = command
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?)));
        printer.envs(variables);
        let output = printer.output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains("false-key"), "{text}");
        let mut names: Vec<_> = text
            .lines()
            .filter_map(|line| line.split('=').next())
            .collect();
        // The shell sets these itself.
        names.retain(|name| !["PWD", "SHLVL", "_", "OLDPWD"].contains(name));
        let set = command.get_envs().map(|(name, _)| name.to_str().unwrap());
        let mut set: Vec<_> = set.collect();
        names.sort();
        set.sort();
        assert_eq!(names, set);
        for line in [
            "LC_ALL=C",
            "NO_PROXY=example.org,127.0.0.1",
            "CLAUDE_CODE_PROMPT_CACHE_TTL=5m",
            "CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS=0",
            "CLAUDE_CODE_DISABLE_CLAUDE_MDS=1",
            "DISABLE_AUTOUPDATER=1",
        ] {
            assert!(
                text.lines().any(|l| l == line),
                "{line} is missing in {text}"
            );
        }
        assert!(!text.contains("CLAUDE_AUTO_BACKGROUND_TASKS"));
        assert!(set.contains(&"HTTPS_PROXY") && !set.contains(&"secret"));
        assert!(set.iter().all(|name| !KEYS.contains(name)));
    }
}
