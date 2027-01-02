//! `vb run optimization`: agents look for better rules than those of a finished run. It calls
//! a real LLM.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    num::NonZero,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    process,
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Error, Result as Checked};

use cli::{
    benchmark::{self, Group},
    targets,
    unseen::{Scope, require_public_text},
    versions,
};
use harness::{
    Beginning, Calculations, Compiler, Measuring, Optimization, Run, TakenRules, default_folder,
    folder_in, full_name, lines_in,
    log::{Event, Line, complete, parse},
    log_of,
};
use model::TargetModel;
use programs::{
    PROGRAMS, Tools, at,
    measure::{self, Arithmetic, List, Named, named},
    stem,
    suites::{Suite, lists::Target},
};
use runner::{
    Budget, Ended, Interrupts, Open, Optimizing, Settings, Stop, end_program, how_ended,
    optimize_until_end, report::optimization::OptimizationReport, try_start_rules,
};
use server::optimization::StartingRules;
use source_hash::Hash;

use super::run::{
    COMMAND, PROOFS_AT_ONCE, RULES, agent_settings, no_more, positive, proofs_at_once,
    raised_budget, seconds, take,
};

/// The visible half of the benchmark. [`benchmark::visible`] explains the format.
pub const VISIBLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/visible-half.txt");

/// The folder that `vb` was built from. The build of LLVM uses its files.
pub const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The source of the library functions of compiler-rt, in that of LLVM.
const BUILTINS: &str = "compiler-rt/lib/builtins";

/// What decides which LLVM is built, as it was when this program was built.
const LLVM: [(&str, &str); 5] = [
    ("llvm/revision", include_str!("../../../llvm/revision")),
    (
        "llvm/fixed.patch",
        include_str!("../../../llvm/fixed.patch"),
    ),
    (
        "scripts/fetch-llvm.sh",
        include_str!("../../../scripts/fetch-llvm.sh"),
    ),
    (
        "scripts/patch-llvm.sh",
        include_str!("../../../scripts/patch-llvm.sh"),
    ),
    (
        "scripts/build-llvm.sh",
        include_str!("../../../scripts/build-llvm.sh"),
    ),
];

/// Q395, Q401.6, Q421 and Q425. All are settings.
const UNFINISHED: usize = 2;
const NOTE_CHARACTERS: usize = 10_000;
const QUESTION_CHARACTERS: usize = 10_000;
const OPEN_QUESTIONS: usize = 5;
/// Q654. One is for a computer without enough memory for two.
const REMOVALS_AT_ONCE: usize = 2;
const MOST_REMOVALS_AT_ONCE: usize = 2;

/// Two options for [`harness::Optimization::try_start_rules`].
const REMOVALS: &str = "--removals-at-once";
const KEEP: &str = "--keep-start-rules";

/// For [`harness::Options::shows_shares`], and the same for `vb prompt optimization`.
pub const SHARES: &str = "--with-shares";

/// The option for [`harness::Settings::check_limit`].
const CHECK_SECONDS: &str = "--check-seconds";

