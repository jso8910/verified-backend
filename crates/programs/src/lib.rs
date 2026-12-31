//! Compiles C programs with a generated target, links them with the runtime and the small
//! C library, and loads them into the simulator, which runs them and counts instructions.
//!
//! What a compiler, a linker or a missing file does wrong is an error, not a panic.
use std::{
    env,
    fmt::Display,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use sim::{Exit, Program, Simulator};

mod assembly;
mod elf;
pub mod measure;
pub mod suites;
mod tools;
pub mod unseen;

pub use assembly::functions;
pub use elf::ElfFile;
pub use measure::Arithmetic;
pub use tools::{Run, Tools, is_from_outside, limited, output_of, prevent_core_dumps, run_limited};

pub const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/c");

/// A small C library for the programs that others wrote.
const LIBC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/libc");

/// Makes Clang call through registers. `long_branch` has functions so large that
/// some call instructions do not reach past them.
pub const FAR_CALLS: [&str; 2] = ["-Xclang", "-mcmodel=large"];

/// Makes the linker leave out functions that nobody calls, for the programs of the
/// benchmark. Then their size counts only code that can run.
pub const ONLY_USED: &str = "--gc-sections";

/// A folder that is not in git: the one that `variable` names, or else `usual` beside the
/// others.
pub fn outside(variable: &str, usual: &str) -> Result<PathBuf, String> {
    if let Some(folder) = env::var_os(variable) {
        return Ok(folder.into());
    }
    let home = env::home_dir();
    let home = home.ok_or_else(|| format!("there is no home folder, so {variable} must be set"))?;
    Ok(home.join("Research/compiler").join(usual))
}

/// Links a program with those of the `libraries` that it needs, and returns its path,
/// or the linker's errors.
pub fn link(
    tools: &Tools,
    name: &str,
    objects: &[PathBuf],
    libraries: &[PathBuf],
    options: &[&str],
) -> Result<PathBuf, String> {
    let script = format!("{PROGRAMS}/link.ld");
    let program = tools.path(&format!("{name}.elf"));
    let mut arguments = vec!["-T", &script, "-o", program.to_str().unwrap()];
    arguments.extend(["-z", "max-page-size=0x2000"]);
    arguments.extend(options);
    arguments.extend(objects.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--start-lib");
    arguments.extend(libraries.iter().map(|path| path.to_str().unwrap()));
    arguments.push("--end-lib");
    let run = tools.try_run("ld.lld", &arguments, &[])?;
    match run.success && run.errors.is_empty() {
        true => Ok(program),
        false => Err(run.errors),
    }
}

/// Runs `work` for each item on a few threads, and returns the results in order.
pub fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![]);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let index = next.fetch_add(1, Ordering::Relaxed)
                    && index < items.len()
                {
                    let result = work(&items[index]);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// What Clang writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Object,
    Assembly,
}

/// Compiles a C file with Clang, and returns the new file and Clang's messages. The
/// files that programs include are those of the small C library.
pub fn compile_file(
    tools: &Tools,
    prefix: &str,
    file: &Path,
    output: Output,
    options: &[&str],
) -> Result<(PathBuf, String), String> {
    let name = stem(file);
    let (kind, extension) = match output {
        Output::Object => ("-c", "o"),
        Output::Assembly => ("-S", "s"),
    };
    let to = tools.path(&format!("{prefix}{name}.{extension}"));
    let include = format!("-I{LIBC}/include");
    // Clang ignores options such as -fno-builtin-abs if it finds -ffreestanding,
    // even before -fhosted.
    let environment = match options.contains(&"-fhosted") {
        true => "-fhosted",
        false => "-ffreestanding",
    };
    let arguments = [
        "-std=gnu17",
        environment,
        "-ffunction-sections",
        // Otherwise a crash leaves files in the system's temporary directory.
        "-fno-crash-diagnostics",
        kind,
        "-o",
        to.to_str().unwrap(),
    ];
    let run = tools.try_clang(&[&arguments, options, &[&include]].concat(), file)?;
    if !run.success {
        return Err(run.errors);
    }
    Ok((to, run.errors))
}

/// The entries of a directory, sorted.
pub fn entries(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let paths = fs::read_dir(directory).and_then(|entries| {
        let paths = entries.map(|entry| Ok(entry?.path()));
        paths.collect::<io::Result<Vec<_>>>()
    });
    let mut paths = paths.map_err(|error| at(directory, error))?;
    paths.sort();
    Ok(paths)
}

/// The C files in a directory, sorted.
pub fn c_files(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = entries(directory)?;
    files.retain(|path| path.extension().is_some_and(|extension| extension == "c"));
    Ok(files)
}

/// The name of a file without its extension. Panics if it has none, or if it is no text.
pub fn stem(file: &Path) -> &str {
    file.file_stem().unwrap().to_str().unwrap()
}

/// Compiles C files for this machine, runs the program and returns what it prints.
pub fn host_output(
    tools: &Tools,
    name: &str,
    files: &[PathBuf],
    options: &[&str],
) -> Result<Vec<u8>, String> {
    let program = tools.path(&format!("host-{name}"));
    let runtime = format!("{PROGRAMS}/runtime.c");
    let mut arguments = vec!["-std=gnu17", "-DVB_HOST", "-O1", "-w"];
    arguments.extend(options);
    arguments.extend(files.iter().map(|file| file.to_str().unwrap()));
    arguments.extend([&runtime, "-lm", "-o", program.to_str().unwrap()]);
    let clang = run_limited(Path::new("clang"), arguments, 120)?;
    if !clang.status.success() {
        let errors = String::from_utf8_lossy(&clang.stderr);
        return Err(format!("on this machine: {errors}"));
    }
    let run = run_limited(&program, [""; 0], 60)?;
    match run.status.success() {
        true => Ok(run.stdout),
        false => Err(format!("on this machine: {}", run.status)),
    }
}

/// The programs in `tests/c`.
pub fn programs() -> Result<Vec<PathBuf>, String> {
    let mut files = c_files(Path::new(PROGRAMS))?;
    files.retain(|path| !path.ends_with("runtime.c"));
    Ok(files)
}

/// The options that a program in `tests/c` needs besides those of the caller.
pub fn options_of(program: &Path) -> &'static [&'static str] {
    match stem(program) {
        "long_branch" => &FAR_CALLS,
        _ => &[],
    }
}

