//! The complete command with invented programs, groups and lists, and a stand-in for LLVM. It
//! runs in another process, because it starts itself again, and because tests kill it.
use std::{
    env,
    process::{self, Child, Stdio},
    thread,
    time::{Duration, Instant},
};

use cli::{commit::commit, unseen::PUBLIC};

use super::*;

#[allow(dead_code, reason = "the tests of the harness need more of it")]
#[path = "../../../harness/tests/common/mod.rs"]
mod common;
#[allow(dead_code, reason = "the tests of the harness need more of it")]
#[path = "../../../harness/tests/common/measured.rs"]
mod measured;
use measured::compiler::StandIn;

const FOLDER: &str = "VB_TEST_HIDDEN";
const SETS: &str = "VB_TEST_HIDDEN_SETS";

/// Stands in the output before that of the command.
const BEGINS: &str = "== the command ==\n";

const COMMIT: &str = "0123abc";

/// Long enough for one start with a loaded computer.
const LONG: Duration = Duration::from_secs(300);

/// Two of the same line are a pair. The first word is a program, and so is a word after `+`. One
/// after `-` is too short, and one after `!` cannot work on this ISA. The list of Embench for the
/// latter needs `md5sum`. That it is here says nothing about the real lists.
const INTEGER: [[&str; 2]; 3] = [
    ["quokka snorf +quoll -gundi", "wombat plimf +md5sum"],
    ["numbat grolk", "bilby vrunt !dibbler"],
    ["dunnart sklee", "potoroo twamp"],
];
const FLOATING_POINT: [[&str; 2]; 3] = [
    ["galah frizk", "brolga mubble"],
    ["corella zwint", "drongo plork"],
    ["lorikeet snib", "kookaburra drux"],
];
/// Which one of each pair is hidden.
const HIDDEN: [usize; 6] = [0, 1, 1, 0, 0, 1];

struct Group {
    kind: &'static str,
    name: String,
    programs: Vec<&'static str>,
    too_short: Option<&'static str>,
    left_out: Option<&'static str>,
    /// The number of its first program, if it is hidden. Only hidden programs are in the list.
    first: usize,
    is_hidden: bool,
}

impl Group {
    /// Also those without numbers.
    fn all(&self) -> impl Iterator<Item = &'static str> {
        let others = [self.too_short, self.left_out].into_iter().flatten();
        self.programs.iter().copied().chain(others)
    }
}

struct Place {
    folder: PathBuf,
    groups: Vec<Group>,
}

/// The turns and the number of unused instructions of a program, which are different for all.
fn size(set: usize, index: usize, level: usize) -> [usize; 2] {
    let mixed = (index + 2) * (set + 3) * (level + 5) * 977 % 2003;
    [10_007 + 7 * mixed, 300 + mixed * 31 % 691]
}

/// The cycles and the bytes of a program.
fn numbers(set: usize, index: usize, level: usize) -> [usize; 2] {
    let [turns, others] = size(set, index, level);
    [2 * turns + 4, 4 * (6 + others)]
}

fn names(groups: &[Group], is_hidden: bool) -> String {
    let groups = groups.iter().filter(|group| group.is_hidden == is_hidden);
    groups.map(|group| format!("{}\n", group.name)).collect()
}

impl Place {
    fn new(name: &str) -> Self {
        Self::with_pairs(name, 3, 3)
    }

