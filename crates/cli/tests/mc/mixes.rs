//! Compiles the C programs with random mixes of rules and hard conditions, which
//! hidden options of the generated compiler make. This looks for mistakes in the
//! C++ templates. It does not show that proved rules work together.
//!
//! `VB_SEEDS=FIRST..END` tests other seeds. `VB_MIX` repeats a single case: a
//! failure prints the command.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

use ::rules::Action;
use model::TargetModel;
use programs::{in_parallel, programs, stem};
use rand::{SeedableRng, rngs::StdRng};

use crate::{
    combines::{after_pass, chain, named, source},
    refused::TOO_MANY_LONG_JUMPS,
    rules,
    run::{Test, compile_c, expected_output, run_all},
    test_rules,
    tools::Tools,
};

const SEEDS: Range<u64> = 0..5;
const LEVELS: [&str; 4] = ["-O2", "-Os", "-O1", "-O0"];
/// The option that leaves only some registers.
const FEW_REGISTERS: &str = "-test-registers=";
/// What LLVM says if a function needs more registers than it may use.
const TOO_FEW_REGISTERS: &str = "ran out of registers during register allocation";

/// A program and the options to compile it with.
struct Case {
    program: String,
    options: Vec<String>,
}

impl Case {
    /// The conditions take turns, so that a few seeds have each one and all together.
    /// `combines` is what [`Combines::option`] returns.
    fn new(
        triple: &str,
        seed: u64,
        index: usize,
        program: &str,
        combines: Option<&String>,
    ) -> Self {
        let level = LEVELS[(seed as usize + index) % LEVELS.len()];
        let mut options = vec![level.into(), format!("-{triple}-test-seed={seed}")];
        let round = (seed / 5) as usize;
        let frame_bytes = match program {
            // It is 800 calls deep, and the stack has 1 MiB.
            "recursion" => 1000,
            _ => [5000, 100, 2000][round % 3],
        };
        let conditions = [
            ("registers", [6, 4, 8, 5][round % 4]),
            ("frame-bytes", frame_bytes),
            ("reach", [256, 1024, 128][round % 3]),
        ];
        for (kind, (name, value)) in conditions.iter().enumerate() {
            if [kind as u64 + 1, 4].contains(&(seed % 5)) {
                options.push(format!("-{triple}-test-{name}={value}"));
            }
        }
        options.extend(combines.cloned());
        Self {
            program: program.into(),
            options,
        }
    }

    /// What `VB_MIX` has.
    fn parse(text: &str) -> Self {
        let mut words = text.split_whitespace().map(String::from);
        Self {
            program: words.next().expect("VB_MIX begins with a program"),
            options: words.collect(),
        }
    }

    fn text(&self) -> String {
        format!("{} {}", self.program, self.options.join(" "))
    }

    fn repeat(&self, isa: &str, tools: &Tools) -> String {
        format!(
            "\n  repeat with: VB_MIX='{}' VB_ISA={isa} VB_BIN={} \\\n    \
             cargo test --package cli --test mc -- --ignored --nocapture random_mixes",
            self.text(),
            tools.bin.display()
        )
    }

    /// The options for Clang, which passes those of the generated target on. `used`
    /// is the option that makes the compiler write down the rules it uses.
    fn arguments<'a>(&'a self, used: Option<&'a str>) -> Vec<&'a str> {
        let (level, others) = self.options.split_first().expect("a level");
        // Otherwise LLVM can give up its search, and does not say whether the registers are
        // too few or whether it only stopped too early.
        let has_few = others.iter().any(|option| option.contains(FEW_REGISTERS));
        let search = has_few.then_some("-exhaustive-register-search");
        let others = others.iter().map(String::as_str).chain(search).chain(used);
        [&**level]
            .into_iter()
            .chain(others.flat_map(|option| ["-mllvm", option]))
            .collect()
    }

