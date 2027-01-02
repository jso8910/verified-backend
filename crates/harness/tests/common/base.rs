//! Starts optimizations of toymin. The rules come from a run of the selection harness without
//! an LLM, which is made once.
use std::{
    collections::BTreeMap,
    fs,
    num::NonZero,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, OnceLock, PoisonError},
};

use harness::{Optimization, Options, Run, Settings};
use model::TargetModel;
use rules::RuleSet;
use serde_json::json;

use super::{
    common::{LIMIT, folder, model, versions},
    hand_written,
};

pub const RUN: &str = "run";

/// Stands in the finished run inside of an accepted rule.
pub const COMMENT: &str = "; a comment of its author";

/// The proof of the same rule does not need them, but every repetition must use them.
const STEPS: &str = "  fact same $x\n    (eq $x $x)\n  use same $a\n";

pub fn settings() -> Settings {
    Settings {
        proofs_at_once: NonZero::new(4).expect("it is not 0"),
        ..Settings::new(LIMIT)
    }
}

pub fn options() -> Options {
    let versions = [("compiler", "1"), ("simulator", "a")];
    Options {
        versions: BTreeMap::from(versions.map(|(what, version)| (what.into(), version.into()))),
        has_areas: true,
        unfinished: 2,
        search_again: None,
        open_questions: 5,
        note_characters: 200,
        question_characters: 300,
        measuring: None,
        keeps_start_rules: true,
        shows_shares: false,
    }
}

/// What Clang wrote when it reached the limit in a real run, only with other paths.
pub const CLANG_AT_THE_LIMIT: &str = include_str!("clang-at-the-limit.txt");

/// How many tests can start or continue an optimization at the same time.
const STARTS: usize = 3;

static STARTING: Mutex<usize> = Mutex::new(0);
static HAS_STARTED: Condvar = Condvar::new();

/// Whoever starts or continues an optimization holds this meanwhile. Each start proves all
/// accepted rules again, as many at once as [`settings`] says. With every test at once, this
/// would need more memory than one process gets from `scripts/heavy.sh`. It protects nothing
/// else: each test has its own folder. Two test programs do not know of each other.
pub struct Starting(());

pub fn one_start() -> Starting {
    let starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    let starting = HAS_STARTED.wait_while(starting, |starting| *starting == STARTS);
    *starting.unwrap_or_else(PoisonError::into_inner) += 1;
    Starting(())
}

impl Drop for Starting {
    /// Also if the test fails, which changes nothing for the others.
    fn drop(&mut self) {
        *STARTING.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        HAS_STARTED.notify_one();
    }
}

/// Which rules a finished run has.
#[derive(Clone, Copy)]
enum Accepted {
    All,
    Few,
}

/// Without these, `toymin` still has all required rules. They are mostly cheaper forms with a
/// constant. A test that names a rule from here needs [`base`] instead of [`small_base`].
const NOT_REQUIRED: [&str; 17] = [
    "constant_small",
    "constant_high",
    "copy",
    "and_constant",
    "shru_constant",
    "shrs_constant",
    "ltu",
    "lts",
    "eq_zero",
    "eq",
    "load8u_offset",
    "load16u_offset",
    "store8_offset",
    "store16_offset",
    "branch_ne",
    "branch_ges",
    "branch_geu",
];

/// The folder of a finished run of the selection harness, which has all required rules. Each
/// process makes it again, so this test program must not run twice at once in one worktree.
pub fn finished_run() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| finish_run("optimization-base", Accepted::All, |rules| rules))
}

/// A finished run with these rules instead of some of [`small_finished_run`], and with more.
/// It is made each time.
pub fn finish_with(name: &str, instead: &[(&str, &str)], more: &[&str]) -> PathBuf {
    finish_run(name, Accepted::Few, |mut rules| {
        for (old, new) in instead {
            assert!(rules.contains(old), "{old}");
            rules = rules.replacen(old, new, 1);
        }
        [&[&*rules], more].concat().join("\n\n")
    })
}

