//! Q607 and Q608: a finished run takes the better rules of a new search without an LLM.
use std::sync::OnceLock;

use base::{ADD, WRONG_ADD, copy, finish_with, proved_by_another_prover};
use harness::{
    TakenRules,
    log::{BetterRules, parse},
};
use rules::RuleSet;

use super::{
    from::say_wrong,
    saved::{found, save},
    search_again::{add_answer, begin, is_refused as hears_that_it_is_wrong, log_of, log_of_run},
    *,
};

const PART: &str = "again";
const SEARCH: &str = "again-run";
/// Q624: the log of the search does not get a contradiction, so the error says this.
const NOR_THE_SEARCH: &str = "nobody may use again-run and its files either";

/// Right, and worse than `ADD`.
const SLOW_ADD: &str =
    "select add\n  (add $a $b)\n  MOV rd=$copy ra=$a\n  ADD rd=$dst ra=$copy rb=$b";
const SLOWER_ADD: &str = "select add_slower\n  (add $a $b)\n  MOV rd=$copy ra=$a\n  \
                          MOV rd=$copy2 ra=$copy\n  ADD rd=$dst ra=$copy2 rb=$b";
/// As good as `ADD`.
const TURNED: &str = "select add_turned\n  (add $a $b)\n  ADD rd=$dst ra=$b rb=$a";
const SUB: &str = "select sub\n  (sub $a $b)\n  SUB rd=$dst ra=$a rb=$b";
const SLOW_SUB: &str =
    "select sub\n  (sub $a $b)\n  MOV rd=$copy ra=$a\n  SUB rd=$dst ra=$copy rb=$b";
/// Better than the two slow rules together, and worse than the two better ones.
const SUB_THEN_ADD: &str = "select sub_then_add\n  (add (sub $a $b) $c)\n  \
                            MOV rd=$copy ra=$a\n  SUB rd=$part ra=$copy rb=$b\n  \
                            ADD rd=$dst ra=$part rb=$c";
/// The short one only fits some constants, and its text does not say this.
const OR_CONSTANT: &str = "select or_constant\n  (or $a #c)\n  ORI rd=$dst ra=$a imm=c";
const SLOW_OR_CONSTANT: &str = "select or_constant\n  (or $a #c)\n  \
                                LUI rd=$high imm=zext(c >> 16, 16)\n  \
                                ORI rd=$low ra=$high imm=c & 0xffff\n  OR rd=$dst ra=$a rb=$low";
/// Better, but with another condition than the rule of the run.
const XOR_CONSTANT: &str = "select xor_constant\n  (xor $a #c)\n  XORI rd=$dst ra=$a imm=c";
const SLOW_XOR_CONSTANT: &str =
    "select xor_constant\n  (xor $a #c)\n  MOV rd=$copy ra=$a\n  XORI rd=$dst ra=$copy imm=c";
const XOR_FIVE: &str = "select xor_five\n  (xor $a #c)\n  if c == 5\n  XORI rd=$dst ra=$a imm=c";

/// A finished run with slow rules.
fn slow(name: &str) -> PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    let finished = FOLDER.get_or_init(|| {
        let instead = [
            (ADD, SLOW_ADD),
            (SUB, SLOW_SUB),
            (OR_CONSTANT, SLOW_OR_CONSTANT),
            (XOR_CONSTANT, SLOW_XOR_CONSTANT),
        ];
        finish_with("better-base", &instead, &[SLOWER_ADD, SUB_THEN_ADD])
    });
    let folder = copy(finished, &format!("better-{name}"));
    copy_files(&finished.join("rules"), &folder.join("rules"));
    folder
}

fn copy_files(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_files(&entry.path(), &to),
            false => drop(fs::copy(entry.path(), to).unwrap()),
        }
    }
}

/// A finished run with only a search that has found these rules, beside the run.
fn searched(folder: &Path, name: &str, rules: &[&str]) {
    let model = model("toymin");
    let _starting = one_start();
    let own = folder.join(format!("{name}-alone"));
    save(&own, &found(model, &rules.join("\n\n")));
    let run = Run::start(model, &own, saved::RUN, settings()).unwrap();
    let files = own.join("rules");
    run.finish_search(LIMIT, &files, &versions(model)).unwrap();
    drop(run);
    fs::create_dir_all(folder.join(name)).unwrap();
    fs::rename(log_of_run(&own), folder.join(name).join("log.jsonl")).unwrap();
    fs::remove_dir_all(own).unwrap();
}