    /// With so many pairs of integer and floating-point groups.
    fn with_pairs(name: &str, integer: usize, floating_point: usize) -> Self {
        let folder = common::folder(&format!("hidden-half/{name}"));
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let integer = INTEGER[..integer].iter().zip(&HIDDEN[..3]);
        let integer = integer.map(|pair| ("integer", pair));
        let others = FLOATING_POINT[..floating_point].iter().zip(&HIDDEN[3..]);
        let pairs = integer.chain(others.map(|pair| ("floating point", pair)));
        let mut groups = vec![];
        let mut first = 0;
        for (kind, (pair, hidden)) in pairs {
            for (number, text) in pair.iter().enumerate() {
                let words = || text.split(' ');
                let after = |sign| words().find_map(|word| word.strip_prefix(sign));
                let name = text.split([' ', '+', '-', '!']).take(2);
                let name = name.collect::<Vec<_>>().join(" ");
                let programs: Vec<_> = words().next().into_iter().chain(after('+')).collect();
                let count = programs.len();
                groups.push(Group {
                    kind,
                    name,
                    programs,
                    too_short: after('-'),
                    left_out: after('!'),
                    first,
                    is_hidden: number == *hidden,
                });
                if number == *hidden {
                    first += count;
                }
            }
        }
        let place = Self { folder, groups };
        place.write_programs();
        let list = place.groups.iter().enumerate().map(|(number, group)| {
            let length = 20_000 * (number + 1);
            let line = |name| {
                let smallest = [length, 5][usize::from(Some(name) == group.too_short)];
                format!("  Embench {name} {smallest} {length} {length}\n")
            };
            let programs: String = group.all().map(line).collect();
            format!("{}: {}\n{programs}", group.kind, group.name)
        });
        place.write("benchmark.txt", list.collect::<String>());
        place.write("visible-half.txt", names(&place.groups, false));
        place.write("measurements.txt", "# Invented measurements\n");
        place
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// The sources, of which nothing is read, and what the linker of the stand-in makes.
    fn write_programs(&self) {
        for name in self.groups.iter().flat_map(Group::all) {
            self.write(&format!("embench/src/{name}/{name}.c"), "");
        }
        for name in ["main", "beebsc"] {
            self.write(&format!("embench/support/{name}.c"), "");
        }
        self.write("stand-in/temporary", "");
        // Asking for others is an error.
        self.write("hidden.txt", names(&self.groups, true));
        let hidden = self.groups.iter().filter(|group| group.is_hidden);
        let hidden = hidden.flat_map(|group| &group.programs);
        for (set, name) in ["start", "one", "two", "three"].into_iter().enumerate() {
            for index in 0..hidden.clone().count() {
                for (number, level) in ["O2", "Os"].into_iter().enumerate() {
                    let [turns, others] = size(set, index, number);
                    let program = measured::looping(turns as i64, others);
                    self.write(
                        &format!("stand-in/with/add_in_{name}-{index}-{level}"),
                        program,
                    );
                }
            }
            let rules = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/unproved-rules/toymin.rules"
            );
            let rules = fs::read_to_string(rules).unwrap();
            assert!(rules.contains("select add\n"));
            let rules = rules.replacen("select add\n", &format!("select add_in_{name}\n"), 1);
            self.write(&format!("rules/{name}/toymin.rules"), rules);
        }
        fs::create_dir(self.folder.join("tmp")).unwrap();
    }

    fn log(&self) -> String {
        let text = fs::read_to_string(self.folder.join("measurements.txt")).unwrap();
        let text = text.strip_prefix("# Invented measurements\n");
        text.expect("nothing removes a line").into()
    }

