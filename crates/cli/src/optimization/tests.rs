use std::path::PathBuf;

use serde_json::json;

use super::*;

#[allow(dead_code, reason = "the tests of the harness need more of it")]
#[path = "../../../harness/tests/common/base.rs"]
mod base;
#[allow(dead_code, reason = "the tests of the harness need more of it")]
#[path = "../../../harness/tests/common/mod.rs"]
mod common;
#[path = "../../../../tests/hand_written.rs"]
mod hand_written;
#[allow(dead_code, reason = "the tests of the harness need more of it")]
#[path = "../../../harness/tests/common/measured.rs"]
mod measured;
mod practice;
use measured::compiler;

#[test]
fn final_rules_has_few_options() {
    let parse = |place: &str, more: &[&str]| FinalRules::parse(place, more);
    let rules = parse("run/a", &[]).unwrap();
    assert_eq!((&*rules.run, &*rules.name), ("run", "a"));
    assert!(!rules.has_limit);
    let rules = parse("run/a", &["--seconds", "7", "--proofs-at-once", "2"]).unwrap();
    assert!(rules.has_limit);
    assert_eq!(rules.settings.proof_limit, Duration::from_secs(7));
    assert_eq!(rules.settings.proofs_at_once.get(), 2);
    for (place, more) in [
        ("run", &[][..]),
        ("run/a/b", &[]),
        ("../a", &[]),
        ("run/a", &["--seconds"]),
        ("run/a", &["--seconds", "0"]),
        ("run/a", &["--seconds", "x"]),
        ("run/a", &["--continue"]),
        ("run/a", &["--budget", "5"]),
    ] {
        assert!(parse(place, more).is_err(), "{place} {more:?}");
    }
}

#[test]
fn better_rules_needs_a_part_and_a_search() {
    let rules = BetterRules::parse("run/again", "found", &["--seconds", "7"]).unwrap();
    assert_eq!((&*rules.part.run, &*rules.part.name), ("run", "again"));
    assert_eq!(rules.search, "found");
    assert_eq!(rules.part.settings.proof_limit, Duration::from_secs(7));
    assert_eq!(rules.search_again, None);
    let rules = BetterRules::parse("run/again", "found", &["--search-again", "add"]).unwrap();
    assert_eq!(rules.search_again.as_deref(), Some("add"));
    assert!(BetterRules::parse("run", "found", &[]).is_err());
    assert!(BetterRules::parse("run/again", "found", &["--budget", "5"]).is_err());
}

/// Agents hear whether the rules that they start with come from the search too.
#[test]
fn the_start_says_whether_the_run_has_searched() {
    let logs = base::base("starting");
    let run = |more: &str| {
        let log = logs.join("run").join("log.jsonl");
        let mut lines = fs::read_to_string(&log).unwrap();
        lines += more;
        fs::write(&log, lines).unwrap();
        starting(&logs, "run")
    };
    assert_eq!(run(""), Ok(StartingRules::WithoutSearch));
    let number = lines_in(&logs.join("run")).unwrap().len();
    let searched = json!({
        "versions": search::Versions::current(), "limit_seconds": 1, "patterns": 1, "proved": 1,
        "undecided": 0, "milliseconds": 1,
    });
    let line = json!({ "number": number, "milliseconds": 0, "event": { "searched": searched } });
    assert_eq!(run(&format!("{line}\n")), Ok(StartingRules::WithSearch));
}

/// Every value is another one, so none can be in the wrong place.
const ALL: &str = "--claude c --claude-version 1.2 --model claude-haiku-5-5 --effort xhigh \
                   --budget 1000 --report-reserve 11 --round-budget 12 --area-limit 13 \
                   --orchestrator-limit 14 --rounds 15 --agents 16 --agents-per-round 17 \
                   --message-at 80 --attempts 18 --stuck-seconds 19 --stop-seconds 20 --seconds 60";

