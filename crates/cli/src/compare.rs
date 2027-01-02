//! `vb compare-compilers`: the code of our compiler with several sets of rules, beside that of a
//! mature compiler, on the visible half of the benchmark. It calls no LLM.
//!
//! **No agent of a run may see these numbers.** So nothing that makes a prompt or an answer of a
//! tool can use this module: it belongs to the program `vb`, and no crate depends on that.
use std::{
    fmt::Write,
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Error, Result, anyhow, bail};
use cli::{
    benchmark::{LIST, not_measured},
    generate::read_rules,
    rule_files::RuleSource,
    unseen::Scope,
};
use harness::{Compiler, Trials, built_with};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;
use programs::{
    is_from_outside,
    measure::{
        Comparison, LEVELS, List, Measure, Measured, OMIT_FRAME_POINTER, Problem, Ratios, Rules,
        Totals, library,
    },
};
use proofs::UNPROVED;
use sha2::{Digest, Sha256};

use super::{
    optimization::{ROOT, VISIBLE, programs_of, same_llvm, visible_programs},
    run::built_from,
};

pub const COMMAND: &str = "compare-compilers";

/// Where the files of all comparisons are.
const FOLDER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/compare-compilers"
);

const MATURE: &str = "mature compiler";

#[derive(Debug, PartialEq)]
pub struct Options {
    /// The name of each version, and the folder of its rules.
    versions: Vec<(String, PathBuf)>,
}

/// What all versions have in common.
struct Common {
    list: List,
    /// LLVM's source, which has compiler-rt.
    source: PathBuf,
}

impl Options {
    pub fn parse(arguments: &[&str]) -> Result<Self, String> {
        let versions = versions(arguments)?;
        match versions.is_empty() {
            true => Err("there are no rules to compare".into()),
            false => Ok(Self { versions }),
        }
    }

    /// Builds our compiler, measures all versions, and gives the report.
    pub fn run(
        &self,
        scope: &Scope<'_>,
        model: &TargetModel,
        machine_number: u16,
    ) -> Result<String> {
        same_llvm(Path::new(ROOT)).map_err(Error::msg)?;
        let isa = &model.machine.name;
        let mut about = format!(
            "{isa}, our compiler from commit {}.\nOptions besides the level: \
             {OMIT_FRAME_POINTER}.\n\nThe rules:\n\n",
            commit()
        );
        let sets = self.versions.iter().map(|(name, folder)| {
            // This measures code, and does not decide whether rules count as proved. So it takes
            // the same rules as the tests, and asks the prover for what no valid proof says.
            let source = RuleSource::for_tests(folder, false);
            let (rules, note) = read_rules(scope, model, &source, isa)?;
            let file = source.file(model);
            about.push_str(&about_rules(name, &file, &scope.read(&file)?, &note));
            Ok((name, rules))
        });
        let sets = sets.collect::<Result<Vec<_>>>()?;

        // An earlier build could be of another LLVM. What is still right is not built again.
        let (folder, _lock) = take_folder(&Path::new(FOLDER).join(isa), &["compiler", "files"])?;
        let files = folder.join("files");
        let visible = visible_programs(Path::new(VISIBLE)).map_err(Error::msg)?;
        let too_long = not_measured(LIST, &fs::read_to_string(VISIBLE)?).map_err(Error::msg)?;
        let host = files.join("host");
        let (list, mut left_out) = programs_of(model, &visible, &[], &host).map_err(Error::msg)?;
        left_out.extend(too_long);

        let build = build_name(isa, "compare")?;
        let compiler = Compiler::of_run(&folder, &build, machine_number).map_err(Error::msg)?;
        let abi = compiler.abi(model);
        let ours = compiler.build.join("bin");
        let common = Common {
            list,
            source: compiler.source.clone(),
        };
        // `false`: at the limit of combining steps, it goes on, as the compiler of a user does.
        let trials = Trials::new(model, folder.join("compiler"), compiler, false);
        let mut measured = vec![];
        for (version, (name, set)) in (0..).zip(&sets) {
            eprintln!("{name}: builds the compiler");
            let side = built_with(&trials, (set, version), &mut vec![]).map_err(Error::msg)?;
            if let Some(warning) = side.warning() {
                about.push_str(&format!("- {name}: {warning}\n"));
            }
            check_library(name, side.failed())?;
            // For the small example of trial/run.sh.
            let options = side.rules().options.join("\n");
            fs::write(folder.join("options.txt"), options + "\n")?;
            let clang = format!("{}\n{}\n", ours.display(), side.rules().tools.triple());
            fs::write(folder.join("clang.txt"), clang)?;
            let results = folder.join("ours.txt");
            for (tag, options) in VARIANTS {
                let mut rules = side.rules();
                if !options.is_empty() {
                    // The library functions get the same options.
                    rules.library.clear();
                    let triple = rules.tools.triple().to_owned();
                    for option in options {
                        let option = option.replace("TRIPLE", &triple);
                        rules.options.extend(["-mllvm".to_owned(), option]);
                    }
                }
                let name = format!("{name}, {tag}");
                let one = measure(&name, &common, (model.machine, &abi), rules, &results)?;
                measured.push((name, one));
            }
        }
        let mut text = about;
        for versions in measured.chunks(VARIANTS.len()) {
            text.push_str(&trial(&common.list, versions).map_err(Error::msg)?);
        }
        text.push_str(&format!("{} left out\n", left_out.len()));
        Ok(text)
    }
}