    /// Starts the command for these sets of rules, with the limit 0 for core dumps if the file
    /// `is-real` is there.
    fn start(&self, sets: &str) -> Running<'_> {
        let output = |name: &str| File::create(self.folder.join(name)).unwrap();
        let (_, module) = module_path!().split_once("::").unwrap();
        let test = format!("{module}::command_in_another_process");
        let limit = match self.folder.join("is-real").exists() {
            true => vec!["--core=0:0"],
            false => vec![],
        };
        let child = Command::new("prlimit")
            .args(limit)
            .arg(env::current_exe().unwrap())
            .args(["--exact", &test, "--ignored", "--nocapture"])
            // Otherwise, it writes a line of its own into the output after 60 seconds.
            .arg("--test-threads=1")
            .env(FOLDER, &self.folder)
            .env(SETS, sets)
            .env("VB_EMBENCH", self.folder.join("embench"))
            .env("TMPDIR", self.folder.join("tmp"))
            .env("RUST_BACKTRACE", "1")
            .stdin(Stdio::null())
            .stdout(output("stdout"))
            .stderr(output("stderr"))
            .spawn()
            .unwrap();
        Running { place: self, child }
    }

    /// What the command writes while it works.
    fn progress(&self, sets: &str) -> String {
        let tries = sets
            .split(' ')
            .map(|n| format!("{n}: builds the compiler and tries it\n"));
        let runs = sets.split(' ');
        let runs = runs.map(|name| format!("{name}: compiles and runs the hidden programs\n"));
        let log = self.folder.join("measurements.txt");
        let log = log.display();
        let end = format!(
            "{log} has a new line. Commit it with: git add {log} && \
             git commit -m \"Log a measurement of the hidden half\" && git push\n"
        );
        tries.chain(runs).chain([end]).collect()
    }

    /// The rows of a set of rules, calculated here.
    fn rows(&self, name: &str, set: usize) -> [String; 3] {
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        [
            ("all", ""),
            ("integer", "integer"),
            ("floating point", "floating point"),
        ]
        .map(|(title, kind)| {
            let number = |level: usize, what: usize| {
                let groups = self.groups.iter().filter(|group| group.is_hidden);
                let groups = groups.filter(|group| group.kind.contains(kind));
                let groups = groups.map(|group| {
                    let programs = group.first..group.first + group.programs.len();
                    let logarithms = programs.map(|index| {
                        let of = |set| numbers(set, index, level)[what] as f64;
                        (of(set) / of(0)).ln()
                    });
                    mean(&logarithms.collect::<Vec<_>>())
                });
                format!("{:.3}", mean(&groups.collect::<Vec<_>>()).exp())
            };
            let numbers = [(0, 0), (1, 1), (1, 0), (0, 1)].map(|(l, w)| number(l, w));
            format!("| {name} | {title} | {} |\n", numbers.join(" | "))
        })
    }

    /// Fails if a file that is not one of those that the test wrote has the name of a group or a
    /// program, or a number of one, or if the folder in memory was not only in memory.
    fn has_no_traces(&self) {
        let empty = |name: &str| {
            fs::read_dir(self.folder.join(name))
                .unwrap()
                .next()
                .is_none()
        };
        assert!(empty("files/memory") && empty("tmp"));
        let mut words: Vec<String> = vec![];
        for group in &self.groups {
            words.extend(group.name.split(' ').map(str::to_owned));
            words.extend(group.all().map(str::to_owned));
            if !group.is_hidden {
                continue;
            }
            let programs = group.first..group.first + group.programs.len();
            for (set, level) in (0..4).flat_map(|set| [(set, 0), (set, 1)]) {
                let all = programs
                    .clone()
                    .flat_map(|index| numbers(set, index, level));
                words.extend(all.map(|number| number.to_string()));
            }
        }
        let mut folders = vec![self.folder.join("files")];
        let mut files = ["measurements.txt", "stdout", "stderr"]
            .map(|n| self.folder.join(n))
            .to_vec();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => files.push(path),
                }
            }
        }
        // Something of the compilers is there if one was built, so this looks at the right place.
        let errors = fs::read_to_string(self.folder.join("stderr")).unwrap();
        let was_built = errors.contains("builds the compiler");
        assert!(files.len() > 5 || !was_built, "{files:?}");
        for file in files {
            let Ok(text) = fs::read(&file) else {
                continue;
            };
            let text = format!("{}\n{}", file.display(), String::from_utf8_lossy(&text));
            let text = text.replace(self.folder.to_str().unwrap(), "");
            let found = text.split(|c: char| !c.is_ascii_alphanumeric());
            let found: Vec<_> = found
                .filter(|word| words.iter().any(|w| w == word))
                .collect();
            assert!(found.is_empty(), "{}: {found:?}", file.display());
        }
    }
}

struct Running<'p> {
    place: &'p Place,
    child: Child,
}

impl Running<'_> {
    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.place.folder.join(name)).unwrap()
    }

    fn until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            let ended = self.child.try_wait().unwrap();
            let (out, errors) = (self.text("stdout"), self.text("stderr"));
            assert!(ended.is_none(), "it ended before {what}: {out}{errors}");
            assert!(start.elapsed() < LONG, "not {what}: {out}{errors}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    /// What the command printed until now. It starts again after the first time.
    fn printed(&self) -> String {
        let out = self.text("stdout");
        let (_, out) = out
            .rsplit_once(BEGINS)
            .unwrap_or_else(|| panic!("{out}{}", self.text("stderr")));
        out.into()
    }

    /// Whether it succeeded, what it printed, and its errors. Nothing of the programs is left.
    fn end(mut self) -> (bool, String, String) {
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > LONG {
                self.kill();
                panic!("it does not end: {}", self.text("stderr"));
            }
            thread::sleep(Duration::from_millis(20));
        };
        self.place.has_no_traces();
        (status.success(), self.printed(), self.text("stderr"))
    }
}