fn parse(place: &str, more: &str) -> Result<Options, String> {
    let text = format!("{ALL} {more}");
    Options::parse(place, &text.split_whitespace().collect::<Vec<_>>())
}

fn error(place: &str, more: &str) -> String {
    parse(place, more).err().expect("the options are wrong")
}

#[test]
fn each_option_becomes_its_setting() {
    let options = parse("r/faster", "").unwrap();
    assert_eq!((&*options.run, &*options.name), ("r", "faster"));
    assert!(!options.is_continued && options.from.is_none());
    let settings = &options.settings;
    assert_eq!((settings.budget, settings.entry_limit), (1000.0, 13.0));
    assert_eq!((settings.agents, settings.attempts), (16, 18));
    let times = [
        settings.stuck_after,
        settings.stop_time,
        options.harness.proof_limit,
    ];
    assert_eq!(times.map(|time| time.as_secs()), [19, 20, 60]);
    let numbers = Numbers {
        budget: Budget {
            whole: 1000.0,
            reserve: 11.0,
            for_a_round: 12.0,
        },
        raise_budget_to: None,
        rounds: 15,
        agents_in_a_round: 17,
        orchestrator_limit: 14.0,
        before_limit_share: 0.8,
    };
    assert_eq!(options.numbers, numbers);
    assert_eq!((options.unfinished, options.note_characters), (2, 10_000));
    assert_eq!(options.question_characters, 10_000);
    assert_eq!(options.open_questions, 5);
    assert_eq!(options.harness.proofs_at_once.get(), 16);
    assert_eq!(options.harness.check_limit.as_secs(), 600);
    assert!(!options.keeps_start_rules && !options.shows_shares);
    assert_eq!(options.removals_at_once.get(), 2);
    for start in ["", "--from r/b", "--continue"] {
        let options = parse("r/a", &format!("{start} {SHARES}")).unwrap();
        assert!(options.shows_shares && !options.keeps_start_rules);
    }

    let more = "--continue --raise-budget-to 2000 --unfinished 3 --note-characters 21 \
                --question-characters 22 --proofs-at-once 23 \
                --open-questions 24 --check-seconds 25";
    let options = parse("r/faster", more).unwrap();
    assert!(options.is_continued);
    assert_eq!(options.numbers.raise_budget_to, Some(2000.0));
    let optimizing = options.numbers.optimizing(StartingRules::WithSearch);
    assert_eq!(optimizing.raise_budget_to, Some(2000.0));
    assert_eq!((options.unfinished, options.note_characters), (3, 21));
    assert_eq!(options.question_characters, 22);
    assert_eq!(options.open_questions, 24);
    assert_eq!(options.harness.proofs_at_once.get(), 23);
    assert_eq!(options.harness.check_limit.as_secs(), 25);
    for start in ["--from r/b", "--continue"] {
        let options = parse("r/a", &format!("{start} {KEEP} {REMOVALS} 1")).unwrap();
        assert!(options.keeps_start_rules);
        assert_eq!(options.removals_at_once.get(), 1);
    }
    let options = parse("r/next", "--from r/faster").unwrap();
    assert_eq!(options.from.as_deref(), Some("faster"));
    assert_eq!(options.search_again, None);
    for more in ["--search-again x", "--search-again x --continue"] {
        let options = parse("r/a", more).unwrap();
        assert_eq!(options.search_again.as_deref(), Some("x"));
    }
}