pub fn usage() -> String {
    format!(
        "       vb {COMMAND} optimization <isa> <run>/<name>\n           \
         [--from <run>/<stopped optimization> | --continue [--raise-budget-to N]]\n           \
         [--search-again <the rule of the run that the prover refuses now>]\n           \
         [{KEEP}]\n           \
         [{SHARES}]\n           \
         [{REMOVALS} <1 or 2, usually {REMOVALS_AT_ONCE}>]\n           \
         --claude <program> --claude-version <version> --model <name> --effort <{efforts}>\n           \
         --budget <weighted tokens> --report-reserve <weighted tokens>\n           \
         --round-budget <weighted tokens that a new round needs>\n           \
         --area-limit <weighted tokens> --orchestrator-limit <weighted tokens>\n           \
         --rounds <number> --agents <number at once> --agents-per-round <number>\n           \
         --message-at <percent of its limit when an agent hears that it must finish>\n           \
         --attempts <number> --stuck-seconds <time> --stop-seconds <time>\n           \
         --seconds <limit for each way to prove a rule>\n           \
         [--unfinished <submissions of one agent, usually {UNFINISHED}>]\n           \
         [--note-characters <number, usually {NOTE_CHARACTERS}>]\n           \
         [--question-characters <number, usually {QUESTION_CHARACTERS}>]\n           \
         [--open-questions <of one agent to the orchestrator, usually {OPEN_QUESTIONS}>]\n           \
         {PROOFS_AT_ONCE}\n           \
         [{CHECK_SECONDS} <limit for what one check asks about all rules, usually 600>]\n           \
         Only the designer may use --raise-budget-to.\n       \
         vb {FINAL_RULES} <run>/<optimization whose work has ended>\n           \
         [--seconds <limit for each way to prove a rule, usually the last one of its log>]\n           \
         {PROOFS_AT_ONCE}\n       \
         vb {BETTER_RULES} <finished run>/<name for its new part> <finished run with a search>\n           \
         [--seconds <limit for each way to prove a rule, usually the last one of the run>]\n           \
         [--search-again <the rule of the run that the prover refuses now>]\n           \
         {PROOFS_AT_ONCE}\n           \
         Try it on a copy of the run first: if the prover refuses a rule, for example because\n           \
         --search-again is missing, the log of the run says so for good.",
        efforts = runner::Effort::NAMES.join("|"),
    )
}

/// Each option is needed, except for those with brackets in [`usage`], for the same reason as
/// for a run of the selection harness.
pub struct Options {
    run: String,
    name: String,
    is_continued: bool,
    /// A stopped optimization of the same run. This one starts with the rules that it accepted.
    from: Option<String>,
    /// The only rule of the run that the start may replace by a search.
    search_again: Option<String>,
    /// Whether the tool removes no rules before the agents begin.
    keeps_start_rules: bool,
    /// How many measurements run at once when it does.
    removals_at_once: NonZero<usize>,
    /// Whether agents see which share of the cycles each rule takes ("where the time goes").
    shows_shares: bool,
    /// Its limit of an entry is the one of an area.
    settings: Settings,
    harness: harness::Settings,
    unfinished: usize,
    note_characters: usize,
    question_characters: usize,
    open_questions: usize,
    numbers: Numbers,
}

/// What only the runner needs.
#[derive(Clone, Debug, PartialEq)]
struct Numbers {
    budget: Budget,
    raise_budget_to: Option<f64>,
    rounds: usize,
    agents_in_a_round: usize,
    orchestrator_limit: f64,
    /// Between 0 and 1.
    before_limit_share: f64,
}