impl Drop for Running<'_> {
    /// Also if the test fails.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "other tests start it"]
fn command_in_another_process() {
    let Some(folder) = env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let sets = env::var(SETS).unwrap();
    let sets: Vec<_> = sets
        .split(' ')
        .map(|name| format!("{name}={}", folder.join("rules").join(name).display()))
        .collect();
    let mut arguments = vec![TEST_FOLDER, folder.to_str().unwrap()];
    arguments.extend(sets.iter().map(|set| &**set));
    let mut options = Options::parse(&arguments).unwrap();
    let mut files = Files::in_test_folder(&folder).unwrap();
    options.may_repeat = !folder.join("only-once").exists();
    files.are_real = folder.join("is-real").exists();
    let model = common::model("toymin");
    // Nobody has proved rules of a toy ISA.
    let read = |source: &RuleSource| {
        assert!(!source.allowed.unproved && !source.allowed.hand_written);
        let text = fs::read_to_string(source.file(model))?;
        let mut set = RuleSet::parse(model, &text).map_err(|error| anyhow!("{error}"))?;
        for rule in &mut set.rules {
            // The stand-in does not use it.
            rule.moves_sp = Some(rules::stack_pointer::StackPointer::MustNot);
        }
        Ok(set)
    };
    let hidden = |groups: &[benchmark::Group], place: &Path| {
        let names: String = groups.iter().map(|g| format!("{}\n", g.name)).collect();
        let hidden = fs::read_to_string(folder.join("hidden.txt")).unwrap();
        if names != hidden || folder.join("unreadable").exists() {
            return Err("quokka: an invented error".into());
        }
        assert!(!folder.join("mistake").exists(), "about quokka");
        let (mut list, mut left_out) = programs_of(model, groups, &[], place)?;
        for group in &mut list.groups {
            let all = group.programs.len();
            group
                .programs
                .retain(|program| !program.name.contains("dibbler"));
            if group.programs.len() < all {
                left_out.push("dibbler: an invented reason".into());
            }
        }
        assert_eq!(left_out.len(), names.matches("bilby").count());
        Ok((list, left_out))
    };
    let compiler = |_: &Path| {
        let place = folder.join("stand-in");
        for name in ["build.sh", "library", "clang", "ld.lld"] {
            let _ = fs::remove_file(place.join(name));
        }
        Ok(StandIn::new(model, &place).compiler)
    };
    let small = |_: &Path| {
        let program = programs::measure::Program {
            name: "small".into(),
            files: vec![folder.join("small.c")],
            clang: vec![],
            linker: vec![],
            expected: Ok(vec![]),
            options: sim::Options::steps(100_000),
        };
        Ok(List {
            groups: vec![],
            others: vec![program],
        })
    };
    let parts = Parts {
        read,
        hidden,
        compiler,
        small,
    };
    print!("{BEGINS}");
    io::stdout().flush().unwrap();
    // As `main`, also after a panic.
    let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        options.measure(&PUBLIC, model, parts, (&files, COMMIT))
    }));
    process::exit(match result {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            eprintln!("Error: {error:?}");
            1
        }
        Err(_) => 101,
    });
}

/// What the command writes while it works, if the computer stops something so many times while
/// it measures the set.
fn with_repeats(progress: &str, name: &str, times: usize) -> String {
    let measures = format!("{name}: compiles and runs the hidden programs\n");
    let again = format!("{name}: the computer stopped something, so this is measured again\n");
    progress.replace(&measures, &(measures.clone() + &*again.repeat(times)))
}

fn table(rows: &[String]) -> String {
    format!(
        "Geometric means over the hidden groups, divided by start (below 1 is better):\n\n\
         {HEADER}\n{}",
        rows.concat()
    )
}

/// The error without the backtrace.
fn error(errors: &str) -> &str {
    let (_, error) = errors
        .split_once("Error: ")
        .unwrap_or_else(|| panic!("{errors}"));
    let error = error.split("\n\nStack backtrace").next();
    error.unwrap().trim_end()
}

