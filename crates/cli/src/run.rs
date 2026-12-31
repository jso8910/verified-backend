//! `vb run selection`: lets agents write the rules of an ISA. It calls a real LLM.
//! `vb run search`: only takes the rules that the search finds, without an LLM.
use std::{collections::BTreeMap, fs, num::NonZero, path::Path, str::FromStr, time::Duration};

use cli::versions;
use harness::{Compiler, LargerRules, Run, default_folder};
use model::TargetModel;
use runner::{Commit, Job, Open, Settings};

/// The command that starts or continues a run.
pub const COMMAND: &str = "run";

pub fn usage() -> String {
    format!(
        "       vb {COMMAND} selection <isa> <run> [--continue [--raise-budget-to N]]\n           \
         --claude <program> --claude-version <version> --model <name> --effort <{efforts}>\n           \
         --budget <weighted tokens> --entry-limit <weighted tokens> --agents <number>\n           \
         --group-size <entries> --attempts <number>\n           \
         --stuck-seconds <time> --stop-seconds <time> --seconds <limit for each way to prove a rule>\n           \
         [--without-search] [--only-required | --entries <entry>...]\n           {SEARCH}\n           Only the designer may use --raise-budget-to.\n       \
     vb {COMMAND} search <isa> <run> [--continue] [--seconds <limit for each proof>]\n           {SEARCH}",
        efforts = runner::Effort::NAMES.join("|"),
    )
}

/// In git, so these commands belong in the main folder of the repository.
const RULES: &str = "rules";

/// The options of the harness, for both commands.
const SEARCH: &str = "[--pattern-seconds <limit for all proofs of one pattern in the search>]\n           \
     [--larger-rules take | leave-out | <most rules for larger patterns that it takes unasked>]\n           \
     [--proofs-at-once <most rules that are proved at once at the start and the end>]";

/// The options and their values, which are empty for those in `flags`.
fn named<'a>(arguments: &[&'a str], flags: &[&str]) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut rest = arguments.iter();
    let mut values = BTreeMap::new();
    while let Some(name) = rest.next() {
        let value = match flags.contains(name) {
            true => "",
            false => rest.next().ok_or(format!("{name} needs a value"))?,
        };
        if values.insert(*name, value).is_some() {
            return Err(format!("{name} is there twice"));
        }
    }
    Ok(values)
}

/// An option that nobody took is one that does not exist.
fn no_more(values: &BTreeMap<&str, &str>) -> Result<(), String> {
    match values.keys().next() {
        Some(name) => Err(format!("there is no option {name}")),
        None => Ok(()),
    }
}

/// Takes the options of [`SEARCH`]. Without them, their defaults hold.
fn harness_settings(
    values: &mut BTreeMap<&str, &str>,
    proof_limit: Duration,
) -> Result<harness::Settings, String> {
    let mut settings = harness::Settings::new(proof_limit);
    if let Some(limit) = values.remove("--pattern-seconds") {
        settings.pattern_limit = seconds("--pattern-seconds", limit)?;
    }
    if let Some(value) = values.remove("--larger-rules") {
        settings.larger_rules = match value {
            "take" => LargerRules::Take,
            "leave-out" => LargerRules::LeaveOut,
            most => LargerRules::UpTo(most.parse().map_err(|_| {
                format!("--larger-rules must be take, leave-out or a whole number, and not {most}")
            })?),
        };
    }
    if let Some(most) = values.remove("--proofs-at-once") {
        settings.proofs_at_once = proofs_at_once(most)?;
    }
    Ok(settings)
}

/// Whether a run with only the search continues, and its settings.
pub fn search_options(options: &[&str]) -> Result<(bool, harness::Settings), String> {
    let mut values = named(options, &["--continue"])?;
    let is_continued = values.remove("--continue").is_some();
    let limit = values.remove("--seconds");
    let limit = limit.map_or(Ok(search::LIMIT), |limit| seconds("--seconds", limit))?;
    let settings = harness_settings(&mut values, limit)?;
    no_more(&values)?;
    Ok((is_continued, settings))
}

/// Starts or continues a run with only the search, and ends it for good. Returns its report,
/// which is also beside the log. After an error, `--continue` goes on.
pub fn search(
    model: &TargetModel,
    name: &str,
    (is_continued, settings): (bool, harness::Settings),
) -> Result<String, String> {
    let logs = default_folder()?;
    let limit = settings.proof_limit;
    let run = match is_continued {
        true => Run::resume(model, &logs, name, Path::new(RULES), settings)?,
        false => Run::start(model, &logs, name, settings)?,
    };
    let versions = versions(model).map_err(|error| error.to_string())?;
    run.finish_search(limit, Path::new(RULES), &versions)?;
    let report = run.search_report()?;
    let path = logs.join(name).join("report.txt");
    fs::write(&path, &report).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(report)
}