impl Options {
    /// `place` is `RUN/NAME`.
    pub fn parse(place: &str, arguments: &[&str]) -> Result<Self, String> {
        let (run, name) = parts(place)?;
        let mut values = super::run::named(arguments, &["--continue", KEEP, SHARES])?;
        let is_continued = values.remove("--continue").is_some();
        let keeps_start_rules = values.remove(KEEP).is_some();
        let shows_shares = values.remove(SHARES).is_some();
        let from = match values.remove("--from").map(parts).transpose()? {
            // The log says where it started.
            Some(_) if is_continued => {
                return Err("--from and --continue exclude each other".into());
            }
            Some((other, _)) if other != run => {
                return Err(format!(
                    "--from needs an optimization of the same run {run}, and not of {other}"
                ));
            }
            from => from.map(|(_, name)| name.to_owned()),
        };
        let search_again = values.remove("--search-again").map(str::to_owned);
        if from.is_some() && search_again.is_some() {
            return Err("--from and --search-again exclude each other".into());
        }
        let raise_budget_to = raised_budget(&mut values, is_continued)?;
        // Only the selection harness has groups of entries.
        let settings = agent_settings(&mut values, "--area-limit", Open { group_size: 1 })?;
        let mut tokens = |name| {
            let number = positive::<u64>(name, take(&mut values, name)?)?;
            Ok::<_, String>(number as f64)
        };
        let budget = Budget {
            whole: settings.budget,
            reserve: tokens("--report-reserve")?,
            for_a_round: tokens("--round-budget")?,
        };
        let orchestrator_limit = tokens("--orchestrator-limit")?;
        if budget.reserve + budget.for_a_round > budget.whole {
            return Err("--budget is too small for --report-reserve and --round-budget".into());
        }
        let percent = "--message-at";
        let share: u8 = positive(percent, take(&mut values, percent)?)?;
        if share >= 100 {
            return Err(format!("{percent} must be below 100, and not {share}"));
        }
        let mut number = |name| positive(name, take(&mut values, name)?);
        let numbers = Numbers {
            budget,
            raise_budget_to,
            rounds: number("--rounds")?,
            agents_in_a_round: number("--agents-per-round")?,
            orchestrator_limit,
            before_limit_share: f64::from(share) / 100.0,
        };
        let limit = seconds("--seconds", take(&mut values, "--seconds")?)?;
        let mut harness = harness::Settings::new(limit);
        proofs_at_once(&mut values, &mut harness)?;
        if let Some(limit) = values.remove(CHECK_SECONDS) {
            harness.check_limit = seconds(CHECK_SECONDS, limit)?;
        }
        let mut usual = |name, usual| {
            let value = values.remove(name);
            value.map_or(Ok(usual), |value| positive(name, value))
        };
        let unfinished = usual("--unfinished", UNFINISHED)?;
        let note_characters = usual("--note-characters", NOTE_CHARACTERS)?;
        let question_characters = usual("--question-characters", QUESTION_CHARACTERS)?;
        let open_questions = usual("--open-questions", OPEN_QUESTIONS)?;
        let removals_at_once = usual(REMOVALS, REMOVALS_AT_ONCE)?;
        let removals_at_once = NonZero::new(removals_at_once)
            .filter(|number| number.get() <= MOST_REMOVALS_AT_ONCE)
            .ok_or_else(|| format!("{REMOVALS} must be 1 or 2, and not {removals_at_once}"))?;
        no_more(&values)?;
        Ok(Self {
            run: run.into(),
            name: name.into(),
            is_continued,
            from,
            search_again,
            keeps_start_rules,
            removals_at_once,
            shows_shares,
            settings,
            harness,
            unfinished,
            note_characters,
            question_characters,
            open_questions,
            numbers,
        })
    }

    /// Starts or continues the optimization, until all agents have ended, and gives the report.
    /// `visible` gives the visible half of the benchmark, and the number is that of the ELF
    /// files for this target. See [`with_calculations`] for the calculations.
    pub fn run<'m>(
        &self,
        (model, calculations): (&'m TargetModel<'m>, &Arc<Calculations<'m>>),
        machine_number: u16,
        visible: impl FnOnce() -> Result<Vec<Group<'static>>, String>,
    ) -> Result<String, String> {
        // Whatever refuses afterwards, the run must know of a contradiction.
        let names = (&*self.run, &*self.name);
        let logs = default_folder()?;
        let rules = Path::new(RULES);
        let beginning = match self.is_continued {
            true => Beginning::Continue,
            false => Beginning::Start {
                from: self.from.as_deref(),
            },
        };
        for problem in Optimization::tell_run(model, &logs, names, rules, beginning)? {
            eprintln!("{problem}");
        }
        if let Some(rule) = self.search_again.as_ref().filter(|_| !self.is_continued) {
            Optimization::has_rule(model, &logs, &self.run, rule)?;
        }
        if let Some(report) = self.end_again(model, (&logs, rules))? {
            return Ok(report);
        }
        let visible = visible()?;
        let interrupts = Interrupts::listen()?;
        interrupts.end_at_second(|| {
            // Everything else takes much longer.
            self.settings.check_client(&interrupts)?;
            let model = (model, calculations);
            self.work(model, machine_number, (&logs, rules), &visible, &interrupts)
        })
    }

    /// If nobody works on it any more, only completes its files, without anything that agents
    /// need, and gives the report again.
    fn end_again(
        &self,
        model: &TargetModel,
        (logs, finished): (&Path, &Path),
    ) -> Result<Option<String>, String> {
        let (run, name) = (&*self.run, &*self.name);
        if !self.is_continued
            || how_ended(&lines_in(&folder_in(logs, run, name)?)?) != Ok(Ended::Finished)
        {
            return Ok(None);
        }
        if self.numbers.raise_budget_to.is_some() {
            return Err("only a run stopped by its budget can use --raise-budget-to".into());
        }
        let settings = self.harness.clone();
        write_rules(model, (logs, finished), (run, name), settings).map(Some)
    }