#[test]
fn prints_only_means_over_the_hidden_groups() {
    let place = Place::new("means");
    let sets = "start one two";
    let (succeeded, out, errors) = place.start(sets).end();
    assert_eq!((succeeded, errors), (true, place.progress(sets)));
    let rows = [place.rows("one", 1), place.rows("two", 2)].concat();
    assert_eq!(out, table(&rows));

    let log = place.log();
    let (time, rest) = log.split_once(' ').unwrap();
    let digits = time.replace(|c: char| c.is_ascii_digit(), "0");
    assert_eq!(digits, "0000-00-00T00:00:00Z");
    let hashes = sets.split(' ').map(|name| {
        let rules = place.folder.join("rules").join(name).join("toymin.rules");
        format!(" {name}={}", sha256(&fs::read_to_string(rules).unwrap()))
    });
    let hashes: String = hashes.collect();
    assert_eq!(rest, format!("commit={COMMIT} isa=toymin{hashes}\n"));
}

#[test]
fn a_run_with_a_failed_program_gets_no_means() {
    let place = Place::new("failures");
    let wrong = measured::program(20, 5, 1);
    place.write("stand-in/with/add_in_two-3-O2", wrong);
    place.write("stand-in/with/add_in_three-2-Os", measured::endless());
    let sets = "start one two three";
    let (succeeded, out, errors) = place.start(sets).end();
    assert_eq!((succeeded, errors), (true, place.progress(sets)));
    let failed = |name| format!("{name}: {FAILED}, so it has no means.\n");
    let expected = table(&place.rows("one", 1));
    assert_eq!(
        out,
        format!("{expected}\n{}{}", failed("two"), failed("three"))
    );
}

/// The compiler of the stand-in fails for all sets of rules, so for the start too. It writes the
/// name of a program, as Clang does.
#[test]
fn without_the_start_there_are_no_means() {
    let place = Place::new("no-start");
    for (number, (what, why)) in [("internal-error", FAILED), ("killed", STOPPED)]
        .into_iter()
        .enumerate()
    {
        let name = format!("stand-in/{what}-3-O2");
        place.write(&name, "quokka: an invented error");
        let (succeeded, out, errors) = place.start("start one").end();
        let expected = format!("start: {why}, so no run can have means");
        assert_eq!((succeeded, &*out, error(&errors)), (false, "", &*expected));
        let again = errors.matches("so this is measured again").count();
        assert_eq!(again, [0, REPEATS][number]);
        assert!(errors.contains(" has a new line. Commit it "));
        assert_eq!(place.log().lines().count(), number + 1);
        fs::remove_file(place.folder.join(name)).unwrap();
    }
}

#[test]
fn what_the_computer_stops_is_measured_again() {
    let place = Place::new("stopped");
    let stop = |which: &str, times: &str| {
        place.write(&format!("stand-in/killed-with/add_in_{which}"), times);
    };
    stop("start-1-O2", "1");
    stop("one-3-Os", "2");
    stop("two-3-Os", "3");
    // Something else is wrong too, so there is no other try.
    stop("three-3-Os", "1");
    let wrong = measured::program(20, 5, 1);
    place.write("stand-in/with/add_in_three-2-O2", wrong);
    let sets = "start one two three";
    let (succeeded, out, errors) = place.start(sets).end();
    let mut expected = place.progress(sets);
    for (name, times) in [("start", 1), ("one", 2), ("two", 2)] {
        expected = with_repeats(&expected, name, times);
    }
    assert_eq!((succeeded, errors), (true, expected));
    let notes =
        format!("\ntwo: {STOPPED}, so it has no means.\nthree: {FAILED}, so it has no means.\n");
    assert_eq!(out, table(&place.rows("one", 1)) + &*notes);
}

/// The error of a build is not about a hidden program, so it is shown.
#[test]
fn an_error_with_one_run_does_not_stop_the_others() {
    let place = Place::new("no-build");
    let path = |name: &str| place.folder.join("stand-in").join(name);
    // Each compiler works for the small program. While the command waits, that of one set breaks.
    let run = |hold: &str, waits: &str, set: &str| {
        place.write(&format!("stand-in/{hold}"), "");
        let mut running = place.start("start one two");
        running.until("waiting", |_| path(waits).exists());
        let broken = format!("killed-library-add_in_{set}");
        place.write(&format!("stand-in/{broken}"), "");
        fs::remove_file(path(hold)).unwrap();
        let ended = running.end();
        fs::remove_file(path(&broken)).unwrap();
        ended
    };
    let (succeeded, out, errors) = run("hold-measured", "measuring", "one");
    assert!(succeeded, "{errors}");
    let why = "one: there is no compiler for the measurements: ";
    assert!(errors.contains(why), "{errors}");
    assert!(!errors.contains("one: compiles and runs"), "{errors}");
    let note = format!("\none: {NOT_MEASURED}, so it has no means.\n");
    assert_eq!(out, table(&place.rows("two", 2)) + &*note);

    let (succeeded, out, errors) = run("hold-program", "held", "start");
    let expected = format!("start: {NOT_MEASURED}, so no run can have means");
    assert_eq!((succeeded, &*out, error(&errors)), (false, "", &*expected));
}