/// The options after the name of the run. Each one is needed, except `--continue`,
/// `--raise-budget-to`, `--without-search`, `--only-required`, `--entries` and those of
/// [`SEARCH`]: the designer has not decided some of the values, and nobody should start an
/// LLM with a value that they did not see.
/// Everything after `--entries` is an entry.
pub struct Options {
    is_continued: bool,
    raise_budget_to: Option<f64>,
    settings: Settings,
    harness: harness::Settings,
    entries: Option<Vec<String>>,
}

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let mut parts = arguments.splitn(2, |argument| *argument == "--entries");
        let rest = parts.next().unwrap_or_default();
        let entries = parts
            .next()
            .map(|names| names.iter().map(|&name| name.to_owned()));
        let entries: Option<Vec<_>> = entries.map(Iterator::collect);
        if entries.as_ref().is_some_and(Vec::is_empty) {
            return Err("--entries needs at least one entry".into());
        }
        let flags = ["--continue", "--only-required", "--without-search"];
        let mut values = named(rest, &flags)?;
        let is_continued = values.remove("--continue").is_some();
        let only_required = values.remove("--only-required").is_some();
        let without_search = values.remove("--without-search").is_some();
        if only_required && entries.is_some() {
            return Err("--only-required and --entries exclude each other".into());
        }
        let raise_budget_to = values
            .remove("--raise-budget-to")
            .map(|value| positive::<u64>("--raise-budget-to", value).map(|n| n as f64))
            .transpose()?;
        if raise_budget_to.is_some() && !is_continued {
            return Err("--raise-budget-to requires --continue".into());
        }
        let mut take = |name| values.remove(name).ok_or(format!("{name} is missing"));
        let open = Open {
            group_size: positive("--group-size", take("--group-size")?)?,
        };
        let mut settings = Settings::new(
            take("--claude")?.into(),
            take("--claude-version")?,
            take("--model")?,
            take("--effort")?.parse()?,
            positive::<u64>("--budget", take("--budget")?)? as f64,
            positive::<u64>("--entry-limit", take("--entry-limit")?)? as f64,
            open,
        )?;
        settings.stuck_after = seconds("--stuck-seconds", take("--stuck-seconds")?)?;
        settings.attempts = positive("--attempts", take("--attempts")?)?;
        settings.stop_time = seconds("--stop-seconds", take("--stop-seconds")?)?;
        settings.only_required = only_required;
        settings.search = !without_search;
        settings.agents = positive("--agents", take("--agents")?)?;
        settings.commit = built_from();
        let proof_limit = seconds("--seconds", take("--seconds")?)?;
        let harness = harness_settings(&mut values, proof_limit)?;
        no_more(&values)?;
        Ok(Self {
            is_continued,
            raise_budget_to,
            settings,
            harness,
            entries,
        })
    }

    /// Returns the report when the run is finished. After an error, `--continue` goes on.
    /// The number is that of the ELF files for this target.
    pub fn run(
        self,
        model: &TargetModel,
        machine_number: u16,
        name: &str,
    ) -> Result<String, String> {
        let logs = default_folder()?;
        let job = Job {
            model,
            logs: &logs,
            name,
            rules: Path::new(RULES),
            versions: versions(model).map_err(|error| error.to_string())?,
            harness: self.harness,
            settings: self.settings,
            entries: self.entries,
            compiler: Some(Compiler::of_run(&logs, name, machine_number)?),
        };
        let outcome = match self.is_continued {
            true => job.resume_with_budget(self.raise_budget_to),
            false => job.start(),
        };
        outcome.map(|outcome| outcome.to_string())
    }
}

/// `None` if the program was not built in a git checkout.
fn built_from() -> Option<Commit> {
    let hash = env!("VB_COMMIT");
    (!hash.is_empty()).then(|| Commit {
        hash: hash.into(),
        is_changed: env!("VB_IS_CHANGED") == "true",
    })
}

/// 0 would mean that nothing ever starts, or that everything is stuck at once.
fn positive<T: FromStr + PartialOrd + From<u8>>(name: &str, value: &str) -> Result<T, String> {
    let number = value.parse().ok().filter(|number| *number > T::from(0));
    number.ok_or(format!(
        "{name} must be a whole number above 0, and not {value}"
    ))
}

