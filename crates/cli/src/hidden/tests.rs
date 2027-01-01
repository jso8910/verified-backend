//! The complete command with invented programs, groups and lists, and a stand-in for LLVM. It
//! runs in another process, because it starts itself again, and because tests kill it.
use std::{
    env,
    os::unix::fs::{PermissionsExt, symlink},
    process::{self, Child, Stdio},
    time::Instant,
};

use cli::{secret::hash_line, unseen::PUBLIC};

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

/// Two of the same line are a pair. The first word is a program, and so is a word after `+`.
const INTEGER: [[&str; 2]; 3] = [
    ["quokka sums +quoll", "wombat trees"],
    ["numbat hashes", "bilby paths"],
    ["dunnart words", "potoroo bits"],
];
const FLOATING_POINT: [[&str; 2]; 3] = [
    ["galah waves", "brolga filters"],
    ["corella roots", "drongo curves"],
    ["lorikeet fields", "kookaburra angles"],
];
/// Which one of each pair is hidden.
const HIDDEN: [usize; 6] = [0, 1, 1, 0, 0, 1];

struct Group {
    kind: &'static str,
    name: String,
    programs: Vec<&'static str>,
    /// The number of its first program in the list.
    first: usize,
    is_hidden: bool,
}

struct Place {
    folder: PathBuf,
    groups: Vec<Group>,
}

/// The cycles and the bytes of a program, which are different for all.
fn numbers(set: usize, index: usize, level: usize) -> [usize; 2] {
    let mixed = (index + 2) * (set + 3) * (level + 5) * 977 % 2003;
    let runs = 4001 + 2 * mixed;
    [runs + 3, 4 * (runs + 3 + others(mixed))]
}