#[test]
fn what_fails_before_the_hidden_programs_is_not_in_the_log() {
    let place = Place::new("before");
    let run = || {
        let (succeeded, out, errors) = place.start("start one").end();
        assert_eq!((succeeded, &*out), (false, ""));
        assert_eq!(place.log(), "");
        errors
    };
    let remove = |name: &str| fs::remove_file(place.folder.join(name)).unwrap();
    // The small program is the first one of its list. Its errors are public.
    let wrong = "stand-in/with/add_in_one-0-O2";
    let right = fs::read(place.folder.join(wrong)).unwrap();
    place.write(wrong, measured::program(20, 5, 1));
    let small = run();
    assert!(error(&small).starts_with("- one: small "), "{small}");
    place.write(wrong, right);

    place.write(
        "stand-in/library-errors",
        "an invented error of the library",
    );
    let library = "start: not all library functions compile, so nothing is measured";
    assert_eq!(error(&run()), library);
    remove("stand-in/library-errors");

    // No compiler is built before these.
    remove("stand-in/builds");
    let without_builds = || {
        let errors = run();
        assert!(!place.folder.join("stand-in/builds").exists());
        errors
    };
    place.write("unreadable", "");
    let unreadable = "the programs of the hidden half cannot be prepared";
    assert_eq!(error(&without_builds()), unreadable);
    remove("unreadable");

    place.write("mistake", "");
    let mistake = "The command ended because of a mistake in itself. Its message is not shown, \
                   because it could be about a hidden program\n";
    assert_eq!(without_builds(), mistake);
    remove("mistake");

    // Linux would start a program that logs the name of whatever crashes.
    place.write("is-real", "");
    let core_dumps = "the limit of core dumps must be 1 byte, and could not be set";
    assert!(error(&without_builds()).starts_with(core_dumps));
    remove("is-real");

    remove("embench/support/main.c");
    let missing = without_builds();
    let missing = error(&missing);
    assert!(missing.starts_with("Embench: ") && missing.ends_with("main.c is missing"));

    // One visible group is missing, and the error does not say which.
    let visible = names(&place.groups, false);
    let (_, rest) = visible.split_once('\n').unwrap();
    place.write("visible-half.txt", rest);
    let expected = "one group of each pair is visible, but this is not so for 1 of 6 pairs";
    assert!(error(&without_builds()).ends_with(expected));
}

/// Nobody can read its files, and the rows that are ready are not lost.
#[test]
fn a_killed_command_leaves_only_rows() {
    let place = Place::new("killed");
    place.write("stand-in/hold-measured-add_in_two", "");
    let mut running = place.start("start one two");
    let measuring = place.folder.join("stand-in/measuring");
    running.until("measuring", |_| measuring.exists());
    // Also while it runs, nobody else sees its files.
    place.has_no_traces();
    running.kill();
    assert_eq!(running.printed(), table(&place.rows("one", 1)));
    drop(running);
    fs::remove_file(place.folder.join("stand-in/hold-measured-add_in_two")).unwrap();
    place.has_no_traces();
    assert_eq!(place.log().lines().count(), 1);

    // Nothing is left that disturbs the next start.
    let (succeeded, out, _) = place.start("start one").end();
    assert_eq!((succeeded, out), (true, table(&place.rows("one", 1))));
    assert_eq!(place.log().lines().count(), 2);
}