    /// The text of the error, if the compiler refused the program for a reason that a
    /// condition allows. A crash is never one. LLVM goes on after this error, so another
    /// one can follow it, and must not be skipped with it.
    fn why_too_hard(&self, error: &str) -> Option<&'static str> {
        // The error that each condition allows.
        let allowed = [
            (FEW_REGISTERS, TOO_FEW_REGISTERS),
            ("-test-reach=", TOO_MANY_LONG_JUMPS),
        ];
        let reason = |line: &str| {
            let is_allowed = |condition| self.options.iter().any(|text| text.contains(condition));
            let mut known = allowed.iter().filter(|(_, text)| line.contains(text));
            known.find_map(|(condition, text)| is_allowed(condition).then_some(*text))
        };
        let is_error = |line: &&str| line.to_lowercase().contains("error:");
        let reasons: Option<Vec<_>> = error.lines().filter(is_error).map(reason).collect();
        let first = reasons?.first().copied()?;
        (!error.contains("Stack dump")).then_some(first)
    }
}

/// The `combine` rules that the mixes use.
struct Combines {
    /// Of the rule file. The compiler applies them without an option.
    usual: Vec<String>,
    /// The right ones that this compiler has only for tests, or that are not in the file.
    for_tests: Vec<&'static str>,
}

impl Combines {
    fn new(isa: &str, model: &TargetModel) -> Self {
        let rules = rules::read(isa, model).rules.into_iter();
        let usual = rules.filter(|rule| matches!(rule.action, Action::Combine(_)));
        let mut for_tests = vec![];
        if rules::has_test_rules(isa) {
            for_tests = test_rules::mixed_combines();
        }
        Self {
            usual: usual.map(|rule| rule.name).collect(),
            for_tests,
        }
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        let usual = self.usual.iter().map(String::as_str);
        usual.chain(self.for_tests.iter().copied())
    }

    /// The compiler has wrong rules beside those for tests, so it must know which to apply.
    /// It then leaves out all others, so this names those of the file too.
    fn option(&self, model: &TargetModel) -> Option<String> {
        let names: Vec<_> = self.names().collect();
        (!self.for_tests.is_empty()).then(|| named(model, &names))
    }
}

/// The results of the mixes that were not skipped, and why the others were. If all
/// were, nothing was tested.
fn without_skipped<T>(found: Vec<Result<T, &'static str>>) -> Vec<T> {
    let all = found.len();
    let mut kept = vec![];
    let mut skipped = BTreeMap::<_, usize>::new();
    for one in found {
        match one {
            Ok(one) => kept.push(one),
            Err(why) => *skipped.entry(why).or_default() += 1,
        }
    }
    for (why, count) in skipped {
        println!("skipped {count} mixes: {why}");
    }
    assert!(!kept.is_empty(), "all {all} mixes were skipped");
    kept
}

fn seeds() -> Range<u64> {
    let Ok(text) = std::env::var("VB_SEEDS") else {
        return SEEDS;
    };
    let bounds = text.split_once("..").and_then(|(first, end)| {
        let [first, end] = [first, end].map(str::parse);
        Some(first.ok()?..end.ok()?)
    });
    bounds.expect("VB_SEEDS is FIRST..END")
}

