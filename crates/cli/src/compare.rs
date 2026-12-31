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
use cli::{generate::read_rules, rule_files::RuleSource, unseen::Scope};
use harness::{Compiler, Trials, built_with};
use isa_abi::Abi;
use model::TargetModel;
use programs::{
    Output, Tools, compile_file, in_parallel, library_files,
    measure::{Comparison, LEVELS, List, Measure, Measured, Problem, Ratios, Rules},
    run_limited, stem,
};

use super::optimization::{ROOT, VISIBLE, programs_of, same_llvm, visible_programs};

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

/// A compiler that others wrote, for the processor itself.
struct Mature {
    clang: PathBuf,
    target: &'static str,
    options: &'static [&'static str],
    /// The folder of the linker.
    bin: PathBuf,
}

impl Mature {
    fn of(isa: &str) -> Result<Self> {
        let installed = PathBuf::from("/usr/bin");
        match isa {
            "rv32im" => Ok(Self {
                clang: installed.join("clang"),
                target: "riscv32-unknown-elf",
                options: &["-march=rv32im", "-mabi=ilp32"],
                bin: installed,
            }),
            _ => bail!("{isa}: no mature compiler is known"),
        }
    }

    fn description(&self) -> Result<String> {
        let version = run_limited(&self.clang, ["--version"], 60).map_err(Error::msg)?;
        let version = String::from_utf8_lossy(&version.stdout);
        let version = version.lines().next().unwrap_or("unknown version");
        let options = self.options.join(" ");
        Ok(format!("{version}, --target={} {options}", self.target))
    }

    /// Without its library.
    fn rules(&self, folder: &Path) -> Result<Rules, String> {
        let tools = Tools::new(self.bin.clone(), self.target.into(), folder.to_owned())?;
        Ok(Rules {
            tools: tools.with_clang(&self.clang, self.target, "files")?,
            options: self.options.iter().map(|&option| option.into()).collect(),
            library: vec![],
        })
    }
}

/// What all versions have in common.
struct Common<'m> {
    model: &'m TargetModel<'m>,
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
        let mature = Mature::of(isa)?;
        let commit = commit()?;
        let clang = match self.clang.is_empty() {
            true => "none".to_owned(),
            false => self.clang.join(" "),
        };
        let about = format!(
            "{isa}, our compiler from commit {commit}.\nMature compiler: {}.\nOptions for all \
             versions besides the level: {clang}.\n",
            mature.description()?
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
        let host = files.join("host");
        let (mut list, left_out) = programs_of(model, &visible, &host).map_err(Error::msg)?;
        // Our own test programs are not in the benchmark.
        list.others.clear();

        // Each worktree has a build of its own.
        let worktree = Path::new(ROOT).canonicalize()?;
        let worktree = worktree.file_name().unwrap_or_default().to_string_lossy();
        let build = format!("{isa}.compare-{worktree}");
        let compiler = Compiler::of_run(&folder, &build, machine_number).map_err(Error::msg)?;
        let abi = compiler.abi(model);
        let common = Common {
            model,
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
            let results = folder.join("ours.txt");
            measured.push(self.measure(name, &common, &abi, side.rules(), &results)?);
        }
        let rules = mature.rules(&files.join("mature")).map_err(Error::msg)?;
        let results = folder.join("mature.txt");
        measured.push(self.measure(MATURE, &common, &model.abi, rules, &results)?);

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
        abi: &Abi,
        mut rules: Rules,
        results: &Path,
    ) -> Result<Measured> {
        eprintln!("{name}: compiles and runs the programs");
        rules.options.extend(self.clang.iter().cloned());
        let functions = library_files(&common.source).map_err(Error::msg)?;
        let options = rules.options.iter().map(|option| &**option);
        let options: Vec<_> = options.chain(["-O2"]).collect();
        let compiled = in_parallel(&functions, |file| {
            compile_file(&rules.tools, "library-", file, Output::Object, &options)
        });
        rules.library.clear();
        for (file, compiled) in functions.iter().zip(compiled) {
            match compiled {
                Ok((object, _)) => rules.library.push(object),
                // A program that needs it cannot be linked, and is left out.
                Err(error) => eprintln!("{name}: the function {}: {error}", stem(file)),
            }
        }
        let is_first = !results.exists();
        let measure = Measure::new(common.model.machine, abi).map_err(Error::msg)?;
        let measure = measure.with_syntax(&common.model.syntax);
        let (measure, problem) = measure.with_file(results).map_err(Error::msg)?;
        if let Some(problem) = problem.filter(|_| !is_first) {
            eprintln!("earlier results are not used: {problem}");
        }
        let measured = measure.measure(&common.list, &rules).map_err(Error::msg)?;
        for (_, _, failure) in measured.failures() {
            eprintln!("{name}: {}", failure.text);
            if failure.problem == Problem::Stopped {
                bail!(
                    "{name}: a time limit or something else stopped a program, so nothing counts"
                );
            }
        }
        eprintln!("{name}: {} s", measured.time.as_secs());
        Ok(measured)
    }
}

/// The commit of the checkout that `vb` was built from.
fn commit() -> Result<String> {
    let git = |arguments: &[&str]| {
        let arguments = [&["-C", ROOT], arguments].concat();
        let output = run_limited(Path::new("git"), arguments, 60).map_err(Error::msg)?;
        if !output.status.success() {
            bail!("git: {}", String::from_utf8_lossy(&output.stderr));
        }
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    };
    let commit = git(&["rev-parse", "--short=8", "HEAD"])?;
    let changes = git(&["status", "--porcelain", "--untracked-files=no"])?;
    Ok(match changes.is_empty() {
        true => commit,
        false => format!("{commit}, with changes that are not committed"),
    })
}

/// Each program that failed, with the reason in one line.
fn failures(name: &str, measured: &Measured) -> Vec<String> {
    let failures = measured.failures().map(|(_, _, failure)| {
        let error = failure.text.lines().next().unwrap_or_default();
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
         cannot work on this ISA:\n",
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
