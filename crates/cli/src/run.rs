//! `vb run selection`: lets agents write the rules of an ISA. It calls a real LLM.
//! `vb run search`: only takes the rules that the search finds, without an LLM.
use std::{collections::BTreeMap, fs, path::Path, str::FromStr, time::Duration};

use cli::versions;
use harness::{Compiler, Run, default_folder};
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
         [--without-search] [--only-required | --entries <entry>...]\n           Only the designer may use --raise-budget-to.\n       \
     vb {COMMAND} search <isa> <run> [--continue] [--seconds <limit for each proof>]",
        efforts = runner::Effort::NAMES.join("|"),
    )
}

/// In git, so these commands belong in the main folder of the repository.
const RULES: &str = "rules";

/// Whether a run with only the search continues, and the time limit for each proof.
pub fn search_options(options: &[&str]) -> Result<(bool, Duration), String> {
    let (is_continued, rest) = match options {
        ["--continue", rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let limit = match rest {
        [] => search::LIMIT,
        ["--seconds", limit] => seconds("--seconds", limit)?,
        _ => return Err(format!("wrong options: {}", rest.join(" "))),
    };
    Ok((is_continued, limit))
}

/// Starts or continues a run with only the search, and ends it for good. Returns its report,
/// which is also beside the log. After an error, `--continue` goes on.
pub fn search(
    model: &TargetModel,
    name: &str,
    (is_continued, limit): (bool, Duration),
) -> Result<String, String> {
    let logs = default_folder()?;
    let settings = harness::Settings::new(limit);
    let run = match is_continued {
        true => Run::resume(model, &logs, name, settings)?,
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
/// `--raise-budget-to`, `--without-search`, `--only-required` and `--entries`: the designer has not decided some
/// of the values, and nobody should start an LLM with a value that they did not see.
/// Everything after `--entries` is an entry.
pub struct Options {
    is_continued: bool,
    raise_budget_to: Option<f64>,
    settings: Settings,
    proof_limit: Duration,
    entries: Option<Vec<String>>,
}

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let mut parts = arguments.splitn(2, |argument| *argument == "--entries");
        let mut rest = parts.next().unwrap_or_default().iter();
        let entries = parts
            .next()
            .map(|names| names.iter().map(|&name| name.to_owned()));
        let entries: Option<Vec<_>> = entries.map(Iterator::collect);
        if entries.as_ref().is_some_and(Vec::is_empty) {
            return Err("--entries needs at least one entry".into());
        }
        let mut values = BTreeMap::new();
        while let Some(name) = rest.next() {
            let value = match *name {
                "--continue" | "--only-required" | "--without-search" => "",
                _ => rest.next().ok_or(format!("{name} needs a value"))?,
            };
            if values.insert(*name, value).is_some() {
                return Err(format!("{name} is there twice"));
            }
        }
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
        if let Some(name) = values.keys().next() {
            return Err(format!("there is no option {name}"));
        }
        Ok(Self {
            is_continued,
            raise_budget_to,
            settings,
            proof_limit,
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
            harness: harness::Settings::new(self.proof_limit),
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
            options.proof_limit,
        ];
        assert_eq!(times.map(|time| time.as_secs()), [16, 17, 18]);
        assert_eq!((settings.program, &*settings.version), ("c".into(), "1.2"));
        assert_eq!(settings.effort, runner::Effort::Xhigh);
        assert_eq!(settings.model, "claude-haiku-5-5");
        assert!(options.is_continued);
        assert_eq!(options.raise_budget_to, Some(19.0));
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
        let both = format!("{only_required} --entries a");
        let both = Options::parse(&both.split_whitespace().collect::<Vec<_>>());
        assert!(both.err().unwrap().contains("exclude each other"));
    }
}
