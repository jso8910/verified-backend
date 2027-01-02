//! A compiler for trials, which loads its rules, and the small libraries that it loads.
//!
//! Everything about a rule is in the table that the final compiler has too, except the
//! description of its pseudo-instruction and the register classes that this names, which
//! LLVM must be built with. So a trial needs a new build only if one of these is new.
use std::{
    fs, io, mem,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

use ::rules::RuleSet;
use model::TargetModel;
use programs::{limited, output_of, unseen};
use serde::Deserialize;
use source_hash::Hash;

use crate::{
    Files,
    description::{self, Described},
    emit_with,
    rules::shared_opcode,
    template::template,
};

/// What [`Described`] a target was written with, inside its directory. JSON, perhaps after a
/// line with the warning about an unseen ISA, which JSON itself has no place for.
const DESCRIBED: &str = "Trial/Described.txt";

/// The time limit for compiling a library, which takes a few seconds.
const SECONDS: u32 = 120;

/// What LLVM was built with, for the target in `directory`. An error can quote it.
pub fn described_file(directory: &Path) -> PathBuf {
    directory.join(DESCRIBED)
}

/// How LLVM's build compiles each file. An error can quote it.
pub fn commands_file(build: &Path) -> PathBuf {
    build.join("compile_commands.json")
}

/// LLVM's source and how it is built.
const LLVM: [&str; 3] = [
    include_str!("../../../llvm/revision"),
    include_str!("../../../llvm/fixed.patch"),
    include_str!("../../../scripts/build-llvm.sh"),
];

/// The target of a compiler for trials, and the table for one set of rules.
pub struct Target {
    /// Without the rules.
    pub files: Files,
    /// `Rules.inc`, as in the final compiler, except for the numbers in the names of
    /// pseudo-instructions.
    table: String,
    /// What is not proved about the rules. The library says it too.
    note: String,
    fingerprint: String,
    /// The rules that need a pseudo-instruction which was not described before.
    new: Vec<String>,
    /// The registers of each class that LLVM was not built with. Another class can change
    /// which registers LLVM chooses.
    new_classes: Vec<Vec<String>>,
    /// The registers of each class that only LLVM's build has, and not the final compiler
    /// with these rules.
    unneeded_classes: Vec<Vec<String>>,
}

impl Target {
    /// What a trial with these rules cannot show about the final compiler.
    pub fn warning(&self) -> Option<String> {
        if self.unneeded_classes.is_empty() {
            return None;
        }
        Some(format!(
            "the cycles may differ from the final compiler: the compiler for trials has a \
             register class that these rules do not need, of exactly these registers: {}",
            list(&self.unneeded_classes)
        ))
    }

    /// `directory` is the target's own. If it has a compiler for trials already, all of
    /// its pseudo-instructions stay, with their numbers, and new ones come after them.
    pub fn new(
        model: &TargetModel,
        machine_number: u16,
        rules: &RuleSet,
        note: &str,
        directory: &Path,
    ) -> Result<Self, String> {
        let path = described_file(directory);
        let mut described = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(without_warning(&text))
                .map_err(|error| format!("{} is damaged: {error}", path.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Described::default(),
            Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
        };
        let mut target = Self::with(model, machine_number, rules, note, &mut described)?;
        for (path, text) in &mut target.files {
            *text = unseen::with_warning(&directory.join(path), mem::take(text))?;
        }
        Ok(target)
    }

    /// These rules for the compiler that has `built`. That is only right if the targets
    /// differ in nothing but what the instructions cost, for a test of the search: the table
    /// of the rules has the costs, and LLVM keeps its own ones for all else.
    pub fn for_compiler_of(self, built: Self) -> Self {
        Self {
            table: self.table,
            ..built
        }
    }

    fn with(
        model: &TargetModel,
        machine_number: u16,
        rules: &RuleSet,
        note: &str,
        described: &mut Described,
    ) -> Result<Self, String> {
        let includes = "#include \"Trial/RuleTable.h\"\n\
                        #include \"llvm/Support/DynamicLibrary.h\"\n";
        let table = (includes, "Trial/LoadedRules.inc");
        let before = described.clone();
        let (mut files, table, pseudos) = emit_with(
            model,
            machine_number,
            (Some(rules), &[]),
            note,
            table,
            described,
        )?;
        // If the old ones could not be kept, all are new.
        let is_kept = described.classes.starts_with(&before.classes);
        let kept = if is_kept {
            before.descriptions.len()
        } else {
            0
        };
        let kept: Vec<_> = (0..kept).map(shared_opcode).collect();
        let new = pseudos
            .into_iter()
            .filter(|(_, p)| !kept.contains(&p.opcode));
        let new = new.map(|(rule, _)| rule).collect();
        let classes = described.classes.iter();
        let new_classes = classes.filter(|class| !before.classes.contains(class));
        let new_classes = new_classes.cloned().collect();
        // The final compiler has the classes that a description from nothing gives.
        let mut last = Described::default();
        let (selecting, _) = rules.clone().split_combines();
        description::emit(model, Some(&selecting), &mut last, &mut Files::new())?;
        let unneeded = described.classes.iter();
        let unneeded = unneeded.filter(|class| !last.classes.contains(class));
        let unneeded_classes = unneeded.cloned().collect();

        let id = ("ID", &*model.names.id);
        let text = serde_json::to_string_pretty(described).map_err(|error| error.to_string())?;
        files.insert(DESCRIBED.into(), text + "\n");
        template!("Trial/Library.cpp").fill(&mut files, &[id]);
        let name = ("NAME", &*model.names.triple);
        template!("Trial/LoadedRules.inc").fill(&mut files, &[name]);
        let header = template!("Trial/RuleTable.h");
        let fingerprint = fingerprint(&files, header.text, &LLVM);
        header.fill(&mut files, &[id, ("FINGERPRINT", &fingerprint)]);
        Ok(Self {
            files,
            table,
            note: note.into(),
            fingerprint,
            new,
            new_classes,
            unneeded_classes,
        })
    }
}

fn without_warning(text: &str) -> &str {
    let first = text.split_once('\n');
    first.map_or(text, |(line, rest)| match line.starts_with('#') {
        true => rest,
        false => text,
    })
}

/// The registers of classes, for a message.
fn list(classes: &[Vec<String>]) -> String {
    let classes = classes.iter().map(|class| class.join(" "));
    classes.collect::<Vec<_>>().join("; ")
}

/// Of everything that a library and its compiler must have in common: the target without
/// the rules, and `llvm`, which is always [`LLVM`]. `header` has the place for the result.
fn fingerprint(files: &Files, header: &str, llvm: &[&str; 3]) -> String {
    let mut hash = Hash::default();
    for (path, contents) in files {
        hash.add(path.as_bytes());
        hash.add(contents.as_bytes());
    }
    hash.add(header.as_bytes());
    for part in llvm {
        hash.add(part.as_bytes());
    }
    hash.text()
}

/// A library that this program has just written. It is code, and the compiler runs with it,
/// so nothing but [`build`] can make one of these.
#[derive(Debug)]
pub struct Library(PathBuf);

impl Library {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

#[derive(Debug)]
pub enum Outcome {
    Library(Library),
    /// LLVM must be built again before it can try these rules. Says why.
    BuildAgain(String),
}

/// Removes the library of an earlier trial. After a failure, nobody can then take its
/// rules for the new ones.
pub fn remove_old(library: &Path) -> Result<(), String> {
    match fs::remove_file(library) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {error}", library.display()))
        }
        _ => Ok(()),
    }
}

/// Compiles the rules of `target` for the compiler in LLVM's build directory `build`,
/// which was built from the target in `directory`. Writes the library to `to`. If this
/// compiler could not use it, or after an error, no file is there.
pub fn build(
    target: &Target,
    directory: &Path,
    build: &Path,
    to: &Path,
) -> Result<Outcome, String> {
    remove_old(to)?;
    let again = |why: String| Ok(Outcome::BuildAgain(why));
    if !described_file(directory).exists() {
        return again(format!("{} is no target for trials", directory.display()));
    }
    let mut unknown = vec![];
    if !target.new_classes.is_empty() {
        unknown.push(format!(
            "it was not built with a register class of exactly these registers: {}",
            list(&target.new_classes)
        ));
    }
    if !target.new.is_empty() {
        unknown.push(format!(
            "it does not know the pseudo-instructions of these rules yet: {}",
            target.new.join(", ")
        ));
    }
    if !unknown.is_empty() {
        return again(unknown.join(". Also, "));
    }
    for (path, contents) in &target.files {
        let path = directory.join(path);
        if !fs::read(&path).is_ok_and(|old| old == contents.as_bytes()) {
            return again(format!(
                "this version of vb writes another {}",
                path.display()
            ));
        }
    }
    let Some(compile) = Compile::of_build(directory, build)? else {
        return again(format!(
            "{} was not built from {}",
            build.display(),
            directory.display()
        ));
    };
    // An interrupted or forgotten build has old headers.
    let fingerprint = target.fingerprint.as_bytes();
    let is_built = fs::read(&compile.object).is_ok_and(|object| {
        let mut parts = object.windows(fingerprint.len());
        parts.any(|part| part == fingerprint)
    });
    if !is_built {
        return again(format!(
            "{} is older than {}",
            build.display(),
            directory.display()
        ));
    }
    compile.library(&target.table, &target.note, directory, to)?;
    let to = to.canonicalize();
    let to = to.map_err(|error| format!("cannot find the new library: {error}"))?;
    Ok(Outcome::Library(Library(to)))
}

/// How the build compiles `Rules.cpp`.
struct Compile {
    directory: PathBuf,
    /// The compiler and its options, without the names of files.
    command: Vec<String>,
    object: PathBuf,
}

impl Compile {
    /// None if the build does not have this target.
    fn of_build(directory: &Path, build: &Path) -> Result<Option<Self>, String> {
        let path = commands_file(build);
        let explain = |error: String| format!("{}: {error}", path.display());
        let text = fs::read(&path).map_err(|error| explain(error.to_string()))?;
        let entries: Vec<Entry> =
            serde_json::from_slice(&text).map_err(|error| explain(error.to_string()))?;
        let source = directory.join("Rules.cpp").canonicalize();
        let source = source.map_err(|error| format!("{}: {error}", directory.display()))?;
        let mut entries = entries.into_iter();
        let Some(entry) = entries.find(|entry| entry.file == source) else {
            return Ok(None);
        };
        // CMake writes a line for a shell. Ours needs no quotes.
        if entry.command.contains(['"', '\'', '\\', '$', '`']) {
            return Err(explain(format!("cannot read `{}`", entry.command)));
        }
        let mut words = entry.command.split_whitespace().peekable();
        words.next_if(|word| word.ends_with("ccache"));
        let mut command = vec![];
        while let Some(word) = words.next() {
            match word {
                "-o" | "-c" => drop(words.next()),
                _ => command.push(word.to_owned()),
            }
        }
        Ok(Some(Self {
            object: entry.directory.join(entry.output),
            directory: entry.directory,
            command,
        }))
    }

    /// With the options of the build, so that both agree on the form of the table.
    fn library(&self, table: &str, note: &str, directory: &Path, to: &Path) -> Result<(), String> {
        /// Two threads may write the same library.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let explain = |path: &Path, error: io::Error| format!("{}: {error}", path.display());
        // The compiler starts in the folder of the build, not in ours.
        let absolute = |path| std::path::absolute(path).map_err(|error| explain(path, error));
        let (to, source) = (
            absolute(to)?,
            absolute(&directory.join("Trial/Library.cpp"))?,
        );
        // Beside the result, so that it appears there at once and complete.
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = to.with_added_extension(format!("{}-{number}.tmp", process::id()));
        fs::create_dir_all(&folder).map_err(|error| explain(&folder, error))?;
        let result = (|| {
            let note = format!("R\"note({note})note\"\n");
            for (name, text) in [("Rules.inc", table), ("Note.inc", &note)] {
                let path = folder.join(name);
                unseen::write(&path, text)?;
            }
            let new = folder.join("rules.so");
            let [program, options @ ..] = &self.command[..] else {
                return Err("the build has an empty command".into());
            };
            let mut command = limited(Path::new(program), SECONDS);
            command
                .args(options)
                // Its object goes to this folder, also after a crash, which leaves no copy of
                // the rules elsewhere.
                .env("TMPDIR", &folder)
                .args(["-shared", "-fuse-ld=lld", "-I"])
                .arg(&folder)
                .arg("-o")
                .arg(&new)
                .arg(&source)
                .arg("-fno-crash-diagnostics")
                .current_dir(&self.directory);
            let output = output_of(&mut command, SECONDS)?;
            if !output.status.success() {
                let text = String::from_utf8_lossy(&output.stderr);
                // `prlimit` ends with these if there is no such program.
                if let Some(126 | 127) = output.status.code() {
                    return Err(format!("cannot start {program}: {text}"));
                }
                return Err(format!("cannot compile the rules:\n{text}"));
            }
            fs::rename(&new, &to).map_err(|error| explain(&to, error))
        })();
        // What is left does no harm.
        let _ = fs::remove_dir_all(&folder);
        result
    }
}

/// An entry of `compile_commands.json`.
#[derive(Deserialize)]
struct Entry {
    directory: PathBuf,
    command: String,
    file: PathBuf,
    output: PathBuf,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use isa_abi::Abi;
    use isa_spec::machine::Machine;

    use super::*;

    /// Calls `check` with an ISA that has rules with shared pseudo-instructions, its machine
    /// number and its hand-written rules.
    fn with_rules(check: impl FnOnce(&TargetModel, u16, &RuleSet)) {
        let mut toys = toy_isas::all().into_iter();
        let toy = toys.find(|(m, _)| m.name == "toyflags").unwrap();
        let text = include_str!("../../../tests/unproved-rules/toyflags.rules");
        with_rules_of(toy, text, check);
    }

    fn with_rules_of(
        (machine, abi): (Machine, Abi),
        text: &str,
        check: impl FnOnce(&TargetModel, u16, &RuleSet),
    ) {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let mut rules = RuleSet::parse(&model, text).unwrap();
        mark(&mut rules);
        check(&model, abi.elf.machine, &rules);
    }

    /// Gives the rules the answer of the prover that the generator needs.
    fn mark(rules: &mut RuleSet) {
        for rule in &mut rules.rules {
            rule.moves_sp = Some(rules::stack_pointer::StackPointer::May);
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vb-trial-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    /// With a `combine` rule, for which LLVM needs nothing new.
    fn with_combine(model: &TargetModel, rules: &RuleSet) -> RuleSet {
        let text = "combine twice\n (add $a $a)\n (shl $a 1)\n";
        let mut all = RuleSet::parse(model, text).unwrap();
        mark(&mut all);
        all.rules.extend(rules.rules.clone());
        all
    }

    /// Without the rules whose names begin with `prefix`.
    fn without(set: &RuleSet, prefix: &str) -> RuleSet {
        let rules = set.rules.iter().filter(|r| !r.name.starts_with(prefix));
        let rules: Vec<_> = rules.cloned().collect();
        assert!(rules.len() < set.rules.len());
        RuleSet { rules }
    }

    #[test]
    fn the_final_compiler_cannot_load_rules() {
        with_rules(|model, number, rules| {
            let rules = &with_combine(model, rules);
            let mut last = crate::emit(model, number, Some(rules), "").unwrap();
            for (path, text) in &last {
                assert!(!path.contains("Trial"), "{path}");
                for part in [
                    "Trial/",
                    "vbTrial",
                    "for trials",
                    "DynamicLibrary",
                    "dlopen",
                ] {
                    assert!(!text.contains(part), "{path}: {part}");
                }
            }

            // Everything else is the same in both, so a trial shows what the final one does.
            let trial = Target::new(model, number, rules, "", &folder("none")).unwrap();
            assert_eq!(last.remove("Rules.inc").as_ref(), Some(&trial.table));
            assert!(trial.table.contains("\"twice\""));
            let mut files = trial.files;
            files.retain(|path, _| !path.starts_with("Trial/"));
            let start = "#include \"Rules.inc\"";
            let [last_code, code] = [&mut last, &mut files].map(|f| f.remove("Rules.cpp").unwrap());
            assert_eq!(last, files);
            let code = code
                .replace("#include \"Trial/LoadedRules.inc\"", start)
                .replace("#include \"Trial/RuleTable.h\"\n", "")
                .replace("#include \"llvm/Support/DynamicLibrary.h\"\n", "");
            assert_eq!(code, last_code);
        });
    }

    /// Nothing else notices a name that a trial does not have until LLVM is built for one.
    #[test]
    fn a_trial_has_every_name_of_the_table() {
        with_rules(|model, number, rules| {
            let trial = Target::new(model, number, rules, "", &folder("names")).unwrap();
            let words = |text: &str| -> BTreeSet<String> {
                let code = text.lines().filter(|line| !line.trim().starts_with("//"));
                let code = code.collect::<Vec<_>>().join("\n");
                let words = code.split(|c: char| !c.is_alphanumeric() && c != '_');
                words.map(String::from).collect()
            };
            let used = words(&trial.files["Rules.cpp"]);
            // `constexpr TYPE NAME = ...` or `constexpr TYPE NAME[] = ...`
            let definitions = trial.table.lines().filter_map(|line| {
                let (start, _) = line.strip_prefix("constexpr ")?.split_once(" = ")?;
                start.trim_end_matches("[]").rsplit(' ').next()
            });
            // The others are only parts of these.
            let names: Vec<_> = definitions.filter(|name| used.contains(*name)).collect();
            for known in ["OperationInfo", "Rules", "AdditionsChangeNothingElse"] {
                assert!(names.contains(&known), "{names:?}");
            }
            for file in [
                "Trial/RuleTable.h",
                "Trial/Library.cpp",
                "Trial/LoadedRules.inc",
            ] {
                let found = words(&trial.files[file]);
                for name in &names {
                    assert!(found.contains(*name), "{file}: {name}");
                }
            }
        });
    }

    #[test]
    fn llvm_keeps_what_it_knows() {
        with_rules(|model, number, rules| {
            let folder = folder("known");
            let target = |set: &RuleSet| Target::new(model, number, set, "", &folder).unwrap();
            // A comparison with a constant has a pseudo-instruction of its own.
            let is_constant = |rule: &&rules::Rule| rule.name.ends_with("_constant");
            let branches = rules.rules.iter().filter(|r| r.name.starts_with("branch_"));
            let names: BTreeSet<_> = branches.filter(is_constant).map(|r| &*r.name).collect();
            let few = names
                .iter()
                .fold(rules.clone(), |set, name| without(&set, name));

            let first = target(&few);
            assert!(!first.new.is_empty());
            assert!(matches!(
                build(&first, &folder, &folder, &folder.join("a.so")),
                Ok(Outcome::BuildAgain(why)) if why.contains("no target for trials")
            ));
            crate::write(&folder, &first.files).unwrap();

            // Another order, fewer rules, or another one that LLVM knows as much about.
            let mut turned = few.clone();
            turned.rules.reverse();
            for set in [
                &few,
                &turned,
                &without(&few, "branch_eq"),
                &without(&few, "branch_"),
                &with_combine(model, &few),
            ] {
                let trial = target(set);
                assert!(trial.new.is_empty(), "{:?}", trial.new);
                assert_eq!(trial.files, first.files);
                assert_eq!(trial.fingerprint, first.fingerprint);
            }
            assert_ne!(target(&turned).table, first.table);
            assert_ne!(target(&with_combine(model, &few)).table, first.table);

            let more = target(rules);
            let new: BTreeSet<_> = more.new.iter().map(|name| &**name).collect();
            assert_eq!(new, names);
            assert_ne!(more.fingerprint, first.fingerprint);
            assert!(more.files["Rules.td"].starts_with(&first.files["Rules.td"]));
            assert!(matches!(
                build(&more, &folder, &folder, &folder.join("a.so")),
                Ok(Outcome::BuildAgain(why)) if new.iter().all(|name| why.contains(name))
            ));

            // After LLVM is built with it, the first rules still work, with the old numbers.
            crate::write(&folder, &more.files).unwrap();
            let again = target(&few);
            assert!(again.new.is_empty());
            assert_eq!(again.files, more.files);
            assert_eq!(again.table, first.table);

            // An older version of a file, or somebody's own change.
            let changed = folder.join("Rules.h");
            fs::write(&changed, "").unwrap();
            fs::write(folder.join("a.so"), "an earlier library").unwrap();
            assert!(matches!(
                build(&again, &folder, &folder, &folder.join("a.so")),
                Ok(Outcome::BuildAgain(why)) if why.contains("Rules.h")
            ));
            assert!(!folder.join("a.so").exists());
            fs::write(folder.join(DESCRIBED), "{").unwrap();
            let damaged = Target::new(model, number, &few, "", &folder);
            assert!(damaged.err().unwrap().contains("is damaged"));
            fs::remove_dir_all(&folder).unwrap();
        });
    }

    /// Each keeps its own files, also if both write the same library at the same time.
    #[test]
    fn two_threads_do_not_mix_their_rules() {
        let place = folder("threads");
        let [directory, results] = ["build", "results"].map(|name| place.join(name));
        fs::create_dir_all(&directory).unwrap();
        fs::create_dir_all(&results).unwrap();
        // In place of the compiler: waits until both have begun, and copies the rules.
        let script = "echo >>begun; n=0\n\
                      while [ $(wc -l <begun) -lt 2 ] && [ $n -lt 1000 ]; do\n\
                      sleep 0.01; n=$((n + 1)); done\n\
                      cat \"$3/Rules.inc\" >\"$5\"";
        let compile = Compile {
            command: ["sh", "-c", script].map(String::from).into(),
            object: directory.join("Rules.o"),
            directory,
        };
        let to = results.join("rules.so");
        std::thread::scope(|scope| {
            let write = |table| compile.library(table, "", &place, &to);
            let threads = ["a", "b"].map(|table| scope.spawn(move || write(table)));
            for thread in threads {
                thread.join().unwrap().unwrap();
            }
        });
        let library = fs::read_to_string(&to).unwrap();
        assert!(["a", "b"].contains(&&*library), "{library}");
        assert_eq!(fs::read_dir(&results).unwrap().count(), 1);
        fs::remove_dir_all(&place).unwrap();
    }

    /// A new class always comes with a new pseudo-instruction, which names it. The check
    /// does not rely on that.
    #[test]
    fn a_class_that_llvm_does_not_have_needs_a_build() {
        let lanai = (isa_lanai::machine(), isa_lanai::abi::abi());
        let text = include_str!("../../../tests/unproved-rules/lanai.rules");
        with_rules_of(lanai, text, |model, number, rules| {
            let folder = folder("class");
            let target = |set: &RuleSet| Target::new(model, number, set, "", &folder).unwrap();
            let library = folder.join("a.so");
            let why = |target: &Target| match build(target, &folder, &folder, &library) {
                Ok(Outcome::BuildAgain(why)) => why,
                other => panic!("{other:?}"),
            };
            // Its comparisons need a register that is not the one with the flags.
            crate::write(&folder, &target(&RuleSet { rules: vec![] }).files).unwrap();
            let mut trial = target(rules);
            assert_eq!(trial.new_classes.len(), 1);
            let class = trial.new_classes[0].join(" ");
            let text = format!("a register class of exactly these registers: {class}. Also");
            assert!(why(&trial).contains(&text), "{}", why(&trial));
            assert!(why(&trial).contains("of these rules yet: "));

            trial.new.clear();
            assert!(why(&trial).ends_with(&class));

            // One register more or less makes another class.
            crate::write(&folder, &target(rules).files).unwrap();
            assert!(target(rules).new_classes.is_empty());
            let path = folder.join(DESCRIBED);
            let mut described: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            let classes = described["classes"].as_array_mut().unwrap();
            classes.last_mut().unwrap().as_array_mut().unwrap().pop();
            fs::write(&path, described.to_string()).unwrap();
            assert_eq!(target(rules).new_classes.len(), 1);
            assert!(!library.exists());
            fs::remove_dir_all(&folder).unwrap();
        });
    }

    /// LLVM was built with the register class that a rule has added, and other classes have
    /// their numbers after it.
    #[test]
    fn classes_of_old_rules_stay() {
        let lanai = (isa_lanai::machine(), isa_lanai::abi::abi());
        let text = include_str!("../../../tests/unproved-rules/lanai.rules");
        with_rules_of(lanai, text, |model, number, rules| {
            let with = |rules: &RuleSet, described: &mut _| {
                Target::with(model, number, rules, "", described).unwrap()
            };
            let none = RuleSet { rules: vec![] };
            let [mut few, mut all] = [Described::default(), Described::default()];
            with(&none, &mut few);
            let first = with(rules, &mut all);
            assert!(few.classes.len() < all.classes.len());

            let fewer = with(&none, &mut all);
            assert!(fewer.new.is_empty(), "{:?}", fewer.new);
            assert_eq!(fewer.files, first.files);
            assert_eq!(fewer.fingerprint, first.fingerprint);

            // Only the rule that is gone needed the class.
            assert_eq!(first.warning(), None);
            assert_eq!(
                fewer.unneeded_classes,
                first.new_classes[few.classes.len()..]
            );
            let warning = fewer.warning().unwrap();
            assert!(warning.contains("the cycles may differ from the final compiler"));
            assert!(warning.ends_with(&fewer.unneeded_classes[0].join(" ")));
        });
    }

    /// The names of classes in old descriptions then stand for other registers.
    #[test]
    fn other_instructions_start_again() {
        with_rules(|model, number, rules| {
            let mut described = Described::default();
            let with = |described: &mut _| Target::with(model, number, rules, "", described);
            let first = with(&mut described).unwrap();
            assert!(with(&mut described).unwrap().new.is_empty());
            let mut other = serde_json::to_value(&described).unwrap();
            other["classes"][0][0] = "R_OTHER".into();
            let mut other = serde_json::from_value(other).unwrap();
            let again = with(&mut other).unwrap();
            assert_eq!(again.new, first.new);
            // As many classes as before, but the first one has another register.
            assert_eq!(again.new_classes, first.new_classes[..1]);
            assert_eq!(again.files, first.files);
        });
    }

    #[test]
    fn everything_in_common_counts() {
        let files = |rules: &str| Files::from([("Rules.td".into(), rules.into())]);
        let other_name = Files::from([("Rules.h".into(), "a".into())]);
        let llvm = ["a", "b", "c"];
        let all = [
            fingerprint(&files("a"), "b", &llvm),
            fingerprint(&files("b"), "b", &llvm),
            fingerprint(&files("a"), "a", &llvm),
            fingerprint(&other_name, "b", &llvm),
            fingerprint(&files("a"), "b", &["x", "b", "c"]),
            fingerprint(&files("a"), "b", &["a", "x", "c"]),
            fingerprint(&files("a"), "b", &["a", "b", "x"]),
        ];
        assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());

        // And a target has the fingerprint of all of these.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let llvm = ["llvm/revision", "llvm/fixed.patch", "scripts/build-llvm.sh"];
        let llvm = llvm.map(|path| fs::read_to_string(root.join(path)).unwrap());
        with_rules(|model, number, rules| {
            let target = Target::new(model, number, rules, "", &folder("common")).unwrap();
            let header = template!("Trial/RuleTable.h");
            let mut files = target.files;
            files.remove(header.path).unwrap();
            let expected = fingerprint(&files, header.text, &llvm.each_ref().map(|t| &**t));
            assert_eq!(target.fingerprint, expected);
        });
    }
}