    /// `logs` is the folder of all runs, and `finished` the one with their files.
    fn work<'m>(
        &self,
        (model, calculations): (&'m TargetModel<'m>, &Arc<Calculations<'m>>),
        machine_number: u16,
        (logs, finished): (&Path, &Path),
        visible: &[Group],
        interrupts: &Interrupts,
    ) -> Result<String, String> {
        same_llvm(Path::new(ROOT))?;
        // Before the programs, which take a while.
        log_of(logs, &self.run)?;
        // No run can have a point in its name, so this build is never that of a run.
        let build = format!("{}.{}", self.run, self.name);
        let compiler = Compiler::of_run(logs, &build, machine_number)?;
        let folder = format!("{}.programs-{}", self.name, process::id());
        let folder = logs.join(&self.run).join(folder);
        let own = programs::programs()?;
        let list = programs_of(model, visible, &own, &folder);
        let removed = fs::remove_dir_all(&folder);
        let (list, left_out) = list?;
        removed.map_err(|error| at(&folder, error))?;
        for why in &left_out {
            eprintln!("not measured: {why}");
        }
        let measuring = Measuring {
            compiler,
            list,
            left_out,
        };
        let model = (model, calculations);
        self.let_agents_work(model, (logs, finished), &measuring, interrupts)
    }

    /// Checks everything, and starts or continues without any agent.
    fn open<'m>(
        &self,
        model: &'m TargetModel<'m>,
        (logs, finished): (&Path, &Path),
        measuring: Measuring,
        is_continued: bool,
    ) -> Result<Optimization<'m>, String> {
        let options = harness::Options {
            versions: measured_versions(model, &measuring)?,
            has_areas: true,
            search_again: self.search_again.clone(),
            unfinished: self.unfinished,
            note_characters: self.note_characters,
            question_characters: self.question_characters,
            open_questions: self.open_questions,
            measuring: Some(measuring),
            keeps_start_rules: self.keeps_start_rules,
            shows_shares: self.shows_shares,
        };
        let (run, name, settings) = (&*self.run, &*self.name, self.harness.clone());
        match &self.from {
            _ if is_continued => {
                Optimization::resume(model, logs, (run, name), finished, settings, options)
            }
            Some(from) => {
                let names = (run, &**from, name);
                Optimization::start_after(model, logs, names, finished, settings, options)
            }
            None => Optimization::start(model, logs, (run, name), finished, settings, options),
        }
    }

    /// The report is for a run that has its final report. After any other stop, there is an
    /// error, and the run can continue.
    fn let_agents_work<'m>(
        &self,
        (model, calculations): (&'m TargetModel<'m>, &Arc<Calculations<'m>>),
        folders: (&Path, &Path),
        measuring: &Measuring,
        interrupts: &Interrupts,
    ) -> Result<String, String> {
        let open = |is_continued| {
            let mut run = self.open(model, folders, measuring.clone(), is_continued)?;
            run.calculate_with(calculations);
            Ok::<_, String>(run)
        };
        let run = open(self.is_continued)?;
        if let Some(Event::Optimizes(start)) =
            lines_in(run.folder())?.first().map(|line| &line.event)
            && let Some(again) = &start.searched_again
        {
            eprintln!("{}", again.summary(&self.run));
        }
        // Without an LLM and the budget. Afterwards, it has nothing to do any more.
        try_start_rules(&run, self.removals_at_once, interrupts).map_err(Stop::reason)?;
        // This also checks that the settings fit those that agents have worked with.
        let (run, ended) = optimize_until_end(
            run,
            || open(true),
            &self.settings,
            &self.numbers.optimizing(starting(folders.0, &self.run)?),
            interrupts,
        )?;
        let ended = match ended {
            Ok(()) => Ended::Finished,
            Err(Stop::BudgetUsed) => Ended::BudgetUsed,
            Err(stop) => return Err(stop.reason()),
        };
        write_files(&run, ended, folders.1)?;
        report_of(&run, &self.name)
    }
}