#[test]
fn wrong_options_are_refused() {
    for (place, more, expected) in [
        (
            "faster",
            "",
            "an optimization is named <run>/<name>, and not faster",
        ),
        (
            "r/a",
            "--from b",
            "an optimization is named <run>/<name>, and not b",
        ),
        ("r/..", "", "`..` cannot be the name"),
        ("r/a/b", "", "`a/b` cannot be the name"),
        ("../a", "", "`..` cannot be the name"),
        ("r/", "", "`` cannot be the name"),
        ("r/compiler", "", "cannot be named `compiler`"),
        ("r/a", "--from r/..", "`..` cannot be the name"),
        ("r/a", "--from s/b", "the same run r, and not of s"),
        ("r/a", "--from r/b --continue", "exclude each other"),
        (
            "r/a",
            "--from r/b --search-again x",
            "--from and --search-again exclude each other",
        ),
        ("r/a", "--search-again x --search-again y", "--search-again"),
        ("r/a", "--raise-budget-to 9", "requires --continue"),
        ("r/a", "--group-size 3", "there is no option --group-size"),
        (
            "r/a",
            "--unfinished 0",
            "--unfinished must be a whole number above 0",
        ),
        ("r/a", "--removals-at-once 0", "--removals-at-once must be"),
        (
            "r/a",
            "--removals-at-once 3",
            "--removals-at-once must be 1 or 2, and not 3",
        ),
    ] {
        let error = error(place, more);
        assert!(error.contains(expected), "{error}");
    }
    let with = |old: &str, new: &str| {
        assert!(ALL.contains(old));
        let text = ALL.replace(old, new);
        let options = Options::parse("r/a", &text.split_whitespace().collect::<Vec<_>>());
        options.err().expect("the options are wrong")
    };
    let error = with("--message-at 80", "--message-at 100");
    assert_eq!(error, "--message-at must be below 100, and not 100");
    let error = with("--budget 1000", "--budget 22");
    assert!(error.contains("--budget is too small"), "{error}");
    // No number has a default that nobody decided.
    let words: Vec<_> = ALL.split_whitespace().collect();
    for option in words.chunks(2) {
        let error = with(&option.join(" "), "");
        assert_eq!(error, format!("{} is missing", option[0]));
    }
}

#[test]
fn does_not_start_without_the_visible_half() {
    let folder = common::folder("visible-half");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("visible-half.txt");
    let error = |path: &Path| visible_programs(path).err().expect("the list is wrong");
    let missing = error(&path);
    assert!(
        missing.starts_with(&path.display().to_string()),
        "{missing}"
    );
    assert!(missing.contains("no optimization starts"), "{missing}");
    // One that is there, but not complete.
    fs::write(&path, "# nothing\n").unwrap();
    let empty = error(&path);
    assert!(
        empty.contains("one group of each pair is visible"),
        "{empty}"
    );
}

/// Exactly one group of each pair is there.
#[test]
fn the_list_of_the_visible_half_fits_the_benchmark() {
    let groups = visible_programs(Path::new(VISIBLE)).unwrap();
    assert!(!groups.is_empty());
}

fn no_programs() -> List {
    List {
        groups: vec![],
        others: vec![],
    }
}

#[test]
fn the_programs_keep_their_groups() {
    let model = common::model("toymin");
    let folder = common::folder("programs");
    // Our own small programs, so that no test needs one of the benchmark.
    let instructions = benchmark::Instructions {
        smallest: 1,
        largest: 1,
        mean: 1,
    };
    let program = |name| benchmark::Program {
        suite: Suite::C.name(),
        name,
        instructions,
    };
    let group = |name, arithmetic, programs: &[&'static str]| Group {
        name,
        arithmetic,
        programs: programs.iter().copied().map(program).collect(),
    };
    let groups = [
        group("x", Arithmetic::Integer, &["crc32", "sort"]),
        group("y", Arithmetic::FloatingPoint, &["bitfields"]),
    ];
    let own = programs::programs().unwrap();
    let (list, left_out) = programs_of(model, &groups, &own, &folder).unwrap();
    // The command removes it afterwards.
    assert!(folder.is_dir());
    assert_eq!(left_out, [""; 0]);
    let names = |programs: &[measure::Program]| -> Vec<_> {
        programs
            .iter()
            .map(|program| program.name.clone())
            .collect()
    };
    let groups = list
        .groups
        .iter()
        .map(|group| (&*group.name, names(&group.programs)));
    let expected = [
        ("x", vec!["crc32".to_owned(), "sort".to_owned()]),
        ("y", vec!["bitfields".to_owned()]),
    ];
    assert_eq!(groups.collect::<Vec<_>>(), expected);
    let own: Vec<_> = own.iter().map(|file| stem(file).to_owned()).collect();
    assert_eq!(names(&list.others), own);
}