fn used_option(model: &TargetModel, file: &Path) -> String {
    format!("-{}-test-used-rules={}", model.names.triple, file.display())
}

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    let files = programs().unwrap();
    let combines = Combines::new(isa, model);
    let named = combines.option(model);
    let cases: Vec<_> = match std::env::var("VB_MIX") {
        Ok(text) => vec![Case::parse(&text)],
        Err(_) => seeds()
            .flat_map(|seed| {
                let programs = files.iter().enumerate();
                let named = &named;
                programs.map(move |(index, file)| {
                    Case::new(&model.names.triple, seed, index, stem(file), named.as_ref())
                })
            })
            .collect(),
    };
    let expected = expected_output(tools, "mixes-", &files);
    let numbers: Vec<_> = (0..cases.len()).collect();
    let found = in_parallel(&numbers, |&number| {
        let case = &cases[number];
        let index = files.iter().position(|file| stem(file) == case.program);
        let index = index.unwrap_or_else(|| panic!("no program {}", case.program));
        let file = &files[index..=index];
        let prefix = format!("mix{number}-");
        // A file for each mix, so that the rules of skipped ones do not count.
        let used = tools.path(&format!("{prefix}used-rules"));
        let _ = fs::remove_file(&used);
        let option = used_option(model, &used);
        let object = compile_c(tools, &prefix, file, &case.arguments(Some(&option))).remove(0);
        if let Err(error) = &object
            && let Some(why) = case.why_too_hard(error)
        {
            return Err(why);
        }
        let test = Test {
            name: format!("{prefix}{}", case.program),
            objects: object.map(|object| vec![object]),
            expected: Some(expected[index].clone()),
            options: &[],
            is_large: false,
            excuse: None,
            note: case.repeat(isa, tools),
        };
        Ok((test, fs::read_to_string(&used).unwrap_or_default()))
    });
    let (tests, used): (Vec<_>, Vec<_>) = without_skipped(found).into_iter().unzip();

    let used: BTreeSet<_> = used.iter().flat_map(|names| names.lines()).collect();
    let rules = rules::read(isa, model).rules;
    let others = rules
        .iter()
        .filter(|rule| !matches!(rule.action, Action::Combine(_)));
    for (kind, names) in [
        (
            "selection and `rewrite` rules",
            others.map(|rule| &*rule.name).collect::<Vec<_>>(),
        ),
        ("`combine` rules", combines.names().collect()),
    ] {
        let unused: Vec<_> = names.iter().filter(|name| !used.contains(*name)).collect();
        let [count, all] = [unused.len(), names.len()];
        println!("{count} of {all} {kind} in no mix: {unused:?}");
    }
    run_all(isa, model, tools, "mixes", &tests);
}

/// Each option must change the code of a program. Otherwise the mixes could pass
/// because they only compile the normal program again.
pub fn check_options(isa: &str, model: &TargetModel, tools: &Tools) {
    let files = programs().unwrap();
    let index = files.iter().position(|file| stem(file) == "sha256");
    let index = index.expect("a program");
    let compile = |name: &str, options: &[String]| {
        let options = [&["-O2".to_owned()], options].concat();
        let case = Case {
            program: "sha256".into(),
            options,
        };
        let prefix = format!("options-{name}-");
        let file = &files[index..=index];
        let object = compile_c(tools, &prefix, file, &case.arguments(None)).remove(0);
        fs::read(object.unwrap_or_else(|error| panic!("{}: {error}", case.text()))).unwrap()
    };
    let normal = compile("normal", &[]);
    // Without this, a difference would not show that the option is the reason.
    assert!(normal == compile("again", &[]), "two runs differ");

    // This seed has all conditions. The first option is the level.
    let all = Case::new(&model.names.triple, 4, index, "sha256", None).options;
    let options = &all[1..];
    assert_eq!(options.len(), 4, "{options:?}");
    let without_effect: Vec<_> = options
        .iter()
        .enumerate()
        .filter(|(number, option)| {
            normal == compile(&number.to_string(), std::slice::from_ref(option))
        })
        .map(|(_, option)| option)
        .collect();
    assert!(
        without_effect.is_empty(),
        "these options do not change sha256: {without_effect:?}"
    );
    check_random_steps(isa, model, tools);
}