/// Q575: after a used budget, it can still go on, and then replaces the files.
fn write_files(run: &Optimization, ended: Ended, finished: &Path) -> Result<(), String> {
    let versions = versions(run.model()).map_err(|error| error.to_string())?;
    // The report says whether rules are missing.
    match ended {
        Ended::Finished => run.finish(finished, &versions)?,
        Ended::BudgetUsed => run.write_unfinished(finished, &versions)?,
    };
    for problem in run.not_told() {
        eprintln!("{problem}");
    }
    Ok(())
}

fn report_of(run: &Optimization, name: &str) -> Result<String, String> {
    let lines = lines_in(run.folder())?;
    Ok(OptimizationReport::new(name, &lines)?.to_string())
}

/// Writes the rules of an optimization on which nobody works any more, and gives its report.
/// Nobody needs an LLM, a compiler or programs for it. The caller has shown what
/// [`Optimization::tell_run`] says.
fn write_rules(
    model: &TargetModel,
    (logs, finished): (&Path, &Path),
    names: (&str, &str),
    settings: harness::Settings,
) -> Result<String, String> {
    let mut ended = None;
    let run = Optimization::reopen_at_end(model, logs, names, finished, settings, |lines| {
        ended = Some(how_ended(lines)?);
        Ok(())
    })?;
    let ended = ended.ok_or("nobody has looked at how it ended")?;
    write_files(&run, ended, finished)?;
    report_of(&run, names.1)
}

/// The command for optimizations from before they wrote their rules, and for those that were
/// stopped while they did (Q576).
pub const FINAL_RULES: &str = "final-rules";

/// `vb final-rules`: what it needs before the model of the ISA.
pub struct FinalRules {
    run: String,
    name: String,
    has_limit: bool,
    settings: harness::Settings,
}

impl FinalRules {
    /// `place` is `RUN/NAME`.
    pub fn parse(place: &str, arguments: &[&str]) -> Result<Self, String> {
        Self::from_values(place, super::run::named(arguments, &[])?)
    }

    fn from_values(place: &str, mut values: BTreeMap<&str, &str>) -> Result<Self, String> {
        let (run, name) = parts(place)?;
        let limit = values.remove("--seconds");
        let limit = limit.map(|limit| seconds("--seconds", limit)).transpose()?;
        let mut settings = harness::Settings::new(limit.unwrap_or_default());
        proofs_at_once(&mut values, &mut settings)?;
        no_more(&values)?;
        Ok(Self {
            run: run.into(),
            name: name.into(),
            has_limit: limit.is_some(),
            settings,
        })
    }

    /// The ISA, from the log. Without `--seconds`, this also takes the last limit for proofs in
    /// it. `logs` is the folder of all runs.
    pub fn read_log(&mut self, scope: &Scope, logs: &Path) -> Checked<String> {
        let name = full_name(&self.run, &self.name);
        self.read_log_of(scope, logs, &name)
    }

    fn read_log_of(&mut self, scope: &Scope, logs: &Path, name: &str) -> Checked<String> {
        let lines = public_lines(scope, logs, name)?;
        if !self.has_limit {
            let last = lines.iter().rev().find_map(|line| match &line.event {
                Event::Continued { proof_seconds, .. } | Event::Started { proof_seconds, .. } => {
                    Some(*proof_seconds)
                }
                Event::BetterRules(better) => Some(better.proof_seconds),
                Event::Optimizes(start) => Some(start.proof_seconds),
                _ => None,
            });
            let last = last.and_then(|limit| Duration::try_from_secs_f64(limit).ok());
            self.settings.proof_limit =
                last.ok_or_else(|| Error::msg("the log has no limit for proofs: use --seconds"))?;
        }
        let isa = runner::breakdown::isa(&lines).map_err(Error::msg)?;
        Ok(isa.to_owned())
    }

    pub fn write(
        self,
        model: &TargetModel,
        (logs, finished): (&Path, &Path),
    ) -> Result<String, String> {
        let names = (&*self.run, &*self.name);
        for problem in Optimization::tell_run(model, logs, names, finished, Beginning::Continue)? {
            eprintln!("{problem}");
        }
        write_rules(model, (logs, finished), names, self.settings)
    }
}

