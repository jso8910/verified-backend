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
    mature::Mature,
    rule_files::RuleSource,
    unseen::Scope,
};
use harness::{Compiler, Trials, built_with};
use isa_abi::Abi;
use isa_spec::machine::Machine;
use model::TargetModel;
use programs::{
    Output, compile_file, in_parallel, is_from_outside, library_files,
    measure::{Comparison, LEVELS, List, Measure, Measured, Problem, Ratios, Rules},
    stem,
};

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
    /// Options for Clang, for all programs and library functions of all versions.
    clang: Vec<String>,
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
        let (mut clang, mut versions) = (vec![], vec![]);
        let mut arguments = arguments.iter();
        while let Some(&argument) = arguments.next() {
            if argument == "--clang" {
                let option = arguments.next().ok_or("--clang needs an option")?;
                clang.push((*option).to_owned());
                continue;
            }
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
        match versions.is_empty() {
            true => Err("there are no rules to compare".into()),
            false => Ok(Self { clang, versions }),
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
        // Before everything that takes long.
        let mature = Mature::of(model.machine, model.abi, machine_number).map_err(Error::msg)?;
        let clang = match self.clang.is_empty() {
            true => "none".to_owned(),
            false => self.clang.join(" "),
        };
        let about = format!(
            "{isa}, our compiler from commit {}.\nMature compiler: {}.\nOptions for all \
             versions besides the level: {clang}.\n",
            commit(),
            mature.description().map_err(Error::msg)?
        );
        let sets = self.versions.iter().map(|(name, folder)| {
            // This measures code, and does not decide whether rules count as proved. So it takes
            // the same rules as the tests, and asks the prover for what no valid proof says.
            let source = RuleSource::for_tests(folder, false);
            let (rules, _) = read_rules(scope, model, &source, isa)?;
            Ok((name, rules))
        });
        let sets = sets.collect::<Result<Vec<_>>>()?;

        let folder = Path::new(FOLDER).join(isa);
        fs::create_dir_all(&folder)?;
        let folder = folder.canonicalize()?;
        let lock = File::create(folder.join("lock.txt"))?;
        lock.try_lock()
            .map_err(|error| anyhow!("another comparison uses {}: {error}", folder.display()))?;
        // An earlier build could be of another LLVM. What is still right is not built again.
        for old in ["compiler", "files"].map(|name| folder.join(name)) {
            if old.exists() {
                fs::remove_dir_all(&old).with_context(|| old.display().to_string())?;
            }
        }
        let files = folder.join("files");
        let visible = visible_programs(Path::new(VISIBLE)).map_err(Error::msg)?;
        let too_long = not_measured(LIST, &fs::read_to_string(VISIBLE)?).map_err(Error::msg)?;
        let host = files.join("host");
        let (list, mut left_out) = programs_of(model, &visible, &[], &host).map_err(Error::msg)?;
        left_out.extend(too_long);

        // Each worktree has a build of its own.
        let worktree = Path::new(ROOT).canonicalize()?;
        let worktree = worktree.file_name().unwrap_or_default().to_string_lossy();
        let build = format!("{isa}.compare-{worktree}");
        let compiler = Compiler::of_run(&folder, &build, machine_number).map_err(Error::msg)?;
        let abi = compiler.abi(model);
        let ours = compiler.build.join("bin");
        let common = Common {
            list,
            source: compiler.source.clone(),
        };
        let trials = Trials::new(model, folder.join("compiler"), compiler);
        let mut measured = vec![];
        for (version, (name, set)) in (0..).zip(&sets) {
            eprintln!("{name}: builds the compiler");
            let side = built_with(&trials, (set, version), &mut vec![]).map_err(Error::msg)?;
            if let Some(warning) = side.warning() {
                eprintln!("{name}: warning: {warning}");
            }
            for (function, error) in side.failed() {
                eprintln!("{name}: the function {function}: {error}");
            }
            let results = folder.join("ours.txt");
            measured.push(self.measure(
                name,
                &common,
                (model.machine, &abi),
                side.rules(),
                &results,
            )?);
        }
        let rules = mature
            .rules(&ours, &files.join("mature"))
            .map_err(Error::msg)?;
        let results = folder.join("mature.txt");
        let simulated = (&mature.machine, &mature.abi);
        measured.push(self.measure(MATURE, &common, simulated, rules, &results)?);

        let names: Vec<_> = self.versions.iter().map(|(name, _)| &**name).collect();
        let table = report(&common.list, &names, &measured, &left_out).map_err(Error::msg)?;
        Ok(format!("{about}\n{table}"))
    }

    /// Compiles the library functions and all programs, and runs these. The numbers stay in the
    /// file `results`, so that a second comparison does not run the same linked program again.
    fn measure(
        &self,
        name: &str,
        common: &Common,
        (machine, abi): (&Machine, &Abi),
        mut rules: Rules,
        results: &Path,
    ) -> Result<Measured> {
        eprintln!("{name}: compiles and runs the programs");
        rules.options.extend(self.clang.iter().cloned());
        // Our compiler has made them already, but only without these options.
        if rules.library.is_empty() || !self.clang.is_empty() {
            rules.library = library(name, common, &rules)?;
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
                bail!(
                    "{name}: a time limit or something else stopped a program, so nothing counts"
                );
            }
        }
        eprintln!("{name}: {} s", measured.time.as_secs());
        Ok(measured)
    }
}

