//! Compiles, links and runs a list of programs with one set of rules.
use std::{
    fs,
    path::{Path, PathBuf},
};

use sim::Options;

use super::{Cost, Failure, Measure, Problem, Run, hash_of};
use crate::{
    ElfFile, Output, Tools, at, compile_file, in_parallel, is_from_outside, library_files, link,
    stem,
};

/// The optimization levels: the first is for speed and the second for size.
pub const LEVELS: [&str; 2] = ["-O2", "-Os"];

/// Every measured program and its library functions are compiled with this option. Clang leaves
/// out frame pointers by itself only for processors in a list of its own, and our targets are not
/// in it. Without the option, the numbers would show this default and not the rules.
pub const OMIT_FRAME_POINTER: &str = "-fomit-frame-pointer";

#[derive(Clone, Debug)]
pub struct Program {
    pub name: String,
    /// The C files.
    pub files: Vec<PathBuf>,
    /// Options for Clang, besides the level and [`OMIT_FRAME_POINTER`].
    pub clang: Vec<String>,
    /// Options for the linker.
    pub linker: Vec<String>,
    /// What it should print, or why this is not known. It is never left open: otherwise, new
    /// rules could change the output and nobody would notice.
    pub expected: Result<Vec<u8>, String>,
    /// Limits, and how it runs.
    pub options: Options,
}

/// A compiler with one set of rules.
pub struct Rules {
    /// With a folder of its own, because each set and each list writes the same file names.
    pub tools: Tools,
    /// Clang's options that load the rules.
    pub options: Vec<String>,
    /// The object files of the functions that programs can call. [`library`] makes
    /// them, always at `-O2` and with [`OMIT_FRAME_POINTER`].
    pub library: Vec<PathBuf>,
}

/// What a compiler made of the functions that programs can call.
#[derive(Debug, Default)]
pub struct Library {
    /// The object files.
    pub objects: Vec<PathBuf>,
    /// The name of each function that does not compile, with the error. A program that needs it
    /// cannot be linked.
    pub failed: Vec<(String, String)>,
}

/// A linked program, and its run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    /// The hash of the whole linked file.
    pub hash: String,
    /// The bytes of all instructions, with those of the library functions.
    pub size: usize,
    pub run: Run,
}

/// One program at one level, or why there is no linked file. Each error names the program
/// and the level.
pub type Outcome = Result<Linked, Failure>;

impl Linked {
    /// The size and the cost, or why the run failed.
    pub fn numbers(&self) -> Result<(usize, Cost), &Failure> {
        match &self.run.cost {
            Ok(cost) => Ok((self.size, *cost)),
            Err(error) => Err(error),
        }
    }
}

impl Failure {
    /// With the name of the program and the level.
    pub(super) fn of(self, program: &Program, level: &str) -> Self {
        Self {
            text: format!("{} at {level}: {}", program.name, self.text),
            ..self
        }
    }
}

/// Compiles the functions that programs can call for [`Rules::library`]. `llvm` is the source of
/// LLVM. Fails only if the list of functions cannot be read.
pub fn library(llvm: &Path, tools: &Tools, options: &[String]) -> Result<Library, String> {
    let library = library_until(llvm, tools, options, || false)?;
    Ok(library.expect("nobody stops it"))
}

/// The same, or None if `is_stopped` said so before the end. Several threads ask it before each
/// function.
pub fn library_until(
    llvm: &Path,
    tools: &Tools,
    options: &[String],
    is_stopped: impl Fn() -> bool + Sync,
) -> Result<Option<Library>, String> {
    let files = library_files(llvm)?;
    let options = options.iter().map(|option| &**option);
    let options: Vec<_> = options.chain(["-O2", OMIT_FRAME_POINTER]).collect();
    let compiled = in_parallel(&files, |file| {
        let compile = || compile_file(tools, "library-", file, Output::Object, &options);
        (!is_stopped()).then(compile)
    });
    let Some(compiled) = compiled.into_iter().collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    let mut library = Library::default();
    for (file, compiled) in files.iter().zip(compiled) {
        match compiled {
            Ok((object, _)) => library.objects.push(object),
            Err(error) => library.failed.push((stem(file).to_owned(), error)),
        }
    }
    Ok(Some(library))
}

