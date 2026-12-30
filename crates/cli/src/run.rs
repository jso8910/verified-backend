//! `vb run selection`: lets agents write the rules of an ISA. It calls a real LLM.
use std::{collections::BTreeMap, path::Path, str::FromStr, time::Duration};

use harness::default_folder;
use model::TargetModel;
use runner::{Job, Open, Settings};

/// The name is a proposal, and only here.
pub const COMMAND: &str = "run";

pub fn usage() -> String {
    format!(
        "       vb {COMMAND} selection <isa> <run> [--continue]\n           \
         --claude <program> --claude-version <version> --model <name>\n           \
         --budget <weighted tokens> --entry-limit <weighted tokens> --agents <number>\n           \
         --group-size <entries> --attempts <number>\n           \
         --stuck-seconds <time> --stop-seconds <time> --seconds <limit for a proof>\n           \
         [--entries <entry>...]"
    )
}

/// The options after the name of the run. Each one is needed, except `--continue` and
/// `--entries`: the designer has not decided some of the values, and nobody should
/// start an LLM with a value that they did not see. Everything after `--entries` is an
/// entry.
pub struct Options {
    is_continued: bool,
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
                "--continue" => "",
                _ => rest.next().ok_or(format!("{name} needs a value"))?,
            };
            if values.insert(*name, value).is_some() {
                return Err(format!("{name} is there twice"));
            }
        }
        let is_continued = values.remove("--continue").is_some();
        let mut take = |name| values.remove(name).ok_or(format!("{name} is missing"));
        let open = Open {
            group_size: positive("--group-size", take("--group-size")?)?,
            stuck_after: seconds("--stuck-seconds", take("--stuck-seconds")?)?,
            attempts: positive("--attempts", take("--attempts")?)?,
            stop_time: seconds("--stop-seconds", take("--stop-seconds")?)?,
        };
        let mut settings = Settings::new(
            take("--claude")?.into(),
            take("--claude-version")?,
            take("--model")?,
            positive::<u64>("--budget", take("--budget")?)? as f64,
            positive::<u64>("--entry-limit", take("--entry-limit")?)? as f64,
            open,
        )?;
        settings.agents = positive("--agents", take("--agents")?)?;
        let proof_limit = seconds("--seconds", take("--seconds")?)?;
        if let Some(name) = values.keys().next() {
            return Err(format!("there is no option {name}"));
        }
        Ok(Self {
            is_continued,
            settings,
            proof_limit,
            entries,
        })
    }

    /// Returns the report when the run is finished. After an error, `--continue` goes on.
    pub fn run(self, model: &TargetModel, name: &str) -> Result<String, String> {
        let logs = default_folder()?;
        let job = Job {
            model,
            logs: &logs,
            name,
            // In git, so this command belongs in the main folder of the repository.
            rules: Path::new("rules"),
            harness: harness::Settings::new(self.proof_limit),
            settings: self.settings,
            entries: self.entries,
        };
        let outcome = match self.is_continued {
            true => job.resume(),
            false => job.start(),
        };
        outcome.map(|outcome| outcome.to_string())
    }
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