#[test]
fn a_name_that_a_group_has_twice_gets_its_suite() {
    let instructions = benchmark::Instructions {
        smallest: 1,
        largest: 1,
        mean: 1,
    };
    let programs = [("X", "same"), ("X", "other"), ("Y", "same")];
    let programs = programs.map(|(suite, name)| benchmark::Program {
        suite,
        name,
        instructions,
    });
    let mut group = Group {
        name: "g",
        arithmetic: Arithmetic::Integer,
        programs: programs.into(),
    };
    assert_eq!(names_in(&group), ["same (X)", "other", "same (Y)"]);
    // Two groups are not one.
    group.programs.pop();
    assert_eq!(names_in(&group), ["same", "other"]);
}

/// A program with one file.
fn program(name: &str, file: PathBuf, expected: &str) -> measure::Program {
    measure::Program {
        name: name.into(),
        files: vec![file],
        clang: vec![],
        linker: vec![],
        expected: Ok(expected.into()),
        options: sim::Options::steps(1000),
    }
}

#[test]
fn another_program_is_another_version() {
    let folder = common::folder("versions");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("a.c");
    fs::write(&file, "1").unwrap();
    let version = |name: &str, expected: &str| {
        let list = List {
            others: vec![program(name, file.clone(), expected)],
            ..no_programs()
        };
        version_of_programs(&list).unwrap()
    };
    let before = version("a", "x");
    assert_eq!(before, version("a", "x"));
    assert_ne!(before, version("b", "x"));
    assert_ne!(before, version("a", "y"));
    assert_ne!(before, version_of_programs(&no_programs()).unwrap());
    let group = |arithmetic| {
        let programs = vec![program("a", file.clone(), "x")];
        let groups = vec![measure::Group {
            name: "g".into(),
            arithmetic,
            programs,
        }];
        let others = vec![];
        version_of_programs(&List { groups, others }).unwrap()
    };
    assert_ne!(group(Arithmetic::Integer), group(Arithmetic::FloatingPoint));
    fs::write(&file, "2").unwrap();
    assert_ne!(before, version("a", "x"));
}