/// All better rules, and those that must not count.
const FOUND: [&str; 4] = [ADD, SUB, OR_CONSTANT, XOR_FIVE];

fn take(folder: &Path, part: &str, search: &str) -> Result<TakenRules, String> {
    take_with(folder, part, (search, None), settings())
}

fn take_with(
    folder: &Path,
    part: &str,
    search: (&str, Option<&str>),
    settings: Settings,
) -> Result<TakenRules, String> {
    let _starting = one_start();
    let model = model("toymin");
    let (names, files) = ((RUN, part), folder.join("rules"));
    let versions = versions(model);
    Run::take_better_rules(model, folder, names, search, &files, settings, &versions)
}

fn lines(log: &Path) -> Vec<Line> {
    parse(&fs::read(log).unwrap()).unwrap()
}

/// The texts of the rules, and their origins, from the files.
fn files(folder: &Path, name: &str) -> Vec<(String, String)> {
    let files = harness::files_of(&folder.join("rules"), "toymin", name);
    let rules = fs::read_to_string(files.join("toymin.rules")).unwrap();
    let rules = RuleSet::split(model("toymin"), &rules).unwrap();
    let proofs = fs::read_to_string(files.join("toymin.proofs")).unwrap();
    let proofs = proofs::ProofFile::read(&proofs).unwrap();
    let origin = |name: &str| {
        let mut entries = proofs.entries.iter();
        entries
            .find(|entry| entry.name == name)
            .unwrap()
            .origin
            .to_string()
    };
    let rules = rules.into_iter();
    rules
        .map(|(text, rule)| (text.trim_end().to_owned(), origin(&rule.name)))
        .collect()
}

/// No rule is written, but the log of the run says for good that this rule is wrong.
#[track_caller]
fn ends_the_run(folder: &Path, error: &str, rule: &str) {
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    let all = lines(&log_of_run(folder));
    assert!(
        !all.iter()
            .any(|line| matches!(line.event, Event::BetterRules(_)))
    );
    let Event::Contradicted(why) = &all.last().unwrap().event else {
        panic!("{:?}", all.last());
    };
    assert!(why.iter().any(|why| why.rule == rule), "{why:?}");
    // Nobody can use it any more.
    let start = try_start(model("toymin"), folder, (RUN, "later"), options()).map(drop);
    assert!(start.unwrap_err().contains("SERIOUS MISTAKE"));
    let again = take(folder, PART, SEARCH).unwrap_err();
    assert!(again.contains("SERIOUS MISTAKE"), "{again}");
}

/// The run refuses them, and neither its log nor its files change.
#[track_caller]
fn is_refused(folder: &Path, search: &str, why: &str) {
    let log = log_of_run(folder);
    let (before, old) = (fs::read(&log).unwrap(), files(folder, RUN));
    let error = take(folder, PART, search).unwrap_err();
    assert!(error.contains(why), "{error}");
    assert!(fs::read(&log).unwrap() == before, "the log has changed");
    assert_eq!(files(folder, RUN), old);
}

fn renamed(text: &str, name: &str) -> String {
    let (_, rest) = text.split_once('\n').unwrap();
    format!("select {name}\n{rest}")
}

/// What the run has with [`FOUND`].
fn expected(folder: &Path) -> Vec<(String, String)> {
    let old = files(folder, RUN).into_iter();
    let origin = || format!("search:{RUN}/{PART}");
    old.filter_map(|(text, by)| match &*text {
        SLOW_ADD => Some((renamed(ADD, "add.2"), origin())),
        SLOW_SUB => Some((renamed(SUB, "sub.2"), origin())),
        // The new rule replaces both, in the place of the first one.
        SLOWER_ADD => None,
        _ => Some((text, by)),
    })
    .collect()
}