/// The functions that compiled code can call. `compile` makes an object file of each of
/// [`library_files`].
pub fn library(
    llvm: &Path,
    compile: impl Fn(&Path) -> Result<PathBuf, String> + Sync,
) -> Result<Vec<PathBuf>, String> {
    let objects = in_parallel(&library_files(llvm)?, |file| compile(file));
    objects.into_iter().collect()
}

/// The source of the functions that compiled code can call: `runtime.c`, the small C
/// library, and compiler-rt in the source of LLVM at `llvm`.
pub fn library_files(llvm: &Path) -> Result<Vec<PathBuf>, String> {
    let builtins = llvm.join("compiler-rt/lib/builtins");
    let list = Path::new(PROGRAMS).join("builtins.txt");
    let list = fs::read_to_string(&list).map_err(|error| at(&list, error))?;
    let mut files: Vec<_> = list.lines().map(|name| builtins.join(name)).collect();
    files.push(format!("{PROGRAMS}/runtime.c").into());
    files.extend(c_files(Path::new(LIBC))?);
    Ok(files)
}

/// Loads a linked program into the simulator.
pub fn load<'a>(simulator: &Simulator<'a>, program: &Path) -> Result<Program<'a>, String> {
    let file = fs::read(program).map_err(|error| at(program, error))?;
    simulator.load(&file)
}

/// Checks how a program ended. `expected` is what it should print, if that matters, or
/// why this is not known.
pub fn check(exit: &Exit, expected: Option<&Result<Vec<u8>, String>>) -> Result<(), String> {
    if exit.status != 0 {
        return Err(format!("exit status {}", exit.status));
    }
    let Some(expected) = expected else {
        return Ok(());
    };
    let expected = expected.as_ref()?;
    if *expected == exit.output {
        return Ok(());
    }
    let texts = [&exit.output, expected].map(|text| String::from_utf8_lossy(text));
    let mut lines = texts[0].lines().zip(texts[1].lines());
    let different = lines.find(|(a, b)| a != b);
    Err(format!("wrong output: {different:?}"))
}

/// The folder of a file.
fn folder_of(file: &Path) -> &Path {
    let folder = file.parent().filter(|path| !path.as_os_str().is_empty());
    folder.unwrap_or(Path::new("."))
}

/// Replaces a file, or makes it. If the program or the computer stops meanwhile, the whole
/// old file or the whole new one is there, and the same for everybody who reads it.
/// `Proofs::save` in the crate `proofs` does it too, and cannot share it: a change there
/// makes all stored proofs invalid.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    // Two threads can write the same file.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = path.with_added_extension(format!("{}-{number}.new", process::id()));
    let written = File::create(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        // Otherwise, the name could be on the disk before the content.
        file.sync_all()?;
        fs::rename(&new, path)?;
        File::open(folder_of(path))?.sync_all()
    });
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// An error about a file.
pub fn at(path: &Path, error: impl Display) -> String {
    format!("{}: {error}", path.display())
}

fn create(directory: &Path) -> Result<(), String> {
    fs::create_dir_all(directory).map_err(|error| at(directory, error))
}