/// The lines of a log that everybody may see.
fn public_lines(scope: &Scope, logs: &Path, name: &str) -> Checked<Vec<Line>> {
    let log = scope.read(log_of(logs, name).map_err(Error::msg)?)?;
    // Before anything else, because an error about a line can quote it.
    require_public_text(log.lines().next().unwrap_or_default())?;
    parse(complete(log.as_bytes())).map_err(Error::msg)
}

/// The command that gives a finished run the better rules of a new search without an LLM.
pub const BETTER_RULES: &str = "better-rules";

/// `vb better-rules`: what it needs before the model of the ISA.
pub struct BetterRules {
    /// The run, and the name of its new part.
    part: FinalRules,
    search: String,
    /// A rule of the run that the prover refuses now.
    search_again: Option<String>,
}

impl BetterRules {
    /// `place` is `RUN/PART`.
    pub fn parse(place: &str, search: &str, arguments: &[&str]) -> Result<Self, String> {
        let mut values = super::run::named(arguments, &[])?;
        let search_again = values.remove("--search-again").map(str::to_owned);
        Ok(Self {
            part: FinalRules::from_values(place, values)?,
            search: search.into(),
            search_again,
        })
    }

    /// As [`FinalRules::read_log`], from the log of the run.
    pub fn read_log(&mut self, scope: &Scope, logs: &Path) -> Checked<String> {
        // The harness reads it later, and its errors can quote it too.
        public_lines(scope, logs, &self.search)?;
        let run = self.part.run.clone();
        self.part.read_log_of(scope, logs, &run)
    }

    pub fn take(
        self,
        model: &TargetModel,
        (logs, finished): (&Path, &Path),
    ) -> Result<String, String> {
        let Self {
            part,
            search,
            search_again,
        } = self;
        let names = (&*part.run, &*part.name);
        let versions = versions(model).map_err(|error| error.to_string())?;
        let taken = Run::take_better_rules(
            model,
            logs,
            names,
            (&search, search_again.as_deref()),
            finished,
            part.settings,
            &versions,
        )?;
        for problem in &taken.problems {
            eprintln!("{problem}");
        }
        Ok(text_of(&taken, names, &search))
    }
}

fn text_of(taken: &TakenRules, (run, part): (&str, &str), search: &str) -> String {
    let mut lines = vec![];
    match &taken.better {
        None => lines.push(format!(
            "The search {search} has no better rule for the run {run} that can be \
             used wherever the old one can, so nothing was written."
        )),
        Some(better) => {
            lines.push(match taken.was_there {
                true => {
                    format!("The run {run} had the better rules of the search {search} already:")
                }
                false => format!("The run {run} has the better rules of the search {search} now:"),
            });
            if let Some(again) = &better.searched_again {
                lines.push(format!(
                    "- `{}` instead of `{}`, which the prover refuses now: {}",
                    again.new_name, again.old_name, again.reason
                ));
            }
            for one in &better.replaced {
                let (old, new, costs) = (&one.old_name, &one.new_name, &one.costs);
                lines.push(format!("- `{new}` instead of `{old}`. {costs}"));
            }
            let origin = full_name(run, part);
            lines.push(format!("The origin of the new rules is `search:{origin}`."));
            if !better.never_used.is_empty() {
                lines.push("The compiler never uses these rules any more:".into());
            }
            let never_used = better.never_used.iter();
            lines.extend(never_used.map(|warning| format!("- {warning}")));
        }
    }
    if !taken.not_compared.is_empty() {
        lines.push("Not compared, so the old rules stay:".into());
    }
    let not_compared = taken.not_compared.iter();
    lines.extend(not_compared.map(|reason| format!("- {reason}")));
    lines.join("\n") + "\n"
}

/// Calls `work` with what calculates for the checks of an optimization. It must write its result
/// itself, and close everything: if a calculation that a check has given up still goes on
/// afterwards, nobody can end it, so this ends the whole program, as `main` would.
pub fn with_calculations(
    model: &TargetModel,
    work: impl for<'m> FnOnce(&'m TargetModel<'m>, &Arc<Calculations<'m>>) -> Checked<()>,
) -> Checked<()> {
    thread::scope(|scope| {
        let calculations = Calculations::new(|job| drop(scope.spawn(job)));
        // The scope would wait for the calculations after a panic too.
        let result = catch_unwind(AssertUnwindSafe(|| work(model, &calculations)));
        if calculations.given_up() > 0 {
            let code = match result {
                Ok(Ok(())) => 0,
                Ok(Err(error)) => {
                    let _ = writeln!(io::stderr(), "Error: {error:?}");
                    1
                }
                // Its message is written. This is the code of Rust.
                Err(_) => 101,
            };
            let _ = io::stdout().flush();
            end_program(code);
        }
        result.unwrap_or_else(|panic| resume_unwind(panic))
    })
}