fn finish_run(name: &str, accepted: Accepted, change: impl FnOnce(String) -> String) -> PathBuf {
    let _starting = one_start();
    let model = model("toymin");
    let folder = folder(name);
    let run = Run::start(model, &folder, RUN, settings()).unwrap();
    let list = run.work_list().unwrap();
    let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
    run.assign("a", &entries).unwrap();
    let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
    // The others are only for tests of the compiler.
    let rules = RuleSet::split(model, &text).unwrap();
    let is_left_out = |name: &str| match accepted {
        Accepted::All => false,
        Accepted::Few => NOT_REQUIRED.contains(&name),
    };
    let rules = rules
        .iter()
        .take_while(|(_, rule)| rule.name != "select_masked")
        .filter(|(_, rule)| !is_left_out(&rule.name));
    let rules: Vec<_> = rules.map(|(text, _)| text.as_str()).collect();
    let pattern = "  (xor $a $b)\n";
    let rules = rules.join("\n\n");
    let rules = rules.replacen(pattern, &format!("{pattern}  {COMMENT}\n"), 1);
    assert!(rules.contains(COMMENT));
    let rules = change(rules);
    let split = RuleSet::split(model, &rules).unwrap();
    let commented = split.iter().find(|(text, _)| text.contains(COMMENT));
    let proofs = format!("proof {}\n{STEPS}", commented.unwrap().1.name);
    let arguments = json!({ "rules": rules, "proofs": proofs });
    let answer = run.call_json("a", "submit_rule", &arguments).unwrap();
    let answer = serde_json::to_value(answer).unwrap();
    assert_eq!(answer["is_done"], true, "{answer}");
    let missing = run.finish(&folder.join("rules"), &versions(model));
    assert_eq!(missing, Ok(vec![]));
    folder
}

/// A copy of its log in a new folder.
pub fn base(name: &str) -> PathBuf {
    copy(finished_run(), name)
}

/// The same with fewer rules, for every test that needs none of the others. Each start and each
/// continuation proves all rules of the run again, which is most of the time of these tests.
pub fn small_base(name: &str) -> PathBuf {
    copy(small_finished_run(), name)
}

/// [`finished_run`] for [`small_base`].
pub fn small_finished_run() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| finish_run("optimization-small-base", Accepted::Few, |rules| rules))
}

pub fn copy(finished: &Path, name: &str) -> PathBuf {
    let folder = folder(&format!("optimization-{name}"));
    fs::create_dir_all(folder.join(RUN)).unwrap();
    let log = Path::new(RUN).join("log.jsonl");
    fs::copy(finished.join(&log), folder.join(&log)).unwrap();
    folder
}

pub fn try_start(
    model: &'static TargetModel<'static>,
    folder: &Path,
    names: (&str, &str),
    options: Options,
) -> Result<Optimization<'static>, String> {
    let _starting = one_start();
    let finished = folder.join("rules");
    Optimization::start(model, folder, names, &finished, settings(), options)
}

pub fn try_resume(
    model: &'static TargetModel<'static>,
    folder: &Path,
    names: (&str, &str),
    options: Options,
) -> Result<Optimization<'static>, String> {
    try_resume_with(model, folder, names, (settings(), options))
}

pub fn try_resume_with(
    model: &'static TargetModel<'static>,
    folder: &Path,
    names: (&str, &str),
    (settings, options): (Settings, Options),
) -> Result<Optimization<'static>, String> {
    let _starting = one_start();
    let finished = folder.join("rules");
    Optimization::resume(model, folder, names, &finished, settings, options)
}

/// The text of a right rule of the run, and of a wrong one with the same pattern.
pub const ADD: &str = "select add\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b";
pub const WRONG_ADD: &str = "select add\n  (add $a $b)\n  SUB rd=$dst ra=$a rb=$b";

/// Changes the log in `folder`, as if the run had `rules` instead of these, had searched, and
/// another version of the prover had proved everything.
pub fn proved_by_another_prover(folder: &Path, rules: &[(&str, &str)]) {
    let log = folder.join(RUN).join("log.jsonl");
    let mut text = fs::read_to_string(&log).unwrap();
    let inside = |text: &str| {
        let text = json!(text).to_string();
        text[1..text.len() - 1].to_owned()
    };
    for (old, new) in rules {
        // In the text of the call, other rules follow.
        assert!(text.contains(&inside(old)));
        text = text.replace(&inside(old), &inside(new));
    }
    let now = search::Versions::current();
    assert!(text.contains(&now.tool));
    text = text.replace(&now.tool, "another");
    let searched = json!({
        "versions": now, "limit_seconds": LIMIT.as_secs(),
        "pattern_limit_seconds": LIMIT.as_secs(), "patterns": 1, "proved": 1, "undecided": 0,
        "milliseconds": 1,
    });
    let number = text.lines().count();
    let line = json!({ "number": number, "milliseconds": 0, "event": { "searched": searched } });
    fs::write(&log, format!("{text}{line}\n")).unwrap();
}