#[test]
fn a_second_start_needs_another_word() {
    let place = Place::new("only-once");
    place.write("only-once", "");
    assert!(place.start("start one").end().0);
    let log = place.log();
    let (succeeded, out, errors) = place.start("start one").end();
    assert_eq!((succeeded, &*out, place.log()), (false, "", log.clone()));
    let expected = format!(
        "toymin was measured already:\n    {log}    Only the designer's own message allows \
         another measurement. Then once-more comes in place of once"
    );
    assert!(error(&errors).ends_with(&expected), "{errors}");

    let line = |isa: &str| format!("2027-01-01T00:00:00Z commit=1 isa={isa} start=2\n");
    let log = format!("# isa=c\n\n{}{}", line("a"), line("bc"));
    assert!(check_log(&log, "a").is_err() && check_log(&log, "bc").is_err());
    assert!(check_log(&log, "b").is_ok() && check_log(&log, "c").is_ok());
}

#[test]
fn only_committed_code_measures_the_real_lists() {
    let root = common::folder("hidden-half/commit");
    let git = |arguments: &str| {
        let user = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
        let mut command = Command::new("git");
        command.args(user).args(["-c", "commit.gpgsign=false"]);
        let status = command.args(arguments.split(' ')).current_dir(&root);
        assert!(status.status().unwrap().success(), "{arguments}");
    };
    fs::create_dir_all(root.join("crates")).unwrap();
    fs::write(root.join("crates/a"), "1").unwrap();
    git("init -q");
    git("add crates");
    git("commit -q -m first");
    let check = |is_real: bool| {
        let (hash, is_changed) = commit(&root).unwrap();
        check_commit(Some(Commit { hash, is_changed }), is_real)
    };
    assert!(check(true).is_ok());
    fs::write(root.join("crates/a"), "2").unwrap();
    let error = check(true).err().unwrap().to_string();
    assert!(error.starts_with("vb was built from files that are not committed"));
    assert!(check(false).is_ok());
    assert!(check_commit(None, false).is_err());
}

#[test]
fn a_test_folder_has_no_real_group() {
    let place = Place::new("real-group");
    assert!(Files::in_test_folder(&place.folder).is_ok());
    let list = fs::read_to_string(place.folder.join("benchmark.txt")).unwrap();
    // The first one, whichever half it is in.
    let real = benchmark::read(LIST).unwrap().swap_remove(0).name;
    let list = format!("{list}integer: {real}\n  Embench invented 10000 10000 10000\n");
    place.write("benchmark.txt", list);
    let error = Files::in_test_folder(&place.folder).err().unwrap();
    assert_eq!(
        error.to_string(),
        "a test folder may have only invented groups, and not those of the benchmark"
    );
}

#[test]
fn too_few_groups_have_no_mean() {
    let place = Place::with_pairs("few-of-a-kind", 3, 2);
    let (succeeded, out, _) = place.start("start one").end();
    let few = "\nInteger and floating-point groups have no rows, because there are too few of one \
               kind.\n";
    let [all, ..] = place.rows("one", 1);
    assert_eq!((succeeded, out), (true, table(&[all]) + few));

    let place = Place::with_pairs("few", 1, 1);
    let (succeeded, out, errors) = place.start("start one").end();
    let expected = "there are too few hidden groups for a mean";
    assert_eq!((succeeded, &*out, error(&errors)), (false, "", expected));
}

#[test]
fn needs_once_and_two_sets_of_rules() {
    let parse = Options::parse;
    let options = parse(&[TEST_FOLDER, "x", "start=a", "one=b"]).unwrap();
    assert!(options.may_repeat);
    assert_eq!(options.test_folder, Some("x".into()));
    let sets = [("start", "a"), ("one", "b")];
    let sets = sets.map(|(name, folder)| (name.into(), folder.into()));
    assert_eq!(options.sets, sets);
    for (word, may_repeat) in [(ONCE, false), (ONCE_MORE, true)] {
        let options = parse(&[word, "start=a", "one=b"]).unwrap();
        assert_eq!(options.may_repeat, may_repeat);
        assert_eq!((options.test_folder, options.sets), (None, sets.to_vec()));
    }
    for wrong in [
        &[][..],
        &["start=a", "one=b"],
        &[ONCE],
        &[ONCE, "start=a"],
        &[ONCE, "start=a", "start=b"],
        &[ONCE, "start=a", "b"],
        &[ONCE, "start=a", "one two=b"],
        &[ONCE, "start=a", "one|two=b"],
        &[ONCE, TEST_FOLDER, "x", "start=a", "one=b"],
        &[TEST_FOLDER, "start=a", "one=b"],
    ] {
        assert!(parse(wrong).is_err(), "{wrong:?}");
    }
}