/// Without the scheduler, as a subtarget with `enableMachineScheduler` would turn it on, and
/// the same where no instruction waits for a load.
const VARIANTS: [(&str, &[&str]); 3] = [
    ("off", &[]),
    ("on", &["-enable-misched=true", "-join-globalcopies=true"]),
    (
        "on, latency 1",
        &[
            "-enable-misched=true",
            "-join-globalcopies=true",
            "-TRIPLE-trial-unit-latency",
        ],
    ),
];

/// Each variant divided by the first. Only means, numbers of programs and the largest loss.
fn trial(list: &List, versions: &[(String, Measured)]) -> Result<String, String> {
    let mut text = String::new();
    for (name, measured) in versions {
        for failure in failures(name, measured) {
            text.push_str(&format!("FAILED {failure}\n"));
        }
    }
    let all: Vec<_> = versions.iter().map(|(_, m)| m.clone()).collect();
    let (counted, all) = list.only_with_results(&all)?;
    for ((name, _), new) in versions.iter().zip(&all).skip(1) {
        let c = Comparison::of(&counted, &all[0], new, vec![])?;
        for (level, totals) in c.totals.iter().enumerate() {
            let means = totals.as_ref().and_then(|t| t.all).ok_or("no mean")?;
            let ratios: Vec<_> = c.programs.iter().filter_map(|p| p.ratios(level)).collect();
            for (what, mean, of) in [
                ("cycles", means.cycles, (|r| r.cycles) as fn(&Ratios) -> f64),
                ("bytes", means.size, |r| r.size),
            ] {
                let each: Vec<_> = ratios.iter().map(of).collect();
                let better = each.iter().filter(|r| **r < 1.0).count();
                let worse = each.iter().filter(|r| **r > 1.0).count();
                let most = each.iter().copied().fold(1.0, f64::max);
                text.push_str(&format!(
                    "RESULT {name} | {what} {} | mean {mean:.4} | {better} better, {worse} worse \
                     of {} in {} groups | largest loss {most:.4}\n",
                    LEVELS[level],
                    each.len(),
                    counted.groups.len()
                ));
            }
        }
    }
    Ok(text)
}

/// The name of each version, and the folder of its rules.
pub fn versions(arguments: &[&str]) -> Result<Vec<(String, PathBuf)>, String> {
    let mut versions = vec![];
    for argument in arguments {
        let version = argument.split_once('=');
        let is_right = |(name, folder): &(&str, &str)| {
            !name.is_empty() && !name.starts_with('-') && !folder.is_empty()
        };
        let Some((name, folder)) = version.filter(is_right) else {
            return Err(format!("{argument} is not <name>=<directory>"));
        };
        if versions.iter().any(|(other, _)| other == name) {
            return Err(format!("there are two versions {name}"));
        }
        versions.push((name.to_owned(), folder.into()));
    }
    Ok(versions)
}