impl Measure<'_> {
    /// Measures each program at both [`LEVELS`]. One that fails does not stop the others.
    pub fn programs(&self, programs: &[&Program], rules: &Rules) -> Vec<[Outcome; 2]> {
        let both = |index| LEVELS.map(|level| (index, level));
        let items: Vec<_> = (0..programs.len()).flat_map(both).collect();
        let outcomes = in_parallel(&items, |&(index, level)| {
            self.program(programs[index], index, level, rules)
        });
        let mut outcomes = outcomes.into_iter();
        let mut next = || outcomes.next().expect("there is one for each item");
        programs.iter().map(|_| [next(), next()]).collect()
    }

    fn program(&self, program: &Program, index: usize, level: &str, rules: &Rules) -> Outcome {
        let named = |failure: Failure| failure.of(program, level);
        let (hash, size, file) = built(program, index, level, rules).map_err(named)?;
        if let Ok(folder) = std::env::var("VB_SPOTS")
            && level == LEVELS[0]
        {
            let options = Options {
                records_executed: true,
                ..program.options
            };
            let (_, exit) = self
                .checked(&file, options, Some(&program.expected))
                .map_err(named)?;
            let name = program.name.replace([' ', '/', '(', ')'], "_");
            let tag = rules.options.iter().find_map(|o| o.strip_prefix("-DVB_TAG="));
            let tag = tag.unwrap_or(rules.tools.triple());
            let base = format!("{folder}/{tag}@{index}-{name}");
            let mut counts: Vec<_> = exit.executed.expect("recorded").into_iter().collect();
            counts.sort();
            let counts: String = counts.iter().map(|(a, c)| format!("{a:x} {c}\n")).collect();
            fs::write(format!("{base}.counts"), counts).expect("it can be written");
            fs::write(format!("{base}.elf"), &file).expect("it can be written");
        }
        let mut run = self.run(&file, program.options, Some(&program.expected));
        // No ratio is possible with 0.
        if run.cost.as_ref().is_ok_and(|cost| cost.cycles == 0) || size == 0 {
            let error = Failure::new(Problem::NoNumbers, "the size or the cycles are 0");
            run.cost = run.cost.and(Err(error));
        }
        run.cost = run.cost.map_err(named);
        Ok(Linked { hash, size, run })
    }
}

/// The hash, the size and the content of the linked program.
pub(super) fn built(
    program: &Program,
    index: usize,
    level: &str,
    rules: &Rules,
) -> Result<(String, usize, Vec<u8>), Failure> {
    let failed = |problem: Problem, what: &'static str| {
        move |error: String| {
            let problem = match is_from_outside(&error) {
                true => Problem::Stopped,
                false => problem,
            };
            Failure::new(problem, format!("{what}{error}"))
        }
    };
    // Programs and their files can have the same names.
    let prefix = format!("{index}{level}-");
    let options = rules.options.iter().chain(&program.clang);
    let always = [level, OMIT_FRAME_POINTER].into_iter();
    let options: Vec<_> = always.chain(options.map(|o| &**o)).collect();
    let mut objects = vec![];
    for (number, file) in program.files.iter().enumerate() {
        let prefix = format!("{prefix}{number}-");
        let compiled = compile_file(&rules.tools, &prefix, file, Output::Object, &options);
        objects.push(compiled.map_err(failed(Problem::NotBuilt, "Clang: "))?.0);
    }
    let options: Vec<_> = program.linker.iter().map(|option| &**option).collect();
    let name = format!("{prefix}linked");
    let path = link(&rules.tools, &name, &objects, &rules.library, &options);
    let path = path.map_err(failed(Problem::NotLinked, "linker: "))?;
    let file = fs::read(&path).map_err(|error| failed(Problem::NotBuilt, "")(at(&path, error)))?;
    let size = ElfFile::read(&path)
        .map_err(failed(Problem::NotBuilt, ""))?
        .text
        .len();
    Ok((hash_of(&[&file]), size, file))
}