impl Numbers {
    fn optimizing(&self, starting: StartingRules) -> Optimizing {
        Optimizing {
            budget: self.budget,
            rounds: self.rounds,
            agents_in_a_round: self.agents_in_a_round,
            orchestrator_limit: self.orchestrator_limit,
            before_limit_share: self.before_limit_share,
            raise_budget_to: self.raise_budget_to,
            starting,
        }
    }
}

/// Whether the finished run searched before its agents started. Agents hear it.
fn starting(logs: &Path, run: &str) -> Result<StartingRules, String> {
    let lines = lines_in(&logs.join(run))?;
    let mut events = lines.iter().map(|line| &line.event);
    Ok(
        match events.any(|event| matches!(event, Event::Searched(_))) {
            true => StartingRules::WithSearch,
            false => StartingRules::WithoutSearch,
        },
    )
}

fn parts(place: &str) -> Result<(&str, &str), String> {
    let parts = place.split_once('/');
    let (run, name) =
        parts.ok_or_else(|| format!("an optimization is named <run>/<name>, and not {place}"))?;
    // Before anything uses it as a folder.
    folder_in(Path::new(""), run, name)?;
    Ok((run, name))
}

/// The groups of the benchmark that agents may see. `path` is [`VISIBLE`], except in tests.
pub fn visible_programs(path: &Path) -> Result<Vec<Group<'static>>, String> {
    let explain = |error: String| {
        format!(
            "{}: {error}. Without the list of the visible half of the benchmark, no optimization \
             starts",
            path.display()
        )
    };
    let names = fs::read_to_string(path).map_err(|error| explain(error.to_string()))?;
    benchmark::visible(benchmark::LIST, &names).map_err(explain)
}

/// The visible programs in their groups, and `own`, which are files in `tests/c`. Also why some
/// of them cannot be measured on this ISA. `folder` is only for the programs that must print the
/// same as on this machine, and has their names.
pub fn programs_of(
    model: &TargetModel,
    visible: &[Group],
    own: &[PathBuf],
    folder: &Path,
) -> Result<(List, Vec<String>), String> {
    let grouped = visible.iter().flat_map(|group| &group.programs);
    let grouped = grouped.map(|program| (program.suite, program.name));
    let own = own.iter().map(|file| (Suite::C.name(), stem(file)));
    let names: Vec<_> = grouped.chain(own).collect();
    let isas: Vec<_> = targets().into_iter().map(|(isa, _)| isa.name).collect();
    let target = Target {
        isa: &model.machine.name,
        isas: &isas,
        machine: model.machine,
        abi: model.abi,
    };
    // Nothing is compiled for the target.
    let tools = Tools::new(Default::default(), String::new(), folder.to_owned())?;
    let mut found = named(&names, &target, &tools)?.into_iter();
    let mut left_out = vec![];
    // With the names for the log, or as they are.
    let mut next = |count: usize, names: &[String]| {
        let mut programs = vec![];
        for (index, named) in found.by_ref().take(count).enumerate() {
            match named {
                Named::Program(mut program) => {
                    if let Some(name) = names.get(index) {
                        program.name.clone_from(name);
                    }
                    programs.push(program);
                }
                Named::LeftOut(why) => left_out.push(why),
            }
        }
        programs
    };
    let groups = visible.iter().map(|group| measure::Group {
        name: group.name.into(),
        arithmetic: group.arithmetic,
        programs: next(group.programs.len(), &names_in(group)),
    });
    let mut groups: Vec<_> = groups.collect();
    // Without any program, a group has no mean.
    groups.retain(|group| !group.programs.is_empty());
    let others = next(usize::MAX, &[]);
    Ok((List { groups, others }, left_out))
}