/// As `sha256sum` gives it.
pub fn sha256(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Makes a folder for one comparison at a time, and gives its full path and the lock, which
/// ends with the file. Deletes the folders in it with these names.
pub fn take_folder(folder: &Path, old: &[&str]) -> Result<(PathBuf, File)> {
    fs::create_dir_all(folder)?;
    let folder = folder.canonicalize()?;
    let lock = File::create(folder.join("lock.txt"))?;
    lock.try_lock()
        .map_err(|error| anyhow!("another comparison uses {}: {error}", folder.display()))?;
    for old in old.iter().map(|name| folder.join(name)) {
        if old.exists() {
            fs::remove_dir_all(&old).with_context(|| old.display().to_string())?;
        }
    }
    Ok((folder, lock))
}

/// The name of a build of LLVM for `what`. Each worktree has its own.
pub fn build_name(isa: &str, what: &str) -> Result<String> {
    let worktree = Path::new(ROOT).canonicalize()?;
    let worktree = worktree.file_name().unwrap_or_default().to_string_lossy();
    Ok(format!("{isa}.{what}-{worktree}"))
}

/// Compiles the library functions and all programs, and runs these. The numbers stay in the
/// file `results`, so that a second comparison does not run the same linked program again.
fn measure(
    name: &str,
    common: &Common,
    (machine, abi): (&Machine, &Abi),
    mut rules: Rules,
    results: &Path,
) -> Result<Measured> {
    eprintln!("{name}: compiles and runs the programs");
    // Our compiler has made them already.
    if rules.library.is_empty() {
        let library = library(&common.source, &rules.tools, &rules.options).map_err(Error::msg)?;
        check_library(name, &library.failed)?;
        rules.library = library.objects;
    }
    let is_first = !results.exists();
    let measure = Measure::new(machine, abi).map_err(Error::msg)?;
    let (measure, problem) = measure.with_file(results).map_err(Error::msg)?;
    if let Some(problem) = problem.filter(|_| !is_first) {
        eprintln!("earlier results are not used: {problem}");
    }
    let measured = measure.measure(&common.list, &rules).map_err(Error::msg)?;
    for (_, _, failure) in measured.failures() {
        eprintln!("{name}: {}", failure.text);
        // That a mature compiler does not end is only a reason to leave the program out.
        if failure.problem == Problem::Stopped && name != MATURE {
            bail!("{name}: a time limit or something else stopped a program, so nothing counts");
        }
    }
    eprintln!("{name}: {} s", measured.time.as_secs());
    Ok(measured)
}

/// Names the library functions that do not compile. A program that needs one cannot be linked,
/// and is left out. Fails if a time limit or something else stopped the compiler.
pub fn check_library(name: &str, failed: &[(String, String)]) -> Result<()> {
    for (function, error) in failed {
        if is_from_outside(error) {
            bail!("{name}: {function}: {error}");
        }
        eprintln!("{name}: the function {function}: {error}");
    }
    Ok(())
}

/// Which rules a version has, and which of them have no valid proof. `note` is what
/// [`read_rules`] says about them.
fn about_rules(name: &str, file: &Path, text: &str, note: &str) -> String {
    let hash = sha256(text);
    let mut about = format!("- {name}: {}, SHA-256 {hash}\n", file.display());
    for line in note.lines().filter(|line| line.starts_with(UNPROVED)) {
        about.push_str(&format!("- {name}: {line}\n"));
    }
    about
}

/// The commit that this program was built from.
fn commit() -> String {
    match built_from() {
        None => "nobody knows which".into(),
        Some(commit) if commit.is_changed => {
            format!("{}, with changes that are not committed", commit.hash)
        }
        Some(commit) => commit.hash,
    }
}

/// Each program that failed, with the reason in one line.
pub fn failures(name: &str, measured: &Measured) -> Vec<String> {
    let failures = measured.failures().map(|(_, _, failure)| {
        // A compiler can first say which files include the one with the error.
        let mut lines = failure.text.lines();
        let first = lines.next().unwrap_or_default();
        let error = lines.find(|line| !first.contains("error") && line.contains("error: "));
        let error = error.map(|error| format!("{first} {error}"));
        let error = error.unwrap_or_else(|| first.into());
        // It can end with a whole command.
        let error: String = error.chars().take(200).collect();
        format!("- {name}: {error}")
    });
    failures.collect()
}

/// The first lines of a table of means.
pub const HEADER: &str = "\
    | Rules | Groups | Cycles -O2 | Bytes -Os | Cycles -Os | Bytes -O2 |\n\
    |---|---|---|---|---|---|";

/// The means of one set of rules at `-O2` and `-Os`, with so many digits after the point: a row
/// for all groups, for integer groups and for floating-point groups.
pub fn rows(name: &str, [speed, size]: [&Totals; 2], digits: usize) -> [String; 3] {
    [
        ("all", [speed.all, size.all]),
        ("integer", [speed.integer, size.integer]),
        (
            "floating point",
            [speed.floating_point, size.floating_point],
        ),
    ]
    .map(|(groups, means)| {
        let number = |level: usize, of: fn(Ratios) -> f64| {
            means[level].map_or("none".into(), |means| format!("{:.digits$}", of(means)))
        };
        format!(
            "| {name} | {groups} | {} | {} | {} | {} |",
            number(0, |means| means.cycles),
            number(1, |means| means.size),
            number(1, |means| means.cycles),
            number(0, |means| means.size),
        )
    })
}

/// The table, and which programs are not in it. `measured` has the versions with these names,
/// and then the mature compiler, by which all are divided. **It has only means,** and no number
/// of a single program (Q403).
fn report(
    list: &List,
    names: &[&str],
    measured: &[Measured],
    left_out: &[String],
) -> Result<String, String> {
    let mut text = String::new();
    let mut line = |line: &str| writeln!(text, "{line}").expect("a string takes everything");
    let [ours @ .., mature] = measured else {
        return Err("there is no version".into());
    };
    // First of all: a mistake of our own compiler.
    let versions = names.iter().zip(ours);
    let mistakes: Vec<_> = versions.flat_map(|(name, m)| failures(name, m)).collect();
    if !mistakes.is_empty() {
        line("**Our own compiler failed:**\n");
        mistakes.iter().for_each(|mistake| line(mistake));
        line("");
    }
    let missing = failures(MATURE, mature);

    let (counted, measured) = list.only_with_results(measured)?;
    let [ours @ .., mature] = &measured[..] else {
        return Err("there is no version".into());
    };
    line("Geometric means over the groups, divided by the mature compiler (below 1 is better):\n");
    line(HEADER);
    for (name, ours) in names.iter().zip(ours) {
        let comparison = Comparison::of(&counted, mature, ours, vec![])?;
        let [Some(speed), Some(size)] = comparison.totals else {
            return Err("a program without a result counts".into());
        };
        rows(name, [&speed, &size], 2)
            .iter()
            .for_each(|row| line(row));
    }
    let count = |list: &List| list.groups.iter().map(|g| g.programs.len()).sum::<usize>();
    line(&format!(
        "\n{} programs in {} groups count, each at {}. {} do not run in all versions, and {} \
         cannot be measured on this ISA or at all:\n",
        count(&counted),
        counted.groups.len(),
        LEVELS.join(" and "),
        count(list) - count(&counted),
        left_out.len()
    ));
    mistakes.iter().chain(&missing).for_each(|why| line(why));
    left_out.iter().for_each(|why| line(&format!("- {why}")));
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::process;

    use programs::{
        Tools,
        measure::{Arithmetic, Cost, Group, Linked, Outcome, Program, Run},
        suites::limits,
    };

    use super::*;

    #[test]
    fn versions_have_names_and_folders() {
        let parsed = Options::parse(&["start=x/y", "after=z=1"]).unwrap();
        let version = |name: &str, folder: &str| (name.to_owned(), folder.into());
        let versions = vec![version("start", "x/y"), version("after", "z=1")];
        assert_eq!(parsed, Options { versions });
        for (wrong, error) in [
            (&[][..], "there are no rules to compare"),
            (&["x"], "x is not <name>=<directory>"),
            (&["=x"], "=x is not <name>=<directory>"),
            (&["x="], "x= is not <name>=<directory>"),
            (&["--a=x"], "--a=x is not <name>=<directory>"),
            (&["x=a", "x=b"], "there are two versions x"),
        ] {
            assert_eq!(Options::parse(wrong), Err(error.into()));
        }
    }

    /// With one program of the same name.
    fn group(name: &str, arithmetic: Arithmetic) -> Group {
        let program = Program {
            name: name.into(),
            files: vec![],
            clang: vec![],
            linker: vec![],
            expected: Ok(vec![]),
            options: limits(false),
        };
        Group {
            name: name.into(),
            arithmetic,
            programs: vec![program],
        }
    }

    /// Cycles and bytes at both levels.
    fn invented(numbers: [(u64, usize); 2]) -> [Outcome; 2] {
        numbers.map(|(cycles, size)| {
            Ok(Linked {
                hash: String::new(),
                size,
                run: Run {
                    was_stored: false,
                    cost: Ok(Cost { steps: 1, cycles }),
                },
            })
        })
    }

    #[test]
    fn the_table_has_the_right_number_in_each_column() {
        let list = List {
            groups: vec![
                group("a", Arithmetic::Integer),
                group("b", Arithmetic::FloatingPoint),
            ],
            others: vec![],
        };
        let measured = |a, b| Measured::of(&list, vec![invented(a), invented(b)]).unwrap();
        let mature = measured([(100, 200), (1000, 400)], [(10, 100), (20, 100)]);
        let start = measured([(200, 300), (3000, 200)], [(80, 600), (240, 8)]);
        let text = report(
            &list,
            &["start", "same"],
            &[start, mature.clone(), mature],
            &[],
        );
        let text = text.unwrap();
        let table = "\
            | Rules | Groups | Cycles -O2 | Bytes -Os | Cycles -Os | Bytes -O2 |\n\
            |---|---|---|---|---|---|\n\
            | start | all | 4.00 | 0.20 | 6.00 | 3.00 |\n\
            | start | integer | 2.00 | 0.50 | 3.00 | 1.50 |\n\
            | start | floating point | 8.00 | 0.08 | 12.00 | 6.00 |\n\
            | same | all | 1.00 | 1.00 | 1.00 | 1.00 |\n\
            | same | integer | 1.00 | 1.00 | 1.00 | 1.00 |\n\
            | same | floating point | 1.00 | 1.00 | 1.00 | 1.00 |\n\n\
            2 programs in 2 groups count";
        assert!(text.contains(table), "{text}");
    }

    #[test]
    fn the_report_says_which_rules_it_measured() {
        let note = format!("{UNPROVED}. Use them only in tests: a, b\nHAND-WRITTEN: c\n");
        let about = about_rules("start", Path::new("x/isa.rules"), "abc", &note);
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            about,
            format!(
                "- start: x/isa.rules, SHA-256 {hash}\n\
                 - start: {UNPROVED}. Use them only in tests: a, b\n"
            )
        );
    }

    #[test]
    fn a_program_that_fails_is_named_and_does_not_count() {
        let folder = std::env::temp_dir().join(format!("vb-compare-{}", process::id()));
        // There is no linker, so every program fails.
        let tools = Tools::new("/nonexistent".into(), "x".into(), folder.clone()).unwrap();
        let rules = Rules {
            tools,
            options: vec![],
            library: vec![],
        };
        let list = List {
            groups: vec![group("broken", Arithmetic::Integer)],
            others: vec![],
        };
        let machine = isa_riscv::machine();
        let measure = Measure::new(&machine, &isa_riscv::abi::ilp32()).unwrap();
        let measure = measure.measure(&list, &rules).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        let text = report(
            &list,
            &["ours"],
            &[measure.clone(), measure],
            &["left".into()],
        );
        let text = text.unwrap();
        assert!(text.starts_with("**Our own compiler failed:**\n\n- ours: broken at -O2: "));
        for part in [
            "| ours | all | none | none | none | none |",
            "0 programs in 0 groups count",
            "1 do not run in all versions, and 1 cannot",
            "- mature compiler: broken at -Os: ",
            "- left\n",
        ] {
            assert!(text.contains(part), "{part} is not in {text}");
        }
        assert_eq!(
            report(&list, &[], &[], &[]),
            Err("there is no version".into())
        );
    }
}