/// The seed must change the steps of `combine` rules, but only the first ones.
fn check_random_steps(isa: &str, model: &TargetModel, tools: &Tools) {
    let combines = Combines::new(isa, model);
    let Some(all) = combines.option(model) else {
        println!("{isa} has no `combine` rules for tests");
        return;
    };
    let triple = &model.names.triple;
    let mut rng = StdRng::seed_from_u64(7);
    let first = chain(&mut rng, "f", 40);
    // The same function with another name, and one where the usual rule saves something.
    let second = first.replace("@f(", "@g(");
    let body = "%o = or i32 %a, 77\n %n = and i32 %a, 77\n %x = sub i32 %o, %n\n ret i32 %x";
    let input = [first, second, source("usual", body)].concat();
    let input = tools.write("random-steps.ll", &input);
    let run = |rules: &String, options: &[&str]| {
        let options = options
            .iter()
            .map(|option| format!("-{triple}-test-{option}"));
        let options: Vec<_> = options.chain([rules.clone()]).collect();
        let given: Vec<_> = options.iter().map(String::as_str).collect();
        let limits = tools.fails_at_limit(&given);
        after_pass(model, tools, &input, &[options, limits].concat())
    };
    let after = |options: &[&str]| run(&all, options);
    // This rule does not fit anywhere here.
    let without = run(&named(model, &["saturating_by_0"]), &["compare-combines"]);
    let usual = after(&["compare-combines"]);
    assert_ne!(usual, without, "no usual step");
    let [first, second] = [1, 2].map(|seed| after(&[&format!("seed={seed}")]));
    assert!(first != usual && second != usual, "no random step");
    assert_ne!(first, second, "the seed changes no step");
    assert_eq!(first, after(&["seed=1"]), "two runs differ");
    assert_eq!(after(&["seed=1", "random-combines=0"]), usual);
    // Random steps need a known cost too, and no search ends after one step.
    assert_eq!(after(&["seed=1", "cost-steps=1"]), without);

    // The choice also depends on the function, so equal ones get different steps.
    let equal = |output: &str| {
        let bodies = output.split("\nbody:").skip(1);
        let bodies: Vec<_> = bodies.map(|body| body.split("\n...").next()).collect();
        assert_eq!(bodies.len(), 3, "{output}");
        bodies[0] == bodies[1]
    };
    assert!(equal(&usual), "{usual}");
    assert!(!equal(&first), "the order is the same everywhere: {first}");

    // No random steps may reach the limit for all steps. It is lowest for functions with few
    // operations. Each rule is alone too, so that no other one takes its place.
    let bodies = [
        "%x = xor i32 %a, %b\n ret i32 %x",
        "%x = xor i32 %a, 5\n ret i32 %x",
        "%x = add i32 %a, %b\n ret i32 %x",
        "%x = add i32 %a, 5\n ret i32 %x",
        "%x = sub i32 %a, %b\n ret i32 %x",
        "%x = and i32 %a, %b\n ret i32 %x",
        "%x = and i32 %a, 5\n ret i32 %x",
        "%x = shl i32 %a, %b\n ret i32 %x",
        "%p = inttoptr i32 %a to ptr\n %x = load i32, ptr %p\n ret i32 %x",
    ];
    let numbered = bodies.iter().enumerate();
    let returning = numbered.map(|(number, body)| source(&format!("f{number}"), body));
    // Without a result, there are even fewer.
    let others = "@g = global i32 0\n\
        define void @load() {\n %x = load volatile i32, ptr @g\n ret void\n}\n\
        define void @through(ptr %p) {\n %x = load volatile i32, ptr %p\n ret void\n}\n\
        define void @load16(ptr %p) {\n %x = load volatile i16, ptr %p\n \
        %y = sext i16 %x to i32\n store i32 %y, ptr @g\n ret void\n}\n\
        define void @store(ptr %p, i32 %a) {\n store i32 %a, ptr %p\n ret void\n}\n";
    let smallest = tools.write(
        "smallest-steps.ll",
        &returning.chain([others.into()]).collect::<String>(),
    );
    let names: Vec<_> = combines.names().collect();
    let mut failures = vec![];
    for rules in std::iter::once(&names[..]).chain(names.chunks(1)) {
        for seed in SEEDS {
            let mut options = vec![named(model, rules), format!("-{triple}-test-seed={seed}")];
            options.extend(tools.fails_at_limit(&[]));
            let options = options.iter().map(String::as_str);
            let options: Vec<_> = ["-O2", "-o", "-"].into_iter().chain(options).collect();
            match tools.try_llc(&options, &smallest) {
                Ok(run) if run.success => {}
                Ok(run) => failures.push(format!("{rules:?}, seed {seed}: {}", run.errors)),
                Err(error) => failures.push(format!("{rules:?}, seed {seed}: {error}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A wrong result must fail, and the message must say how to repeat the case.
pub fn check_mistakes(isa: &str, model: &TargetModel, tools: &Tools) {
    let files = programs().unwrap();
    let index = files.iter().position(|file| stem(file) == "crc32").unwrap();
    let named = Combines::new(isa, model).option(model);
    // This seed has all conditions.
    let case = Case::new(&model.names.triple, 4, index, "crc32", named.as_ref());
    let used = used_option(model, &tools.path("mistakes-used-rules"));
    let file = &files[index..=index];
    let object = compile_c(tools, "mistake-", file, &case.arguments(Some(&used))).remove(0);
    let test = Test {
        name: "crc32".into(),
        objects: object.map(|object| vec![object]),
        expected: Some(Ok(b"not what it prints\n".into())),
        options: &[],
        is_large: false,
        excuse: None,
        note: case.repeat(isa, tools),
    };
    let run = || run_all(isa, model, tools, "mistakes", &[test]);
    let panic = catch_unwind(AssertUnwindSafe(run)).expect_err("the result is wrong");
    let message = panic.downcast::<String>().expect("a message");
    assert!(message.contains("wrong output"), "{message}");
    let start = message.find("VB_MIX='").expect("a command") + "VB_MIX='".len();
    let text = message[start..].split('\'').next().unwrap();
    assert_eq!(Case::parse(text).options, case.options);
    for condition in ["seed=4", "registers=", "frame-bytes=", "reach="] {
        assert!(text.contains(condition), "{text}");
    }
}

#[test]
fn only_errors_of_the_conditions_are_skipped() {
    let far = format!("error: in function 'main': {TOO_MANY_LONG_JUMPS}");
    let short = Case::parse("sort -O2 -x-test-seed=1 -x-test-reach=128");
    assert_eq!(short.why_too_hard(&far), Some(TOO_MANY_LONG_JUMPS));
    let error = format!("error: {TOO_FEW_REGISTERS} in function 'main'");
    let hard = Case::parse("sort -O2 -x-test-seed=1 -x-test-registers=4");
    let easy = Case::parse("sort -O2 -x-test-seed=1");
    assert_eq!(hard.why_too_hard(&error), Some(TOO_FEW_REGISTERS));
    assert_eq!(easy.why_too_hard(&error), None);
    // Each condition allows only its own error.
    assert_eq!(hard.why_too_hard(&far), None);
    assert_eq!(short.why_too_hard(&error), None);
    assert_eq!(short.why_too_hard(&format!("{far}\n{error}")), None);
    assert!(
        hard.why_too_hard(&format!("{error}\n{error}\n2 errors generated."))
            .is_some()
    );
    for other in [
        "error: the rule X does not fit any more",
        "fatal error: error in backend: another one",
        "LLVM ERROR: another one",
    ] {
        assert_eq!(
            hard.why_too_hard(&format!("{error}\n{other}")),
            None,
            "{other}"
        );
        assert_eq!(
            hard.why_too_hard(&format!("{other}\n{error}")),
            None,
            "{other}"
        );
    }
    assert_eq!(hard.why_too_hard(TOO_FEW_REGISTERS), None);
    assert_eq!(
        hard.why_too_hard("error: Incomplete scavenging after 2nd pass"),
        None
    );
    assert_eq!(
        hard.why_too_hard(&format!("{error}\nStack dump:\n0. clang")),
        None
    );
}

#[test]
fn few_registers_need_the_whole_search() {
    let arguments = |text: &str| Case::parse(text).arguments(None).join(" ");
    let search = "-mllvm -exhaustive-register-search";
    let few = "sort -O2 -x-test-seed=1 -x-test-registers=6 -x-test-reach=128";
    assert!(arguments(few).ends_with(search));
    assert!(!arguments("sort -O2 -x-test-seed=1 -x-test-reach=128").contains(search));
}

#[test]
fn skipped_mixes_are_left_out() {
    assert_eq!(
        without_skipped(vec![
            Err(TOO_FEW_REGISTERS),
            Ok(1),
            Err(TOO_MANY_LONG_JUMPS),
            Ok(2)
        ]),
        [1, 2]
    );
}

#[test]
#[should_panic(expected = "all 2 mixes were skipped")]
fn a_run_with_only_skipped_mixes_fails() {
    without_skipped::<()>(vec![Err(TOO_FEW_REGISTERS); 2]);
}
