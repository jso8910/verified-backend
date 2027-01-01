//! Tests the choice of the hidden half, and the command that writes the visible one, only with
//! invented groups.
use std::{
    env,
    fs::{self, Permissions},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, exit},
};

use cli::{
    benchmark::{pairs, read, visible},
    secret::{hash_line, sha256},
};

#[path = "../examples/hidden-half/choose.rs"]
#[allow(dead_code, reason = "the tests never use the real paths")]
mod choose;
#[path = "../examples/visible-half/write.rs"]
mod write;
use choose::{RANDOM_BYTES, create_locked, once, split};
use write::{Files, open_once};

/// Four integer groups and one that is left over, three with floating point, two that
/// have only long programs, and one that is too short.
const INVENTED: &str = "\
integer: i4\n  Embench i4 40000 40000 40000
integer: i1\n  Embench i1 10000 10000 10000
integer: too short\n  Embench s 9999 900000000 500000
integer: i3\n  Embench i3 20000 90000 30000
  Embench ignored 9999 90000000 80000000
integer: i5\n  Embench i5 50000 300000000 200000
  TACLeBench i5 50000 200000000 200000
integer: i2\n  Embench i2a 10000 10000 10000
  Embench i2b 20000 90000 80000
floating point: f3\n  Embench f3 90000 90000 90000
floating point: long f\n  Embench lf 200000 200000001 300000
floating point: f1\n  Embench f1 11000 11000 11000
floating point: f2\n  Embench f2 12000 12000 12000
integer: long i\n  Embench li 300000 900000000 400000
";

const PAIRS: [[&str; 2]; 5] = [
    ["i1", "i2"],
    ["i3", "i4"],
    ["f1", "f2"],
    ["long f", "long i"],
    ["i5", "f3"],
];

#[test]
fn neighbours_form_pairs() {
    assert_eq!(pairs(&read(INVENTED).unwrap()).unwrap(), PAIRS);
}

#[test]
fn a_group_without_a_neighbour_is_an_error() {
    let list = "integer: a\n  Embench a 10000 10000 10000\n";
    let error = pairs(&read(list).unwrap()).unwrap_err();
    assert_eq!(error.to_string(), "1 groups have no neighbour");
}

#[test]
fn each_pair_has_its_own_bit() {
    for seed in 0..32_u8 {
        let halves = split(&PAIRS, &[seed]);
        for (number, pair) in PAIRS.iter().enumerate() {
            let bit = usize::from(seed >> number & 1);
            let found = [halves[0][number], halves[1][number]];
            assert_eq!(found, [pair[bit], pair[1 - bit]]);
        }
    }
    // The bits go on in the next byte.
    let many = [["a", "b"]; 9];
    assert_eq!(split(&many, &[0, 1])[0].concat(), "aaaaaaaab");
}

/// An empty folder, and the paths of the two files in it.
fn files(name: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("hidden-half")
        .join(name);
    _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    (folder.join("secret/half.txt"), folder.join("half.sha256"))
}

fn has_no_permissions(path: &Path) -> bool {
    path.metadata().unwrap().permissions().mode() & 0o777 == 0
}

/// Reads the secret file, which needs a permission first.
fn unlock(secret: &Path) -> String {
    assert!(has_no_permissions(secret));
    fs::set_permissions(secret, Permissions::from_mode(0o400)).unwrap();
    fs::read_to_string(secret).unwrap()
}

/// If the script is stopped while it writes, nobody can read what is there.
#[test]
fn the_secret_file_is_locked_before_it_has_any_text() {
    let (_, path) = files("locked");
    let mut file = create_locked(&path).unwrap();
    assert!(has_no_permissions(&path));
    file.write_all(b"text").unwrap();
    assert!(has_no_permissions(&path));
    assert_eq!(unlock(&path), "text");
    assert!(create_locked(&path).is_err());
}

#[test]
fn the_choice_is_written_once() {
    let (secret, hash) = files("once");
    let mut random = [0xab; RANDOM_BYTES];
    random[0] = 0b10110;
    once(INVENTED, &secret, &hash, &random).unwrap();
    let hash_text = fs::read_to_string(&hash).unwrap();
    let again = |secret: &Path, hash: &Path| {
        let error = once(INVENTED, secret, hash, &[1; RANDOM_BYTES]).unwrap_err();
        assert!(error.to_string().starts_with("already chosen: "), "{error}");
    };
    again(&secret, &hash);
    // One of the two files is enough.
    let (other_secret, other_hash) = files("other");
    again(&secret, &other_hash);
    again(&other_secret, &hash);
    assert!(!other_secret.exists() && !other_hash.exists());
    assert_eq!(fs::read_to_string(&hash).unwrap(), hash_text);

    let text = unlock(&secret);
    assert!(text.starts_with("# WARNING: "));
    let list = sha256(INVENTED);
    assert!(text.contains(&format!("\nSHA-256 of tests/benchmark.txt: {list}\n")));
    assert!(
        text.ends_with("\nHidden:\ni1\ni4\nf2\nlong f\nf3\n\nVisible:\ni2\ni3\nf1\nlong i\ni5\n")
    );
    let check = Command::new("sha256sum")
        .args(["--check", "--status"])
        .arg(&hash)
        .current_dir(secret.parent().unwrap())
        .status();
    assert!(check.unwrap().success());
}