#[test]
fn only_better_rules_are_replaced() {
    let folder = slow("replaced");
    searched(&folder, SEARCH, &FOUND);
    let log = log_of_run(&folder);
    let before = fs::read(&log).unwrap();
    let expected = expected(&folder);
    let taken = take(&folder, PART, SEARCH).unwrap();
    assert!(!taken.was_there);
    assert_eq!(files(&folder, RUN), expected);
    let text = fs::read(&log).unwrap();
    assert!(text.starts_with(&before), "the log lost something");

    let old_lines = parse(&before).unwrap().len();
    let all = lines(&log);
    let Event::BetterRules(better) = &all[old_lines].event else {
        panic!("{:?}", all[old_lines]);
    };
    let BetterRules {
        part,
        search,
        replaced,
        never_used,
        ..
    } = &**better;
    assert_eq!((&**part, &**search), (PART, SEARCH));
    let pairs = replaced
        .iter()
        .map(|one| (&*one.old, &*one.old_name, &*one.new_name));
    let pairs: Vec<_> = pairs.collect();
    assert_eq!(
        pairs,
        [
            (SLOW_ADD, "add", "add.2"),
            (SLOW_SUB, "sub", "sub.2"),
            (SLOWER_ADD, "add_slower", "add.2"),
        ]
    );
    assert!(replaced.iter().all(|one| !one.costs.is_empty()));
    let old_log = String::from_utf8(before.clone()).unwrap();
    for one in replaced {
        // The call that submitted it.
        let line = old_log.lines().nth(one.old_line as usize).unwrap();
        let old = serde_json::json!(one.old).to_string();
        assert!(line.contains(old.trim_matches('"')), "{line}");
    }
    // The compiler used it with the slow rules.
    assert_eq!(never_used.len(), 1, "{never_used:?}");
    assert!(never_used[0].starts_with("`sub_then_add`: it is never used"));
    assert!(matches!(all[old_lines + 1].event, Event::Changed(_)));
    assert!(matches!(all.last().unwrap().event, Event::Finished));

    // A second time changes nothing, also with other names.
    assert!(take(&folder, PART, SEARCH).unwrap().was_there);
    searched(&folder, "other", &FOUND);
    let error = take(&folder, PART, "other").unwrap_err();
    assert!(
        error.contains("has the rules of the search again-run"),
        "{error}"
    );
    assert!(take(&folder, "more", "other").unwrap().better.is_none());
    assert!(fs::read(&log).unwrap() == text);

    // An optimization starts with the new rules, and cannot have the name of the part.
    let model = model("toymin");
    let error = try_start(model, &folder, (RUN, PART), options())
        .map(drop)
        .unwrap_err();
    assert!(
        error.contains("run/again is a later part of the run"),
        "{error}"
    );
    assert!(!folder.join(RUN).join(PART).exists());
    let run = try_start(model, &folder, (RUN, NAME), options()).unwrap();
    run.write_unfinished(&folder.join("rules"), &versions(model))
        .unwrap();
    assert_eq!(files(&folder, &format!("{RUN}/{NAME}")), expected);
}

/// The program can be killed at every line, and in the middle of one.
#[test]
fn a_stop_loses_nothing() {
    let folder = slow("stopped");
    searched(&folder, SEARCH, &FOUND);
    let log = log_of_run(&folder);
    let before = fs::read_to_string(&log).unwrap();
    let old_files = folder.join("old-files");
    copy_files(&folder.join("rules"), &old_files);
    let expected = expected(&folder);
    take(&folder, PART, SEARCH).unwrap();
    let after = fs::read_to_string(&log).unwrap();
    let added: Vec<_> = after[before.len()..].split_inclusive('\n').collect();
    let mut cut = before.len();
    for (index, line) in added.iter().enumerate() {
        for end in [cut + line.len() / 2, cut + line.len()] {
            fs::write(&log, &after[..end]).unwrap();
            fs::remove_dir_all(folder.join("rules")).unwrap();
            copy_files(&old_files, &folder.join("rules"));
            let taken = take(&folder, PART, SEARCH).unwrap();
            // The second line has the new rules.
            let has_rules = index > 1 || (index == 1 && end == cut + line.len());
            assert_eq!(taken.was_there, has_rules, "line {index}");
            assert!(taken.better.is_some());
            if index + 1 < added.len() || end < cut + line.len() {
                assert_eq!(files(&folder, RUN), expected, "line {index}");
            }
            let whole = fs::read_to_string(&log).unwrap();
            assert!(whole.starts_with(&before));
            let changes = lines(&log).into_iter().filter(|line| {
                line.number as usize >= before.lines().count()
                    && matches!(line.event, Event::Changed(_))
            });
            assert_eq!(changes.count(), 1, "line {index}");
        }
        cut += line.len();
    }
}

