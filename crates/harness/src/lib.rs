//! The state of a run, in which LLMs write the rules of an ISA, and the tools that
//! they use for it. There is no LLM and no server in this crate.
//!
//! - [`Run`] is the state. It starts, continues and answers the calls of the tools. Its part
//!   that does not depend on the selection harness is in `shared`.
//! - [`tools`] has the arguments and answers of each tool.
//! - `proved` makes sure that only proved rules are ever added.
//! - `answers` compares each new answer of the prover with the earlier ones.
//! - [`Optimization`] is the state of a run in which agents look for better rules.
//!   `measuring` compares them with the accepted rules, and `accepting` decides whether they
//!   may replace them.
//! - [`areas`] says which of its agents may change a rule.
//! - [`log`] is the file from which a run continues.
//!
//! `docs/harnesses.md` describes the design.
// `tests/common/compiler.rs` names this crate, as in the other tests that use it.
#[cfg(test)]
extern crate self as harness;

mod accepting;
mod answers;
pub mod areas;
mod calculations;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;
mod compiler;
mod costs;
mod groups;
#[cfg(test)]
#[path = "../../../tests/hand_written.rs"]
mod hand_written;
mod in_steps;
mod instructions;
pub mod log;
mod measuring;
mod optimization;
mod origins;
pub mod patterns;
mod proved;
mod review;
mod run;
#[cfg(test)]
#[path = "../tests/common/saved.rs"]
#[allow(dead_code)]
mod saved;
mod shared;
#[cfg(test)]
#[path = "../tests/common/compiler.rs"]
#[allow(dead_code)]
mod stand_in;
mod texts;
#[cfg(test)]
#[path = "../tests/common/times.rs"]
mod times;
pub mod tools;
mod unnoticed;
mod unused_name;
mod worthwhile;

pub use calculations::{Calculations, Job as CalculationJob};
pub use compiler::{Compiler, Side, Trials, step_limit};
pub use groups::{Group, groups, is_general_access, is_in_frame};
pub use measuring::{Measuring, built_with};
pub use optimization::{
    Beginning, Idea, Job, LIMIT_USED, Leading, News, OldRuleChange, OpenQuestion, Optimization,
    Options, Subject, Wanted, Worker, folder_in, lines_in, why_rules_stay,
};
pub use origins::{ReadLog, full_name, origin_mismatches};
pub use proved::{Change, Logged, NotProved, rules_after};
pub use review::{missing, work_list};
pub use run::{CheckedRules, Run, SearchSummary, TakenRules};
pub use shared::{
    Contradictions, INCOMPLETE, LargerRules, Settings, default_folder, files_of, log_of, proofs_in,
};
pub use texts::{fill_in, section};
