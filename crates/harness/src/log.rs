//! The log of a run: one line of JSON for each event, in one file.
//!
//! It is also the only state of a run on disk. A change of the rules is one line,
//! so it is there completely or not at all, whenever the program is killed.
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    proved::{Change, NotProved},
    tools::Call,
};

const FILE: &str = "log.jsonl";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Line {
    /// Counts from 0. A call is known by the number of its line.
    pub number: u64,
    /// Since 1970.
    pub milliseconds: u64,
    pub event: Event,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Started {
        isa: String,
        proof_seconds: f64,
        /// For each question to the solver about the work list.
        question_seconds: f64,
    },
    /// The program started again, and proved all rules again.
    Continued {
        proof_seconds: f64,
        question_seconds: f64,
    },
    /// From now on, the agent works on exactly these entries of the work list.
    Assigned {
        agent: String,
        entries: Vec<String>,
    },
    Called {
        agent: String,
        call: Call,
    },
    /// A call that is not one of a tool, word for word.
    Malformed {
        agent: String,
        tool: String,
        arguments: Value,
        /// What the agent got.
        error: String,
        refused: BTreeSet<Reason>,
    },
    /// A call that is over one of the limits of the run. Its text is not here, because it
    /// could be huge.
    Refused {
        agent: String,
        tool: String,
        /// What the agent got.
        error: String,
        refused: BTreeSet<Reason>,
    },
    /// The rules changed. Only [`crate::proved`] writes this.
    Changed(Change),
    /// A proved rule turned out to be wrong. The run never continues after this.
    Contradicted {
        reason: String,
    },
    /// The rules are in the folder of finished runs, and do not change any more.
    Finished,
    Answered {
        /// The line of the call.
        call: u64,
        /// What the agent got.
        answer: Result<Value, String>,
        milliseconds: u64,
        proofs: Vec<Proof>,
        /// Why the rules did not change. Empty if they did, and for a tool that never
        /// changes them.
        refused: BTreeSet<Reason>,
    },
}

/// Why `submit_rule` or `remove_rule` changed nothing. The answer says it in words, and
/// this is for counting. One call can have several reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Nobody can read the arguments of the call.
    Arguments,
    /// The call is over one of the limits of the run.
    Limit,
    /// Nobody can read the rules, one of them does not fit the ISA, or there is none.
    Format,
    /// [`NotProved::Wrong`].
    Wrong,
    /// [`NotProved::Unknown`]: usually, the time was not enough.
    Unknown,
    /// [`NotProved::Unsupported`].
    Unsupported,
    /// [`NotProved::Error`].
    ProofError,
    /// A rule needs a copy of a register, and no rule makes one that fits.
    MissingCopy,
    /// `vb generate` refuses the rules together for another reason.
    RuleSet,
    /// The solver did not say in time what the rules cover together. This says nothing
    /// about them.
    NoAnswer,
    /// An entry would break.
    Breaks,
    /// A covered entry would be open or undecided.
    Uncovers,
    /// The name of a new rule is taken, or a rule is replaced twice.
    Names,
    /// The rule is for none of the entries of the agent.
    NotYours,
    /// There is no rule with the name of a replaced or removed one.
    NoSuchRule,
    /// The replaced or removed rule has changed.
    Outdated,
    /// The run has ended.
    Ended,
    /// The tool failed or crashed.
    ToolFailed,
    /// The program was stopped in the middle of the call.
    Stopped,
}

impl From<&NotProved> for Reason {
    fn from(why: &NotProved) -> Self {
        match why {
            NotProved::Wrong(_) => Self::Wrong,
            NotProved::Unknown(_) => Self::Unknown,
            NotProved::Unsupported(_) => Self::Unsupported,
            NotProved::Error(_) => Self::ProofError,
        }
    }
}

/// What only the log says about a call.
#[derive(Default)]
pub struct Notes {
    pub proofs: Vec<Proof>,
    pub refused: BTreeSet<Reason>,
}

/// What only the log says about a proof. An agent must not see the time, because it
/// would show whether an answer was stored.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Proof {
    pub rule: String,
    pub milliseconds: u64,
    /// What the random inputs showed.
    pub tested: String,
    /// The steps and facts of the proof helper (B11). No agent may ever see them, so
    /// they must not go anywhere else. An answer only says that there are some.
    #[serde(default)]
    pub hidden_steps: Vec<String>,
}

pub struct Log {
    file: File,
    next: u64,
    /// Nobody knows what is in the file after an error.
    is_broken: bool,
}

impl Log {
    /// Opens the log of a run, or creates an empty one, and returns its lines. Only one
    /// program at a time can have it open.
    ///
    /// The last line can be incomplete if the program was killed. Nobody got an answer
    /// that depends on it, so it is removed.
    pub fn open(folder: &Path) -> Result<(Self, Vec<Line>), String> {
        let path = folder.join(FILE);
        let explain = |error| format!("{}: {error}", path.display());
        fs::create_dir_all(folder).map_err(explain)?;
        let options = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path);
        let mut file = options.map_err(explain)?;
        file.try_lock().map_err(|error| {
            format!("{}: another program uses this run: {error}", path.display())
        })?;
        let mut bytes = vec![];
        file.read_to_end(&mut bytes).map_err(explain)?;
        let complete = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |i| i + 1);
        if complete < bytes.len() {
            file.set_len(complete as u64).map_err(explain)?;
        }
        let mut lines: Vec<Line> = vec![];
        for (number, line) in (0..).zip(bytes[..complete].split_inclusive(|byte| *byte == b'\n')) {
            let damaged = |what: String| format!("{}: line {}: {what}", path.display(), number + 1);
            let line: Line = serde_json::from_slice(line).map_err(|e| damaged(e.to_string()))?;
            if line.number != number {
                return Err(damaged("a line is missing or was added".into()));
            }
            lines.push(line);
        }
        // The name of a new file must be on the disk too.
        File::open(folder)
            .and_then(|folder| folder.sync_all())
            .map_err(explain)?;
        let log = Self {
            file,
            next: lines.len() as u64,
            is_broken: false,
        };
        Ok((log, lines))
    }

    /// A log that cannot be written any more.
    #[cfg(test)]
    pub(crate) fn broken(folder: &Path) -> Self {
        let (mut log, _) = Self::open(folder).unwrap();
        log.is_broken = true;
        log
    }

    /// Adds a line, and returns its number when it is on the disk.
    pub fn append(&mut self, event: Event) -> Result<u64, String> {
        if self.is_broken {
            return Err(
                "the log could not be written before, so the run must be continued again".into(),
            );
        }
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let line = Line {
            number: self.next,
            milliseconds: time.map_or(0, |time| time.as_millis() as u64),
            event,
        };
        let text = serde_json::to_string(&line).map_err(|e| e.to_string())? + "\n";
        let written = self.file.write_all(text.as_bytes());
        written
            .and_then(|()| self.file.sync_data())
            .map_err(|error| {
                self.is_broken = true;
                format!("cannot write the log: {error}")
            })?;
        self.next += 1;
        Ok(line.number)
    }
}