/// A rule of the run is as good as the new one, or the same.
#[test]
fn nothing_better_writes_nothing() {
    let folder = finish_with("better-turned", &[(ADD, SLOW_ADD)], &[TURNED]);
    searched(&folder, SEARCH, &[ADD, SUB]);
    let before = fs::read(log_of_run(&folder)).unwrap();
    let taken = take(&folder, PART, SEARCH).unwrap();
    assert!(taken.better.is_none(), "{taken:?}");
    assert!(fs::read(log_of_run(&folder)).unwrap() == before);
}

/// Q624.
#[test]
fn a_wrong_new_rule_ends_the_run() {
    let folder = slow("wrong");
    searched(&folder, SEARCH, &FOUND);
    // As if another version of the prover had made the mistake.
    let log = folder.join(SEARCH).join("log.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let (add, wrong) = (json!(ADD).to_string(), json!(WRONG_ADD).to_string());
    let text = text.replace(add.trim_matches('"'), wrong.trim_matches('"'));
    let text = text.replace(&search::Versions::current().tool, "another");
    fs::write(&log, text).unwrap();
    let old = files(&folder, RUN);
    let error = take(&folder, PART, SEARCH).unwrap_err();
    ends_the_run(&folder, &error, &renamed(WRONG_ADD, "add.2"));
    assert!(error.contains(NOR_THE_SEARCH), "{error}");
    // No rule of the run is wrong, so its files stay.
    assert_eq!(files(&folder, RUN), old);
}

/// Q624: also if only the log of an optimization says so, and the prover of today does not.
#[test]
fn a_new_rule_that_a_log_calls_wrong_ends_the_run() {
    let folder = slow("wrong-before");
    searched(&folder, SEARCH, &FOUND);
    drop(start(model("toymin"), &folder));
    let now = search::Versions::current();
    add_answer(&log_of(&folder, NAME), &now, ADD, "wrong");
    let error = take(&folder, PART, SEARCH).unwrap_err();
    assert!(
        error.contains(&format!("of the log of the run {SEARCH}")),
        "{error}"
    );
    // The rule as the search has it.
    ends_the_run(&folder, &error, ADD);
    assert!(error.contains(NOR_THE_SEARCH), "{error}");
}

/// A lack of time is no contradiction.
#[test]
fn a_missing_proof_changes_nothing() {
    let folder = slow("late");
    searched(&folder, SEARCH, &FOUND);
    let log = log_of_run(&folder);
    let (before, old) = (fs::read(&log).unwrap(), files(&folder, RUN));
    let late = Settings::new(Duration::ZERO);
    let error = take_with(&folder, PART, (SEARCH, None), late).unwrap_err();
    assert!(error.contains("but not again"), "{error}");
    assert!(!error.contains("SERIOUS MISTAKE"), "{error}");
    assert!(fs::read(&log).unwrap() == before, "the log has changed");
    assert_eq!(files(&folder, RUN), old);
    // With more time, it works.
    assert!(take(&folder, PART, SEARCH).unwrap().better.is_some());
}

/// Q623. The run has a wrong rule, which another version of the prover has proved, and a slow
/// one.
fn with_a_refused_rule(name: &str) -> PathBuf {
    let folder = small_base(&format!("better-{name}"));
    proved_by_another_prover(&folder, &[(ADD, WRONG_ADD), (SUB, SLOW_SUB)]);
    searched(&folder, SEARCH, &[SUB]);
    folder
}

#[test]
fn a_refused_rule_is_replaced_too() {
    let folder = with_a_refused_rule("again");
    let log = log_of_run(&folder);
    let before = fs::read_to_string(&log).unwrap();
    let take = |rule| take_with(&folder, PART, (SEARCH, rule), settings());
    let error = take(Some("nothing")).unwrap_err();
    assert!(error.contains("has no rule named `nothing`"), "{error}");
    let better = take(Some("add")).unwrap().better.unwrap();
    let again = better.searched_again.unwrap();
    assert_eq!((&*again.old_name, &*again.old.text), ("add", WRONG_ADD));
    assert_eq!(
        (&*again.optimization, again.old_prover.tool.as_str()),
        (PART, "another")
    );
    assert_eq!(better.replaced.len(), 1, "{:?}", better.replaced);
    let after = fs::read_to_string(&log).unwrap();
    assert!(after.starts_with(&before));
    let rules = files(&folder, RUN);
    for text in [again.new.clone(), renamed(SUB, "sub.2")] {
        let rule = (text, format!("search:{RUN}/{PART}"));
        assert!(rules.contains(&rule), "{rule:?}");
    }
    assert!(
        !rules
            .iter()
            .any(|(text, _)| text == WRONG_ADD || text == SLOW_SUB)
    );

    // The same again, and not another one.
    assert!(take(Some("add")).unwrap().was_there);
    assert!(take(None).unwrap().was_there);
    let error = take(Some("sub")).unwrap_err();
    assert!(error.contains("did not search again for `sub`"), "{error}");
    assert!(fs::read_to_string(&log).unwrap() == after);

    // No start needs the option any more, and the old "proved" does not count.
    let run = try_start(model("toymin"), &folder, (RUN, NAME), options()).unwrap();
    begin(&run);
    hears_that_it_is_wrong(&run);
    drop(run);
    let run = try_resume(model("toymin"), &folder, (RUN, NAME), options()).unwrap();
    hears_that_it_is_wrong(&run);
    drop(run);

    // Without the line with the change, the run still has the old rule.
    let second = after[before.len()..].split_inclusive('\n').next().unwrap();
    fs::write(&log, format!("{before}{second}")).unwrap();
    fs::remove_dir_all(folder.join(RUN).join(NAME)).unwrap();
    let error = try_start(model("toymin"), &folder, (RUN, NAME), options()).map(drop);
    assert!(error.unwrap_err().contains("SERIOUS MISTAKE"));
}

/// The option changes nothing for a right rule.
#[test]
fn only_a_refused_rule_is_searched_again() {
    let folder = slow("not-refused");
    searched(&folder, SEARCH, &FOUND);
    let before = fs::read(log_of_run(&folder)).unwrap();
    let search = (SEARCH, Some("and"));
    let error = take_with(&folder, PART, search, settings()).unwrap_err();
    assert!(error.contains("the rule `and` is proved again"), "{error}");
    assert!(fs::read(log_of_run(&folder)).unwrap() == before);
}

/// Without the option, a refused rule ends the run, as whenever its rules are proved again (Q317).
#[test]
fn a_refused_rule_that_stays_ends_the_run() {
    let folder = with_a_refused_rule("refused");
    let error = take(&folder, PART, SEARCH).unwrap_err();
    ends_the_run(&folder, &error, WRONG_ADD);
    // The search does not have this rule.
    assert!(!error.contains(NOR_THE_SEARCH), "{error}");
}

/// Q625: this also holds for an old rule that is replaced, and before and after that.
#[test]
fn a_contradiction_in_an_optimization_is_serious() {
    let folder = slow("contradicted");
    searched(&folder, SEARCH, &FOUND);
    drop(start(model("toymin"), &folder));
    let log = log_of(&folder, NAME);
    let right = fs::read(&log).unwrap();
    say_wrong(&log, SLOW_ADD);
    let error = take(&folder, PART, SEARCH).unwrap_err();
    assert!(error.contains("nobody may use the rules of run"), "{error}");
    let has_taken = |lines: Vec<Line>| {
        lines
            .iter()
            .any(|line| matches!(line.event, Event::BetterRules(_)))
    };
    assert!(!has_taken(lines(&log_of_run(&folder))));

    let folder = slow("contradicted-later");
    searched(&folder, SEARCH, &FOUND);
    let log = log_of(&folder, NAME);
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&log, right).unwrap();
    take(&folder, PART, SEARCH).unwrap();
    say_wrong(&log, SLOW_ADD);
    let error = try_start(model("toymin"), &folder, (RUN, "second"), options())
        .map(drop)
        .unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    // Nobody can correct that the files do not have the rule any more.
    let replaced = "the run run has better rules now instead of `add`";
    assert!(error.contains(replaced), "{error}");
    assert!(!error.contains("remove the cause"), "{error}");
}