#[test]
fn the_hash_covers_all_random_bits() {
    let mut hashes = vec![];
    for changed in [None, Some(0), Some(31), Some(32), Some(47)] {
        let (secret, hash) = files("random");
        let mut random = [0; RANDOM_BYTES];
        if let Some(byte) = changed {
            random[byte] = 0x80;
        }
        once(INVENTED, &secret, &hash, &random).unwrap();
        hashes.push(fs::read_to_string(hash).unwrap());
    }
    hashes.sort();
    hashes.dedup();
    assert_eq!(hashes.len(), 5);
}

#[test]
fn a_wrong_list_chooses_nothing() {
    let (secret, hash) = files("wrong");
    assert!(once("integer: a\n", &secret, &hash, &[0; RANDOM_BYTES]).is_err());
    assert!(!secret.exists() && !hash.exists());
}

/// Without `create_new`, a second start at the same moment could empty the first hash.
#[test]
fn only_one_of_several_starts_chooses() {
    for _ in 0..200 {
        let (secret, hash) = files("several");
        let start = std::sync::Barrier::new(4);
        let chosen = std::thread::scope(|scope| {
            let starts = [1, 2, 3, 4].map(|random| {
                let (secret, hash, start) = (&secret, &hash, &start);
                scope.spawn(move || {
                    start.wait();
                    once(INVENTED, secret, hash, &[random; RANDOM_BYTES]).is_ok()
                })
            });
            starts
                .into_iter()
                .map(|s| s.join().unwrap())
                .filter(|ok| *ok)
                .count()
        });
        assert_eq!(chosen, 1);
        // The others left its hash as it is.
        let hash = fs::read_to_string(&hash).unwrap();
        assert!(hash.starts_with(&sha256(&unlock(&secret))));
    }
}

/// The names that a choice with [`RANDOM`] hides.
const HIDDEN: [&str; 5] = ["i1", "i4", "f2", "long f", "f3"];
const VISIBLE: &str = "f1\ni2\ni3\ni5\nlong i\n";

const RANDOM: [u8; RANDOM_BYTES] = {
    let mut random = [0xab; RANDOM_BYTES];
    random[0] = 0b10110;
    random
};

/// A folder in which the invented groups are chosen, for the command `visible-half`.
fn chosen(name: &str) -> (PathBuf, Files) {
    let (secret, hash) = files(name);
    once(INVENTED, &secret, &hash, &RANDOM).unwrap();
    let folder = hash.parent().unwrap().to_path_buf();
    fs::write(folder.join("benchmark.txt"), INVENTED).unwrap();
    let files = Files::in_test_folder(&folder);
    assert_eq!((&files.secret, &files.hash), (&secret, &hash));
    (folder, files)
}

const TEST_FOLDER: &str = "VISIBLE_HALF_TEST_FOLDER";

/// Not a test of its own: [`start`] starts this, to see all that the command prints.
#[test]
fn the_command_in_a_process_of_its_own() {
    let Some(folder) = env::var_os(TEST_FOLDER) else {
        return;
    };
    let folder = Path::new(&folder);
    let list = fs::read_to_string(folder.join("benchmark.txt")).unwrap();
    if let Err(error) = write::run(&list, &Files::in_test_folder(folder)) {
        // As if `main` returned it.
        eprintln!("Error: {error:?}");
        exit(1);
    }
}

/// Runs the command. Gives whether it succeeded, and its output without the path of the folder.
/// Whatever happens, the output says nothing about the choice, and the secret file is locked.
fn start(folder: &Path) -> (bool, String) {
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "the_command_in_a_process_of_its_own",
            "--nocapture",
        ])
        .env(TEST_FOLDER, folder)
        .env("RUST_BACKTRACE", "0")
        .output()
        .unwrap();
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8(text).unwrap();
    // The path can have anything in it.
    let text = text.replace(folder.to_str().unwrap(), "FOLDER");
    let names = PAIRS.iter().flatten().copied();
    for secret in names.chain(["abab", "16ab", "Hidden:", "Seed"]) {
        assert!(!text.contains(secret), "{secret} is in the output: {text}");
    }
    assert!(has_no_permissions(&folder.join("secret/half.txt")));
    assert!(!folder.join("visible-half.new").exists());
    (output.status.success(), text)
}

