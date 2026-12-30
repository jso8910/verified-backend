//! Tests the choice of the hidden half, only with invented groups.
use std::{
    fs::{self, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use cli::benchmark::read;

#[path = "../examples/hidden-half/choose.rs"]
mod choose;
use choose::{RANDOM_BYTES, create_locked, once, pairs, sha256, split};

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