#[test]
fn the_work_list_must_be_complete() {
    let folder = folder("better-incomplete");
    searched(&folder, RUN, &[SLOW_ADD]);
    searched(&folder, SEARCH, &[ADD]);
    let before = fs::read(log_of_run(&folder)).unwrap();
    let error = take(&folder, PART, SEARCH).unwrap_err();
    assert!(
        error.contains("the work list would not be complete: "),
        "{error}"
    );
    assert!(error.contains("sub"), "{error}");
    assert!(fs::read(log_of_run(&folder)).unwrap() == before);
}

#[test]
fn only_a_finished_search_gives_rules() {
    let folder = slow("sources");
    is_refused(&folder, RUN, "a run cannot take its own rules");
    is_refused(&folder, "nothing", "");
    // A run with agents.
    fs::create_dir_all(folder.join("agents")).unwrap();
    let small = small_base("better-agents");
    fs::copy(log_of_run(&small), folder.join("agents").join("log.jsonl")).unwrap();
    is_refused(&folder, "agents", "has rules that are not from its search");
    // One that has not ended.
    searched(&folder, SEARCH, &FOUND);
    let log = folder.join(SEARCH).join("log.jsonl");
    let text = fs::read_to_string(&log).unwrap();
    let (rest, last) = text.trim_end().rsplit_once('\n').unwrap();
    assert!(last.contains("finished"), "{last}");
    fs::write(&log, format!("{rest}\n")).unwrap();
    is_refused(&folder, SEARCH, "");
    // The name of an optimization.
    fs::create_dir_all(folder.join(RUN).join(PART)).unwrap();
    is_refused(
        &folder,
        SEARCH,
        "the run run has an optimization again already",
    );
}