/// Compiles the functions that programs can call, as the tests of our compiler do.
fn library(name: &str, common: &Common, rules: &Rules) -> Result<Vec<PathBuf>> {
    let functions = library_files(&common.source).map_err(Error::msg)?;
    let options = rules.options.iter().map(|option| &**option);
    let options: Vec<_> = options.chain(["-O2"]).collect();
    let compiled = in_parallel(&functions, |file| {
        compile_file(&rules.tools, "library-", file, Output::Object, &options)
    });
    let mut objects = vec![];
    for (file, compiled) in functions.iter().zip(compiled) {
        let function = stem(file);
        match compiled {
            Ok((object, _)) => objects.push(object),
            Err(error) if is_from_outside(&error) => bail!("{name}: {function}: {error}"),
            // A program that needs it cannot be linked, and is left out.
            Err(error) => eprintln!("{name}: the function {function}: {error}"),
        }
    }
    Ok(objects)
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
fn failures(name: &str, measured: &Measured) -> Vec<String> {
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
    line("| Rules | Groups | Cycles -O2 | Bytes -Os | Cycles -Os | Bytes -O2 |");
    line("|---|---|---|---|---|---|");
    for (name, ours) in names.iter().zip(ours) {
        let comparison = Comparison::of(&counted, mature, ours, vec![])?;
        let [Some(speed), Some(size)] = comparison.totals else {
            return Err("a program without a result counts".into());
        };
        for (groups, means) in [
            ("all", [speed.all, size.all]),
            ("integer", [speed.integer, size.integer]),
            (
                "floating point",
                [speed.floating_point, size.floating_point],
            ),
        ] {
            let number = |level: usize, of: fn(Ratios) -> f64| {
                means[level].map_or("none".into(), |means| format!("{:.2}", of(means)))
            };
            line(&format!(
                "| {name} | {groups} | {} | {} | {} | {} |",
                number(0, |means| means.cycles),
                number(1, |means| means.size),
                number(1, |means| means.cycles),
                number(0, |means| means.size),
            ));
        }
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
        measure::{Arithmetic, Group, Program},
        suites::limits,
    };

    use super::*;

    #[test]
    fn versions_have_names_and_folders() {
        let parsed = Options::parse(&["--clang", "-a", "start=x/y", "after=z=1"]).unwrap();
        let version = |name: &str, folder: &str| (name.to_owned(), folder.into());
        let versions = vec![version("start", "x/y"), version("after", "z=1")];
        let clang = vec!["-a".to_owned()];
        assert_eq!(parsed, Options { clang, versions });
        for (wrong, error) in [
            (&[][..], "there are no rules to compare"),
            (&["--clang"], "--clang needs an option"),
            (&["x"], "x is not <name>=<directory>"),
            (&["=x"], "=x is not <name>=<directory>"),
            (&["x="], "x= is not <name>=<directory>"),
            (&["--a=x"], "--a=x is not <name>=<directory>"),
            (&["x=a", "x=b"], "there are two versions x"),
        ] {
            assert_eq!(Options::parse(wrong), Err(error.into()));
        }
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
        let program = Program {
            name: "broken".into(),
            files: vec![],
            clang: vec![],
            linker: vec![],
            expected: Ok(vec![]),
            options: limits(false),
        };
        let list = List {
            groups: vec![Group {
                name: "group".into(),
                arithmetic: Arithmetic::Integer,
                programs: vec![program],
            }],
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