/// The value of `--proofs-at-once`.
fn proofs_at_once(value: &str) -> Result<NonZero<usize>, String> {
    let most = positive("--proofs-at-once", value)?;
    Ok(NonZero::new(most).expect("it is above 0"))
}

fn seconds(name: &str, value: &str) -> Result<Duration, String> {
    positive(name, value).map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_of(text: &str) -> Settings {
        let options = Options::parse(&text.split_whitespace().collect::<Vec<_>>());
        options.unwrap().settings
    }

    /// Every value is another one, so none can be in the wrong place.
    #[test]
    fn each_option_becomes_its_setting() {
        let text = "--claude c --claude-version 1.2 --model claude-haiku-5-5 --effort xhigh --budget 11 \
                    --entry-limit 12 --agents 13 --group-size 14 --attempts 15 \
                    --stuck-seconds 16 --stop-seconds 17 --seconds 18 --continue --raise-budget-to 19 --entries a --budget";
        let options = Options::parse(&text.split_whitespace().collect::<Vec<_>>()).unwrap();
        let settings = options.settings;
        assert_eq!((settings.budget, settings.entry_limit), (11.0, 12.0));
        assert_eq!((settings.agents, settings.open.group_size), (13, 14));
        assert_eq!(settings.attempts, 15);
        let times = [
            settings.stuck_after,
            settings.stop_time,
            options.harness.proof_limit,
        ];
        assert_eq!(times.map(|time| time.as_secs()), [16, 17, 18]);
        assert_eq!((settings.program, &*settings.version), ("c".into(), "1.2"));
        assert_eq!(settings.effort, runner::Effort::Xhigh);
        assert_eq!(settings.model, "claude-haiku-5-5");
        assert!(options.is_continued);
        assert_eq!(options.raise_budget_to, Some(19.0));
        // Without the options of the search, these are the decided values.
        let search = |options: &harness::Settings| (options.pattern_limit, options.larger_rules);
        let decided = (Duration::from_secs(600), LargerRules::UpTo(200));
        assert_eq!(search(&options.harness), decided);
        assert_eq!(search(&search_options(&[]).unwrap().1), decided);
        // Everything at the end is an entry.
        assert_eq!(options.entries.unwrap(), ["a", "--budget"]);
        assert!(!settings_of(text).only_required);
        assert!(settings_of(text).search);
        let (before, _) = text.split_once(" --entries").unwrap();
        let only_required = format!("{before} --only-required");
        assert!(settings_of(&only_required).only_required);
        assert!(settings_of(&only_required).search);
        let without_search = settings_of(&format!("--without-search {text}"));
        assert!(!without_search.search && !without_search.only_required);
        for (value, expected) in [
            ("take", LargerRules::Take),
            ("leave-out", LargerRules::LeaveOut),
            ("0", LargerRules::UpTo(0)),
        ] {
            let more = ["--larger-rules", value, "--pattern-seconds", "20"];
            let text = format!("{before} {}", more.join(" "));
            let options = Options::parse(&text.split_whitespace().collect::<Vec<_>>());
            let expected = (Duration::from_secs(20), expected);
            assert_eq!(search(&options.unwrap().harness), expected);
            assert_eq!(search(&search_options(&more).unwrap().1), expected);
        }
        let wrong = search_options(&["--larger-rules", "some"]).unwrap_err();
        assert!(
            wrong.contains("take, leave-out or a whole number"),
            "{wrong}"
        );
        // Q501
        let at_once = |harness: harness::Settings| harness.proofs_at_once.get();
        assert_eq!(at_once(options.harness), 16);
        assert_eq!(at_once(search_options(&[]).unwrap().1), 16);
        let more = ["--proofs-at-once", "3"];
        let text = format!("{before} {}", more.join(" "));
        let options = Options::parse(&text.split_whitespace().collect::<Vec<_>>());
        assert_eq!(at_once(options.unwrap().harness), 3);
        assert_eq!(at_once(search_options(&more).unwrap().1), 3);
        for wrong in ["0", "-1", "all", ""] {
            let error = search_options(&["--proofs-at-once", wrong]).unwrap_err();
            assert!(error.contains("a whole number above 0"), "{error}");
        }
        let both = format!("{only_required} --entries a");
        let both = Options::parse(&both.split_whitespace().collect::<Vec<_>>());
        assert!(both.err().unwrap().contains("exclude each other"));
    }
}
