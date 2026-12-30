//! One process of Claude Code: how it starts, what it prints and how it stops.
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Read},
    marker::PhantomData,
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread::{self, JoinHandle},
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process, kill_process_group};

/// Ends a process when the thread that started it ends. It is part of util-linux.
const SETPRIV: &str = "setpriv";
const DEATH_SIGNAL: &str = "--pdeathsig";

/// How much of the errors is kept, from the end.
const ERRORS: usize = 2000;

/// What the options of Claude Code depend on. Claude Code saves none of them, so a
/// session that continues gets all of them again.
pub struct Options<'a> {
    pub program: &'a Path,
    pub model: &'a str,
    pub system: &'a str,
    pub message: &'a str,
    /// The session to continue.
    pub session: Option<&'a str>,
    /// Has the key of the server.
    pub configuration: &'a Path,
    /// Where it runs. Nothing is there.
    pub folder: &'a Path,
    pub cache: CacheTime,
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

/// Their names. A value could be secret, such as the password of a proxy.
pub fn passed_names() -> Vec<String> {
    let names = passed().map(|(name, _)| name.to_string_lossy().into_owned());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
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
        command.args(["--model", self.model]);
        if let Some(session) = self.session {
            command.args(["--resume", session]);
        }
        command.current_dir(self.folder);
        // The key of the server must not go through a proxy.
        let old = ["NO_PROXY", "no_proxy"].map(|name| env::var(name).unwrap_or_default());
        let direct = [&old[0], &old[1], "127.0.0.1"];
        let direct: Vec<_> = direct.into_iter().filter(|part| !part.is_empty()).collect();
        let direct = direct.join(",");
        command.env_clear().envs(passed()).envs([
            ("NO_PROXY", &*direct),
            ("no_proxy", &*direct),
            // Claude Code waits for a rate limit by itself.
            ("CLAUDE_CODE_RETRY_WATCHDOG", "1"),
            // A long call of a tool never moves to the background, where its answer gets
            // lost. This needs CLAUDE_AUTO_BACKGROUND_TASKS too, which is not passed on.
            ("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0"),
            ("CLAUDE_CODE_PROMPT_CACHE_TTL", self.cache.name()),
            // No CLAUDE.md and no automatic memory.
            ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ]);
        command
    }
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

/// A process that is killed if nobody waits for it any more.
///
/// The system also kills it when the thread that started it ends, so it must stay in this
/// thread. The compiler checks this, because an `Rc` cannot go to another one.
pub struct Process {
    _stays_in_its_thread: PhantomData<Rc<()>>,
    child: Child,
    lines: Receiver<String>,
    errors: Option<JoinHandle<String>>,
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
        let mut command = options.command();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Ctrl-C stops the runner, and not the agents in the middle of it.
            .process_group(0);
        let child = command.spawn();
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
        let errors = thread::spawn(move || {
            let mut kept = vec![];
            let mut part = [0; 4096];
            while let Ok(count @ 1..) = errors.read(&mut part) {
                kept.extend_from_slice(&part[..count]);
                kept.drain(..kept.len().saturating_sub(ERRORS));
            }
            String::from_utf8_lossy(&kept).trim().to_owned()
        });
        Ok(Self {
            _stays_in_its_thread: PhantomData,
            child,
            lines,
            errors: Some(errors),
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

    pub fn kill(&self) {
        let _ = kill_process_group(self.id(), Signal::KILL);
    }

    /// The ID stays valid until this process is reaped, which only `end` and `drop` do.
    fn id(&self) -> Pid {
        Pid::from_child(&self.child)
    }

    /// How it ended, with the last errors that it printed. Kills it if it still runs
    /// after this time.
    pub fn end(mut self, wait: Duration) -> String {
        if wait.is_zero() {
            // Also what it may have started.
            self.kill();
        }
        let step = Duration::from_millis(10);
        let mut waited = Duration::ZERO;
        let status = loop {
            match self.child.try_wait() {
                Ok(None) if waited < wait => thread::sleep(step),
                Ok(Some(status)) => break Ok(status),
                _ => {
                    self.kill();
                    break self.child.wait();
                }
            }
            waited += step;
        };
        self.is_reaped = true;
        let errors = self.errors.take().and_then(|errors| errors.join().ok());
        let how = status.map_or_else(|error| error.to_string(), describe);
        match errors.filter(|errors| !errors.is_empty()) {
            Some(errors) => format!("{how}: {errors}"),
            None => how,
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.is_reaped {
            self.kill();
            let _ = self.child.wait();
        }
    }
}

fn describe(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (_, Some(signal)) => format!("killed by signal {signal}"),
        _ => status.to_string(),
    }
}

/// The version that `--version` prints.
pub fn version(program: &Path) -> Result<String, String> {
    let output = Command::new(program).arg("--version").output();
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
            system: "the system prompt",
            message: "the message",
            session,
            configuration: Path::new("/configuration.json"),
            folder: Path::new("/"),
            cache: CacheTime::FiveMinutes,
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
        ] {
            assert!(
                text.lines().any(|l| l == line),
                "{line} is missing in {text}"
            );
        }
        assert!(!text.contains("CLAUDE_AUTO_BACKGROUND_TASKS"));
        let passed = passed_names();
        assert!(passed.contains(&"HTTPS_PROXY".into()) && !passed.contains(&"secret".into()));
        assert!(passed.iter().all(|name| !KEYS.contains(&&**name)));
    }
}