/// Somebody has changed them. Otherwise, the log would have the new rules, and nobody could write
/// the files.
#[test]
fn other_files_of_the_run_stop_it_before_the_log_changes() {
    let folder = slow("other-files");
    searched(&folder, SEARCH, &FOUND);
    let file = harness::files_of(&folder.join("rules"), "toymin", RUN).join("toymin.rules");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text + "\n").unwrap();
    is_refused(&folder, SEARCH, "has other files already");
}

#[test]
fn a_rule_is_replaced_twice() {
    let folder = finish_with("better-twice", &[(ADD, &renamed(SLOWER_ADD, "add"))], &[]);
    let model = model("toymin");
    searched(&folder, "first-search", &[ADD]);
    searched(&folder, "second-search", &[ADD]);
    drop(start(model, &folder));
    assert!(
        take(&folder, "one", "first-search")
            .unwrap()
            .better
            .is_some()
    );
    // As if the first search had found a worse one.
    let inside = |text: &str| json!(text).to_string().trim_matches('"').to_owned();
    let log = log_of_run(&folder);
    let text = fs::read_to_string(&log).unwrap();
    let middle = renamed(SLOW_ADD, "add.2");
    fs::write(
        &log,
        text.replace(&inside(&renamed(ADD, "add.2")), &inside(&middle)),
    )
    .unwrap();
    fs::remove_dir_all(harness::files_of(&folder.join("rules"), "toymin", RUN)).unwrap();
    drop(try_start(model, &folder, (RUN, "between"), options()).unwrap());
    let better = take(&folder, "two", "second-search")
        .unwrap()
        .better
        .unwrap();
    assert_eq!(better.replaced.len(), 1);
    let all = files(&folder, RUN);
    let new: Vec<_> = all
        .iter()
        .filter(|(text, _)| text.contains("(add $a $b)"))
        .collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0].1, "search:run/two");
    assert!(all.iter().all(|(_, by)| by != "search:run/one"));
    let whole = fs::read(&log).unwrap();
    assert!(take(&folder, "one", "first-search").unwrap().was_there);
    assert!(take(&folder, "two", "second-search").unwrap().was_there);
    assert!(fs::read(&log).unwrap() == whole);

    // Both optimizations go on with their rules.
    for name in [NAME, "between"] {
        let run = try_resume(model, &folder, (RUN, name), options()).unwrap();
        run.write_unfinished(&folder.join("rules"), &versions(model))
            .unwrap();
    }
    let between = files(&folder, "run/between");
    assert!(
        between.iter().any(|(_, by)| by == "search:run/one"),
        "{between:?}"
    );

    // Q625: for the rule in the middle, and for the first one.
    for (name, rule) in [("between", middle), (NAME, renamed(SLOWER_ADD, "add"))] {
        let of_optimization = log_of(&folder, name);
        let right = fs::read(&of_optimization).unwrap();
        say_wrong(&of_optimization, &rule);
        let error = try_start(model, &folder, (RUN, "later"), options())
            .map(drop)
            .unwrap_err();
        assert!(error.contains("SERIOUS MISTAKE"), "{name}: {error}");
        fs::write(&of_optimization, right).unwrap();
        fs::write(&log, &whole).unwrap();
    }
}