/// The command stops with this error, and writes nothing.
fn fails(folder: &Path, expected: &str) {
    let (succeeded, text) = start(folder);
    assert!(!succeeded && text.contains(expected), "{text}");
    assert!(!text.contains("is written"), "{text}");
    assert!(!folder.join(write::NAME).exists());
}

/// Replaces the secret file, and the public hash too.
fn replace(files: &Files, text: &str) {
    fs::remove_file(&files.secret).unwrap();
    let mut file = create_locked(&files.secret).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    fs::write(&files.hash, hash_line(text, &files.secret).unwrap()).unwrap();
}

/// What the choice wrote. The file is locked again afterwards.
fn secret_text(files: &Files) -> String {
    let mut text = String::new();
    let mut file = open_once(&files.secret).unwrap();
    file.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn only_the_visible_names_are_written() {
    let (folder, files) = chosen("visible");
    let before = secret_text(&files);
    let (succeeded, text) = start(&folder);
    assert!(succeeded, "{text}");
    let printed: Vec<_> = text.lines().filter(|l| l.contains("FOLDER")).collect();
    let expected = "FOLDER/visible-half.txt is written. Commit it with: \
        git add tests/visible-half.txt && \
        git commit -m \"Add the visible half of the benchmark\" && git push";
    // The first line of a test begins with its name.
    assert!(
        matches!(printed[..], [line] if line.ends_with(expected)),
        "{text}"
    );

    let written = fs::read_to_string(&files.visible).unwrap();
    let (comments, names): (Vec<_>, Vec<_>) = written.lines().partition(|l| l.starts_with('#'));
    assert_eq!(names, VISIBLE.lines().collect::<Vec<_>>());
    assert_eq!(comments.len(), 2);
    assert!(HIDDEN.iter().all(|name| !written.contains(name)));
    // How the optimization harness reads it. `long i` has no program that can be measured.
    let groups = visible(INVENTED, &written).unwrap();
    let groups: Vec<_> = groups.iter().map(|group| group.name).collect();
    assert_eq!(groups, ["i3", "i5", "i2", "f1"]);

    // The second start changes nothing, and does not need the secret file.
    fs::remove_file(&files.hash).unwrap();
    let (succeeded, text) = start(&folder);
    assert!(!succeeded && text.contains("FOLDER/visible-half.txt exists already"));
    assert_eq!(fs::read_to_string(&files.visible).unwrap(), written);
    assert_eq!(secret_text(&files), before);
}

#[test]
fn a_wrong_or_missing_hash_writes_nothing() {
    let (folder, files) = chosen("wrong hash");
    let right = fs::read_to_string(&files.hash).unwrap();
    let changed = if right.starts_with('0') { "1" } else { "0" };
    let wrong = format!("{changed}{}", &right[1..]);
    for hash in [wrong.as_str(), "", right.trim_end()] {
        fs::write(&files.hash, hash).unwrap();
        fails(
            &folder,
            "Error: the secret file does not have the public hash",
        );
    }
    fs::remove_file(&files.hash).unwrap();
    fails(&folder, "Error: FOLDER/half.sha256");
}

#[test]
fn wrong_halves_write_nothing() {
    let (folder, files) = chosen("wrong halves");
    let right = secret_text(&files);
    let halves = "the two halves do not have exactly one group of each pair of the list";
    let format = "the secret file does not have the format of the draw";
    for (from, to, expected) in [
        // Missing in one half or the other.
        ("\ni4\n", "\n", halves),
        ("\ni3\n", "\n", halves),
        // Twice, with and without another one missing.
        ("\ni4\n", "\ni4\ni4\n", halves),
        ("\ni3\n", "\ni2\n", halves),
        ("\ni4\n", "\ni1\n", halves),
        // In both halves.
        ("\ni3\n", "\ni4\n", halves),
        ("\ni3\n", "\ni3\ni4\n", halves),
        // Both of one pair in one half, and both of another in the other.
        (
            "i4\nf2\nlong f\nf3\n\nVisible:\ni2\ni3\nf1",
            "i4\ni3\nlong f\nf3\n\nVisible:\ni2\nf2\nf1",
            halves,
        ),
        // Unknown, or too short to count.
        ("\ni4\n", "\ni6\n", halves),
        ("\ni3\n", "\ntoo short\n", halves),
        ("\ni3\n", "\ni3\ni6\n", halves),
        ("Visible:", "Other:", format),
        ("Hidden:", "Other:", format),
    ] {
        let wrong = right.replacen(from, to, 1);
        assert_ne!(wrong, right);
        replace(&files, &wrong);
        fails(&folder, &format!("Error: {expected}"));
    }
    replace(&files, "");
    fails(&folder, &format!("Error: {format}"));
    // The same with the right halves works, so the errors above come from the changes.
    replace(&files, &right);
    assert!(start(&folder).0);
}

/// The hash is right, but the pairs are not those of today's list.
#[test]
fn another_list_writes_nothing() {
    let (folder, _) = chosen("another list");
    let list = folder.join("benchmark.txt");
    // Now `i1` and `i3` are neighbours.
    let other = INVENTED.replace("i1 10000 10000 10000", "i1 10000 90000 30001");
    fs::write(&list, other).unwrap();
    fails(&folder, "Error: the two halves do not have");
    fs::write(&list, "integer: a\n").unwrap();
    fails(&folder, "Error: no programs: a");
}

#[test]
fn a_secret_file_that_is_no_text_writes_nothing() {
    let (folder, files) = chosen("no text");
    fs::remove_file(&files.secret).unwrap();
    let mut file = create_locked(&files.secret).unwrap();
    file.write_all(b"i1\xff\n").unwrap();
    fails(&folder, "Error: the secret file cannot be read as text");
}

/// It has no permissions again before anybody reads it, so a kill while the command reads,
/// checks or writes leaves nothing open.
#[test]
fn the_secret_file_is_locked_before_it_is_read() {
    let (_, files) = chosen("read");
    let mut file = open_once(&files.secret).unwrap();
    assert!(has_no_permissions(&files.secret));
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    assert!(text.contains("\nHidden:\n"));
}

/// Then somebody may have read it, or the command was killed while it opened the file.
#[test]
fn a_secret_file_with_permissions_is_not_opened() {
    let (folder, files) = chosen("permissions");
    for mode in [0o400, 0o200, 0o004, 0o600] {
        fs::set_permissions(&files.secret, Permissions::from_mode(mode)).unwrap();
        let error = write::run(INVENTED, &files).unwrap_err().to_string();
        assert!(error.contains("has permissions, but should have none"));
        let found = files.secret.metadata().unwrap().permissions().mode();
        assert_eq!(found & 0o777, mode);
        assert!(!files.visible.exists());
    }
    // Neither is another file that a link leads to.
    fs::set_permissions(&files.secret, Permissions::from_mode(0o000)).unwrap();
    let moved = folder.join("moved");
    fs::rename(&files.secret, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &files.secret).unwrap();
    fails(&folder, "Error: FOLDER/secret/half.txt is not a file");
}

/// A file that a stopped start left, or a link that leads nowhere.
#[test]
fn nothing_is_replaced() {
    let (_, files) = chosen("left over");
    let new = files.visible.with_extension("new");
    for path in [&new, &files.visible] {
        std::os::unix::fs::symlink("nowhere", path).unwrap();
        let error = write::run(INVENTED, &files).unwrap_err().to_string();
        assert_eq!(error, format!("{} exists already", path.display()));
        fs::remove_file(path).unwrap();
    }
    // A folder that cannot be written.
    let folder = files.visible.parent().unwrap();
    fs::set_permissions(folder, Permissions::from_mode(0o500)).unwrap();
    let result = write::run(INVENTED, &files);
    fs::set_permissions(folder, Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err() && !files.visible.exists() && !new.exists());
    assert!(has_no_permissions(&files.secret));
}

/// `vb hidden-half` has the same condition for the rules as `vb generate`. It fails before it
/// builds or opens anything. The unit tests of the command are in `src/hidden/tests.rs`.
#[test]
fn rules_without_a_proof_are_not_measured() {
    let (secret, hash) = files("unproved");
    let folder = hash.parent().unwrap();
    fs::create_dir(secret.parent().unwrap()).unwrap();
    fs::write(&secret, "").unwrap();
    fs::set_permissions(&secret, Permissions::from_mode(0o000)).unwrap();
    fs::write(&hash, "").unwrap();
    fs::write(folder.join("benchmark.txt"), INVENTED).unwrap();
    fs::write(folder.join("visible-half.txt"), "i1\ni3\nf1\nlong f\ni5\n").unwrap();
    fs::write(folder.join("openings.txt"), "").unwrap();
    let rules = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");
    let output = Command::new(env!("CARGO_BIN_EXE_vb"))
        .args(["hidden-half", "rv32im", "--test-folder"])
        .arg(folder)
        .args([format!("start={rules}"), format!("one={rules}")])
        .output()
        .unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success() && output.stdout.is_empty());
    assert!(
        errors.contains("nothing has proved these rules"),
        "{errors}"
    );
    assert!(has_no_permissions(&secret));
    assert_eq!(fs::read_to_string(folder.join("openings.txt")).unwrap(), "");
}