#[test]
fn starts_and_continues_only_the_same() {
    let model = common::model("toymin");
    let logs = base::base("command");
    let rules = logs.join("rules");
    let stand_in = compiler::StandIn::new(model, &logs.join("stand-in"));
    let measuring = Measuring {
        compiler: stand_in.compiler.clone(),
        list: no_programs(),
        left_out: vec!["x: needs more".into()],
    };
    let open = |place: &str, more: &str| {
        let options = parse(place, more).unwrap();
        let is_continued = options.is_continued;
        options.open(model, (&logs, &rules), measuring.clone(), is_continued)
    };
    let refused = |place, more| open(place, more).err().expect("it cannot start");
    let error = refused("run/a", "");
    assert!(error.contains("fetch-llvm.sh"), "{error}");
    let builtins = stand_in.compiler.source.join(BUILTINS);
    fs::create_dir_all(&builtins).unwrap();
    fs::write(builtins.join("a.c"), "1").unwrap();
    refused("run/a", "--continue");
    drop(open("run/a", "").unwrap());
    refused("run/a", "");
    let run = open("run/a", "--continue").unwrap();
    // Another process works on it.
    refused("run/a", "--continue");
    // Agents of another model have worked on it.
    let began = harness::log::RunnerEvent::Began {
        version: "1.2".into(),
        model: "claude-another-1".into(),
        cache: "5m".into(),
        variables: vec![],
        settings: None,
    };
    run.record_runner(began).unwrap();
    drop(run);
    let calculations = Calculations::until_the_program_ends();
    let error = parse("run/a", "--continue").unwrap().let_agents_work(
        (model, &calculations),
        (&logs, &rules),
        &measuring,
        &Interrupts::listen().unwrap(),
    );
    let error = error.unwrap_err();
    assert!(error.contains("claude-another-1"), "{error}");
    assert_eq!(starting(&logs, "run"), Ok(StartingRules::WithoutSearch));
    drop(open("run/b", "--from run/a").unwrap());
    let first = |name: &str| {
        let log = fs::read_to_string(logs.join("run").join(name).join("log.jsonl")).unwrap();
        log.lines().next().unwrap().to_owned()
    };
    assert!(first("b").contains(r#""from":"a""#));
    assert!(!first("a").contains(r#""from""#));
    assert!(first("a").contains(r#""left_out":["x: needs more"]"#));

    fs::write(builtins.join("a.c"), "2").unwrap();
    let error = refused("run/b", "--continue");
    assert!(error.contains("LLVM"), "{error}");
    fs::write(builtins.join("a.c"), "1").unwrap();

    // A log that another version of the simulator wrote.
    let log = logs.join("run/a/log.jsonl");
    let version = &measured_versions(model, &measuring).unwrap()["the simulator"];
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains(version));
    fs::write(&log, text.replace(version, "another")).unwrap();
    let error = refused("run/a", "--continue");
    assert!(error.contains("the simulator"), "{error}");
}

/// The option reaches the start, which builds and measures with the rule that was found.
#[test]
fn starts_with_a_rule_that_was_searched_again() {
    let model = common::model("toymin");
    let logs = base::base("command-again");
    let rules = logs.join("rules");
    base::proved_by_another_prover(&logs, &[(base::ADD, base::WRONG_ADD)]);
    let stand_in = compiler::StandIn::new(model, &logs.join("stand-in"));
    let builtins = stand_in.compiler.source.join(BUILTINS);
    fs::create_dir_all(&builtins).unwrap();
    fs::write(builtins.join("a.c"), "1").unwrap();
    let measuring = Measuring {
        compiler: stand_in.compiler.clone(),
        list: no_programs(),
        left_out: vec![],
    };
    let open = |more: &str| {
        let options = parse("run/a", more).unwrap();
        let is_continued = options.is_continued;
        options.open(model, (&logs, &rules), measuring.clone(), is_continued)
    };
    let found = |run: Optimization| {
        let lines = lines_in(run.folder()).unwrap();
        let Event::Optimizes(first) = &lines[0].event else {
            panic!("no start");
        };
        let again = first.searched_again.clone().unwrap();
        assert!(run.rules().unwrap().contains(&again.new));
        again
    };
    let first = found(open("--search-again add").unwrap());
    assert_eq!(first.old_name, "add");
    // The command opens it again with the same options.
    for more in ["--continue", "--continue --search-again add"] {
        assert_eq!(found(open(more).unwrap()), first);
    }
    // Last, because nobody can use the run after this.
    let options = parse("run/b", "").unwrap();
    let error = options.open(model, (&logs, &rules), measuring.clone(), false);
    let error = error.err().expect("the prover refuses a rule");
    assert!(error.contains("SERIOUS MISTAKE"), "{error}");
}

#[test]
fn an_old_program_does_not_build_a_newer_llvm() {
    same_llvm(Path::new(ROOT)).unwrap();
    let folder = common::folder("same-llvm");
    for (name, text) in LLVM {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    same_llvm(&folder).unwrap();
    for (name, text) in LLVM {
        fs::write(folder.join(name), format!("{text}\n")).unwrap();
        let error = same_llvm(&folder).unwrap_err();
        assert!(error.starts_with(name), "{error}");
        fs::write(folder.join(name), text).unwrap();
    }
}