/// The contradiction is about a rule that the run never had, so only its log says it.
#[test]
fn an_earlier_part_names_a_contradiction_of_a_later_one() {
    let folder = slow("wrong-later");
    searched(&folder, SEARCH, &[SUB]);
    searched(&folder, "other", &[ADD]);
    take(&folder, PART, SEARCH).unwrap();
    drop(start(model("toymin"), &folder));
    let now = search::Versions::current();
    add_answer(&log_of(&folder, NAME), &now, ADD, "wrong");
    take(&folder, "more", "other").unwrap_err();
    let error = take(&folder, PART, SEARCH).unwrap_err();
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
    assert!(
        error.contains("run/again has its rules already, but nobody may use them"),
        "{error}"
    );
}

#[test]
fn an_open_optimization_keeps_its_rules() {
    let folder = slow("open");
    let model = model("toymin");
    searched(&folder, SEARCH, &FOUND);
    let run = start(model, &folder);
    let before = run.rules().unwrap();
    take(&folder, PART, SEARCH).unwrap();
    assert_eq!(run.rules().unwrap(), before);
    run.write_unfinished(&folder.join("rules"), &versions(model))
        .unwrap();
    drop(run);
    let run = try_resume(model, &folder, (RUN, NAME), options()).unwrap();
    assert_eq!(run.rules().unwrap(), before);
    drop(run);
    // And so does one that starts from it.
    let _starting = one_start();
    let (names, files) = ((RUN, NAME, "next"), folder.join("rules"));
    let next = Optimization::start_after(model, &folder, names, &files, settings(), options());
    assert_eq!(next.unwrap().rules().unwrap(), before);
}

/// An optimization has searched again for the refused rule before the run does.
#[test]
fn an_optimization_can_have_searched_again_before() {
    let folder = with_a_refused_rule("again-before");
    let model = model("toymin");
    let with = Options {
        search_again: Some("add".into()),
        ..options()
    };
    drop(try_start(model, &folder, (RUN, NAME), with).unwrap());
    let taken = take_with(&folder, PART, (SEARCH, Some("add")), settings()).unwrap();
    assert!(taken.problems.is_empty(), "{:?}", taken.problems);
    assert!(taken.better.unwrap().searched_again.is_some());
    drop(try_resume(model, &folder, (RUN, NAME), options()).unwrap());
    drop(try_start(model, &folder, (RUN, "later"), options()).unwrap());
    assert!(take(&folder, PART, SEARCH).unwrap().was_there);
}

/// The program is killed after the line with the change. Then nothing else can begin, and the run
/// can also end as every other one.
#[test]
fn the_run_can_continue_after_a_stop() {
    let folder = slow("continue");
    let model = model("toymin");
    searched(&folder, SEARCH, &FOUND);
    let log = log_of_run(&folder);
    let before = fs::read_to_string(&log).unwrap().len();
    let expected = expected(&folder);
    let old = folder.join("old-files");
    let all = folder.join("rules");
    copy_files(&all, &old);
    take(&folder, PART, SEARCH).unwrap();
    let after = fs::read_to_string(&log).unwrap();
    let new = after[before..].split_inclusive('\n');
    let two: usize = new.take(2).map(str::len).sum();
    fs::write(&log, &after[..before + two]).unwrap();
    fs::remove_dir_all(&all).unwrap();
    copy_files(&old, &all);
    let error = try_start(model, &folder, (RUN, NAME), options())
        .map(drop)
        .unwrap_err();
    assert!(error.contains("not finished"), "{error}");
    let error = take(&folder, "other", SEARCH).unwrap_err();
    assert!(error.contains("not finished"), "{error}");
    let run = {
        let _starting = one_start();
        Run::resume(model, &folder, RUN, &all, settings()).unwrap()
    };
    run.finish(&all, &versions(model)).unwrap();
    drop(run);
    assert_eq!(files(&folder, RUN), expected);
    assert!(take(&folder, PART, SEARCH).unwrap().was_there);
}