fn others(mixed: usize) -> usize {
    mixed * 31 % 1999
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
                let (name, more) = text
                    .split_once(" +")
                    .map_or((*text, None), |(a, b)| (a, Some(b)));
                let word = name.split(' ').next().unwrap();
                let programs: Vec<_> = [Some(word), more].into_iter().flatten().collect();
                let count = programs.len();
                groups.push(Group {
                    kind,
                    name: name.into(),
                    programs,
                    first,
                    is_hidden: number == *hidden,
                });
                first += count;
            }
        }
        let place = Self { folder, groups };
        place.write_programs();
        let list = place.groups.iter().enumerate().map(|(number, group)| {
            let length = 20_000 * (number + 1);
            let line = |name| format!("  Embench {name} {length} {length} {length}\n");
            let programs: String = group.programs.iter().map(line).collect();
            format!("{}: {}\n{programs}", group.kind, group.name)
        });
        place.write("benchmark.txt", list.collect::<String>());
        place.write("visible-half.txt", names(&place.groups, false));
        place.write("openings.txt", "# Invented openings\n");
        place.write_secret(&place.groups);
        place
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// The sources, of which nothing is read, and what the linker of the stand-in makes.
    fn write_programs(&self) {
        // The list of programs that cannot work names `md5sum`. No group here has it.
        let all = self.groups.iter().flat_map(|group| &group.programs);
        for name in all.chain([&"md5sum"]) {
            self.write(&format!("embench/src/{name}/{name}.c"), "");
        }
        let count = self.groups.iter().map(|group| group.programs.len()).sum();
        for (set, name) in ["start", "one", "two", "three"].into_iter().enumerate() {
            for index in 0..count {
                for (number, level) in ["O2", "Os"].into_iter().enumerate() {
                    let [cycles, bytes] = numbers(set, index, number);
                    let program = measured::program(cycles - 3, bytes / 4 - cycles, 0);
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

    /// As the example `hidden-half` writes it, with the public hash.
    fn write_secret(&self, groups: &[Group]) {
        let [hidden, visible] = [true, false].map(|half| names(groups, half));
        let text = format!(
            "Invented\n\n{}{}{}{visible}",
            secret::HIDDEN,
            hidden.trim_end(),
            secret::VISIBLE
        );
        self.write("secret/half.txt", &text);
        self.write("half.sha256", hash_line(&text, &self.secret()).unwrap());
        self.unlock(0);
    }

    fn secret(&self) -> PathBuf {
        self.folder.join("secret/half.txt")
    }

    /// As the designer does it.
    fn unlock(&self, mode: u32) {
        fs::set_permissions(self.secret(), fs::Permissions::from_mode(mode)).unwrap();
    }

    fn is_locked(&self) -> bool {
        permissions(&self.secret()).unwrap() == 0
    }

    fn openings(&self) -> String {
        let text = fs::read_to_string(self.folder.join("openings.txt")).unwrap();
        let text = text.strip_prefix("# Invented openings\n");
        text.expect("nothing removes a line").into()
    }

    /// Starts the command for these sets of rules.
    fn start(&self, sets: &str) -> Running<'_> {
        let output = |name: &str| File::create(self.folder.join(name)).unwrap();
        let (_, module) = module_path!().split_once("::").unwrap();
        let test = format!("{module}::command_in_another_process");
        let child = Command::new(env::current_exe().unwrap())
            .args(["--exact", &test, "--ignored", "--nocapture"])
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

    /// Everything until the command waits for the file.
    fn ready(&self, sets: &str) -> String {
        let sets = sets.split(' ').map(|name| {
            format!("{name}: builds the compiler\n{name}: compiles and runs all programs\n")
        });
        let sets: String = sets.collect();
        format!(
            "{sets}All programs are measured. To open the hidden half once, type:\nchmod 400 {}\n",
            self.secret().display()
        )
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
            words.extend(group.programs.iter().map(|name| name.to_string()));
            let programs = group.first..group.first + group.programs.len();
            for (set, level) in (0..4).flat_map(|set| [(set, 0), (set, 1)]) {
                let all = programs
                    .clone()
                    .flat_map(|index| numbers(set, index, level));
                words.extend(all.map(|number| number.to_string()));
            }
        }
        let mut folders = vec![self.folder.join("files")];
        let mut files = ["openings.txt", "stdout", "stderr"]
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
        // Something of the compilers is there, so this looks at the right place.
        assert!(files.len() > 5, "{files:?}");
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

    fn until_ready(&mut self) {
        self.until("ready", |running| {
            running.text("stderr").contains("\nchmod 400 ")
        });
        assert!(self.place.is_locked());
    }

    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    /// Whether it succeeded, what it printed, and its errors.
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
        let out = self.text("stdout");
        let (_, out) = out.split_once(BEGINS).unwrap_or_else(|| panic!("{out}"));
        (status.success(), out.into(), self.text("stderr"))
    }

    /// Opens the file, and gives the same as [`Self::end`].
    fn open_and_end(mut self) -> (bool, String, String) {
        self.until_ready();
        self.place.unlock(0o400);
        let place = self.place;
        let ended = self.end();
        assert!(place.is_locked());
        place.has_no_traces();
        ended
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
    let options = Options::parse(&arguments).unwrap();
    let files = Files::in_test_folder(&folder).unwrap();
    let model = common::model("toymin");
    // Nobody has proved rules of a toy ISA.
    let read = |source: &RuleSource| {
        assert!(!source.allowed.unproved && !source.allowed.hand_written);
        let text = fs::read_to_string(source.file(model))?;
        RuleSet::parse(model, &text).map_err(|error| anyhow!("{error}"))
    };
    let compiler = |_: &Path| {
        let place = folder.join("stand-in");
        for name in ["build.sh", "library", "clang", "ld.lld"] {
            let _ = fs::remove_file(place.join(name));
        }
        Ok(StandIn::new(model, &place).compiler)
    };
    let result = options.measure(&PUBLIC, model, (read, compiler), (&files, COMMIT));
    print!("{BEGINS}");
    // As `main`.
    match &result {
        Ok(means) => print!("{means}"),
        Err(error) => eprintln!("Error: {error:?}"),
    }
    std::io::stdout().flush().unwrap();
    process::exit(result.is_err().into());
}

fn title(rows: &[String]) -> String {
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
    error
        .split("\n\nStack backtrace")
        .next()
        .unwrap()
        .trim_end()
}

#[test]
fn prints_only_means_over_the_hidden_groups() {
    let place = Place::new("means");
    let mut running = place.start("start one two");
    running.until_ready();
    // From outside, nothing of it can be seen.
    place.has_no_traces();
    assert_eq!(place.openings(), "");
    let sets = "start one two";
    let (succeeded, out, errors) = running.open_and_end();
    assert_eq!((succeeded, errors), (true, place.ready(sets)));
    let rows = [place.rows("one", 1), place.rows("two", 2)].concat();
    assert_eq!(out, title(&rows));

    let openings = place.openings();
    let (time, rest) = openings.split_once(' ').unwrap();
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
    // One in the hidden half and one in the visible half.
    place.write("stand-in/with/add_in_two-0-O2", measured::program(20, 5, 1));
    place.write("stand-in/with/add_in_three-2-Os", measured::endless());
    let (succeeded, out, errors) = place.start("start one two three").open_and_end();
    assert_eq!(
        (succeeded, errors),
        (true, place.ready("start one two three"))
    );
    let failed = |name| format!("{name}: {FAILED}.\n");
    let expected = title(&place.rows("one", 1));
    assert_eq!(
        out,
        format!("{expected}\n{}{}", failed("two"), failed("three"))
    );
}

#[test]
fn what_fails_before_the_opening_opens_nothing() {
    let place = Place::new("before");
    let run = |sets: &str, expected: &str| {
        let (succeeded, out, errors) = place.start(sets).end();
        assert_eq!((succeeded, &*out, error(&errors)), (false, "", expected));
        assert!(place.is_locked());
        assert_eq!(place.openings(), "");
        place.has_no_traces();
    };
    let remove = |name: &str| fs::remove_file(place.folder.join(name)).unwrap();
    // Of a hidden and of a visible program.
    for index in [0, 2] {
        let name = format!("stand-in/internal-error-{index}-O2");
        place.write(&name, "quokka: an invented error");
        run("start one", &format!("start: {FAILED}. Nothing was opened"));
        remove(&name);
        let name = format!("stand-in/killed-{index}-Os");
        place.write(&name, "");
        let stopped = "a time limit or something else stopped a program, which says nothing about \
                       the rules. Nothing was opened, so this can start again";
        run("start one", &format!("start\n\nCaused by:\n    {stopped}"));
        remove(&name);
    }
    place.write("stand-in/with/add_in_one-1-O2", measured::program(20, 5, 1));
    run(
        "start one",
        &format!("every run: {FAILED}. Nothing was opened"),
    );
}

#[test]
fn a_killed_command_leaves_the_file_closed() {
    let place = Place::new("killed");
    place.write("stand-in/hold-measured", "");
    let mut running = place.start("start one");
    let measuring = place.folder.join("stand-in/measuring");
    running.until("measuring", |_| measuring.exists());
    running.kill();
    drop(running);
    fs::remove_file(place.folder.join("stand-in/hold-measured")).unwrap();
    assert!(place.is_locked());
    place.has_no_traces();

    let mut running = place.start("start one");
    running.until_ready();
    running.kill();
    drop(running);
    assert!(place.is_locked());
    place.has_no_traces();
    assert_eq!(place.openings(), "");

    // Nothing is left that disturbs the next start.
    let (succeeded, out, _) = place.start("start one").open_and_end();
    assert_eq!((succeeded, out), (true, title(&place.rows("one", 1))));
    assert_eq!(place.openings().lines().count(), 1);
}

#[test]
fn only_a_closed_file_is_waited_for() {
    let place = Place::new("closed");
    let run = || {
        let (succeeded, out, errors) = place.start("start one").end();
        assert_eq!((succeeded, &*out), (false, ""));
        assert_eq!(place.openings(), "");
        assert!(!place.folder.join("files").exists());
        error(&errors).to_owned()
    };
    // As if it was killed before it could close the file.
    place.unlock(0o400);
    let left_open = run();
    assert!(
        left_open.contains("has permissions, but should have none"),
        "{left_open}"
    );
    place.unlock(0);
    let secret = place.secret();
    let other = place.folder.join("secret/other.txt");
    fs::rename(&secret, &other).unwrap();
    symlink(&other, &secret).unwrap();
    assert!(run().ends_with("is not a file"));
    fs::remove_file(&secret).unwrap();
    assert!(run().contains("No such file"));
}

#[test]
fn wrong_secret_files_give_fixed_errors() {
    let place = Place::new("wrong");
    let run = |expected: &str, openings: usize| {
        let (succeeded, out, errors) = place.start("start one").open_and_end();
        assert_eq!((succeeded, &*out, error(&errors)), (false, "", expected));
        assert_eq!(place.openings().lines().count(), openings);
    };
    let hash = fs::read_to_string(place.folder.join("half.sha256")).unwrap();
    let wrong = match hash.strip_prefix('0') {
        Some(rest) => format!("1{rest}"),
        None => format!("0{}", &hash[1..]),
    };
    place.write("half.sha256", wrong);
    run("the secret file does not have the public hash", 1);
    place.write("half.sha256", hash);

    // The other half is a possible one too, and the hash is right.
    let visible = names(&place.groups, true);
    place.write("visible-half.txt", visible);
    run("the visible half is not the one of the public list", 2);
}

#[test]
fn too_few_groups_have_no_mean() {
    let place = Place::with_pairs("few-of-a-kind", 3, 2);
    let (succeeded, out, _) = place.start("start one").open_and_end();
    let few = "\nInteger and floating-point groups have no rows, because there are too few of one \
               kind.\n";
    let [all, ..] = place.rows("one", 1);
    assert_eq!((succeeded, out), (true, title(&[all]) + few));

    let place = Place::with_pairs("few", 1, 1);
    let (succeeded, out, errors) = place.start("start one").open_and_end();
    let expected = "there are too few hidden groups for a mean";
    assert_eq!((succeeded, &*out, error(&errors)), (false, "", expected));
}

#[test]
fn needs_two_sets_of_rules() {
    let parse = Options::parse;
    let options = parse(&[TEST_FOLDER, "x", "start=a", "one=b"]).unwrap();
    assert_eq!(options.test_folder, Some("x".into()));
    let sets = [("start", "a"), ("one", "b")];
    let sets = sets.map(|(name, folder)| (name.into(), folder.into()));
    assert_eq!(options.sets, sets);
    assert_eq!(parse(&["start=a", "one=b"]).unwrap().test_folder, None);
    for wrong in [
        &[][..],
        &["start=a"],
        &["start=a", "start=b"],
        &["start=a", "b"],
        &["start=a", "one two=b"],
        &["start=a", "one|two=b"],
        &["start=a", "one=b", TEST_FOLDER, "x"],
        &[TEST_FOLDER, "start=a", "one=b"],
    ] {
        assert!(parse(wrong).is_err(), "{wrong:?}");
    }
}