/// The name of each program in this group for the log and the report. If the group has a name
/// twice, it gets its suite (Q464). Whether one of them can be measured does not matter, so
/// that each ISA has the same names.
fn names_in(group: &Group) -> Vec<String> {
    let programs = group.programs.iter();
    let names = programs.map(|program| {
        let same = group.programs.iter();
        let same = same.filter(|other| other.name == program.name);
        match same.count() {
            1 => program.name.to_owned(),
            _ => format!("{} ({})", program.name, program.suite),
        }
    });
    names.collect()
}

/// LLVM is built from what is in the folder now, but the log has the version from when this
/// program was built. Somebody can still change a file later, while this runs.
pub fn same_llvm(root: &Path) -> Result<(), String> {
    for (name, text) in LLVM {
        let file = root.join(name);
        let now = fs::read(&file).map_err(|error| at(&file, error))?;
        if now != text.as_bytes() {
            return Err(format!(
                "{name} has changed since vb was built. Build vb again, so that the log names \
                 the right version of LLVM"
            ));
        }
    }
    Ok(())
}

/// Everything that can change a measurement, by its name. An optimization never continues with
/// another version (Q454).
fn measured_versions(
    model: &TargetModel,
    Measuring { compiler, list, .. }: &Measuring,
) -> Result<BTreeMap<String, String>, String> {
    // The patch and its script do not cover this folder.
    let builtins = source_hash::hash(&compiler.source, &[BUILTINS.into()]);
    let builtins = builtins.map_err(|error| {
        format!(
            "{}. If LLVM's source is missing, scripts/fetch-llvm.sh downloads it",
            at(&compiler.source.join(BUILTINS), error)
        )
    })?;
    let of = |parts: &[&str]| {
        let mut hash = Hash::default();
        parts.iter().for_each(|part| hash.add(part.as_bytes()));
        hash.text()
    };
    let isa = versions(model).map_err(|error| error.to_string())?;
    let debug_assertions = if cfg!(debug_assertions) {
        "with"
    } else {
        "without"
    };
    let all = [
        (
            "the generated compiler",
            // How the harness compiles the library functions is in one of its files.
            of(&[
                env!("VB_GENERATOR"),
                include_str!("../../harness/src/compiler.rs"),
            ]),
        ),
        (
            "LLVM",
            of(&LLVM
                .map(|(_, text)| text)
                .into_iter()
                .chain([&*builtins])
                .collect::<Vec<_>>()),
        ),
        (
            "the simulator",
            of(&[env!("VB_SIMULATOR"), debug_assertions]),
        ),
        ("the ISA with its costs", of(&[&isa.isa, &isa.abi])),
        ("the programs", version_of_programs(list)?),
    ];
    let all = all.map(|(what, version)| (what.to_owned(), version));
    Ok(all.into())
}

/// Our own folders count as a whole, because they also have headers and lists. Of what is
/// downloaded, the revisions and the C files count.
fn version_of_programs(list: &List) -> Result<String, String> {
    let tests = Path::new(PROGRAMS).parent().expect("it is in tests/");
    let folders = ["c", "libc", "embench", "tacle-bench", "device-libraries"];
    let ours = source_hash::hash(tests, &folders.map(Into::into));
    let mut hash = Hash::default();
    hash.add(ours.map_err(|error| at(tests, error))?.as_bytes());
    hash.add(include_bytes!("../../../scripts/fetch-programs.sh"));
    // Which mean a group belongs to.
    for group in &list.groups {
        hash.add(group.name.as_bytes());
        hash.add(match group.arithmetic {
            Arithmetic::Integer => b"integer",
            Arithmetic::FloatingPoint => b"floating point",
        });
        hash.add(&group.programs.len().to_le_bytes());
    }
    let grouped = list.groups.iter().flat_map(|group| &group.programs);
    for program in grouped.chain(&list.others) {
        hash.add(program.name.as_bytes());
        for file in &program.files {
            hash.add(&fs::read(file).map_err(|error| at(file, error))?);
        }
        let expected = program.expected.as_ref().map_err(Clone::clone)?;
        hash.add(expected);
    }
    Ok(hash.text())
}

#[cfg(test)]
#[path = "optimization/tests.rs"]
mod tests;
