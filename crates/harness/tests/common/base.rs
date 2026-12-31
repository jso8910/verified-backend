//! Starts optimizations of toymin. The rules come from a run of the selection harness without
//! an LLM, which is made once.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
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
    Settings::new(LIMIT)
}

pub fn options() -> Options {
    let versions = [("compiler", "1"), ("simulator", "a")];
    Options {
        versions: BTreeMap::from(versions.map(|(what, version)| (what.into(), version.into()))),
        has_areas: true,
        unfinished: 2,
        open_questions: 5,
        note_characters: 200,
        question_characters: 300,
        measuring: None,
    }
}

/// What Clang wrote when it reached the limit in a real run, only with other paths.
pub const CLANG_AT_THE_LIMIT: &str = include_str!("clang-at-the-limit.txt");

/// Whoever starts or continues an optimization holds this meanwhile. Each start proves all
/// accepted rules again, with one thread for each processor. Many tests at once would need
/// more memory than one process gets from `scripts/heavy.sh`. A test that failed meanwhile
/// changes nothing for the others.
pub fn only_start() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The folder of a finished run of the selection harness, which has all required rules. Each
/// process makes it again, so this test program must not run twice at once in one worktree.
pub fn finished_run() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let _only = only_start();
        let model = model("toymin");
        let folder = folder("optimization-base");
        let run = Run::start(model, &folder, RUN, settings()).unwrap();
        let list = run.work_list().unwrap();
        let entries: Vec<_> = list.entries.iter().map(|e| e.name.clone()).collect();
        run.assign("a", &entries).unwrap();
        let text = fs::read_to_string(hand_written::rule_file("toymin")).unwrap();
        // The others are only for tests of the compiler.
        let rules = RuleSet::split(model, &text).unwrap();
        let rules = rules
            .iter()
            .take_while(|(_, rule)| rule.name != "select_masked");
        let rules: Vec<_> = rules.map(|(text, _)| text.as_str()).collect();
        let pattern = "  (xor $a $b)\n";
        let rules = rules.join("\n\n");
        let rules = rules.replacen(pattern, &format!("{pattern}  {COMMENT}\n"), 1);
        assert!(rules.contains(COMMENT));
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
    })
}

/// A copy of its log in a new folder.
pub fn base(name: &str) -> PathBuf {
    let folder = folder(&format!("optimization-{name}"));
    fs::create_dir_all(folder.join(RUN)).unwrap();
    let log = Path::new(RUN).join("log.jsonl");
    fs::copy(finished_run().join(&log), folder.join(&log)).unwrap();
    folder
}

pub fn try_start(
    model: &'static TargetModel<'static>,
    folder: &Path,
    names: (&str, &str),
    options: Options,
) -> Result<Optimization<'static>, String> {
    let _only = only_start();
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
    let _only = only_start();
    let finished = folder.join("rules");
    Optimization::resume(model, folder, names, &finished, settings, options)
}
