//! Runs `tests/c/memory_functions.c` on this computer with our own `memcpy`, `memmove`
//! and `memset`, and with wrong versions of them, which it must find. The tests `mc`
//! run the same program on the generated targets.
use std::{fs, path::Path, process::Command};

const TESTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests");

/// Each with a part of the source that occurs once, and what replaces it.
const MISTAKES: [(&str, &str, &str); 12] = [
    (
        "only the target must be aligned",
        "is_aligned(dst) && is_aligned(src)",
        "is_aligned(dst)",
    ),
    (
        "only the source must be aligned",
        "is_aligned(dst) && is_aligned(src)",
        "is_aligned(src)",
    ),
    (
        "only one address of memmove",
        "is_aligned(d) && is_aligned(s)",
        "is_aligned(d)",
    ),
    ("half a word is aligned", "% sizeof(word) == 0", "% 2 == 0"),
    (
        "a copy without its last bytes",
        "for (; i < n; i++) {\n        dst[i] = src[i];",
        "for (; i + 1 < n; i++) {\n        dst[i] = src[i];",
    ),
    (
        "one word too many",
        "for (; n - i >= sizeof(word); i += sizeof(word)) {\n            *(word *)(dst + i)",
        "for (; n > i; i += sizeof(word)) {\n            *(word *)(dst + i)",
    ),
    (
        "memmove always goes forward",
        "(uintptr_t)d < (uintptr_t)s",
        "(uintptr_t)d != (uintptr_t)s",
    ),
    (
        "memmove copies nothing if the target is before the source",
        "(uintptr_t)d < (uintptr_t)s",
        "false",
    ),
    (
        "memmove copies the first bytes singly, not the last",
        "d[n] = s[n];",
        "d[n % 4] = s[n % 4];",
    ),
    (
        "memset fills only half of each word",
        "pair << 16 | pair",
        "pair",
    ),
    (
        "memset ignores the end",
        "for (; i < n; i++) {\n        d[i] = byte;",
        "for (; false;) {\n        d[i] = byte;",
    ),
    (
        "memset uses more than the lowest byte",
        "uint8_t byte = (uint8_t)c;",
        "word byte = (word)c;",
    ),
];

/// Compiles the program with `source` for the functions, and returns whether it
/// succeeds, and what it prints.
fn run(name: &str, source: &str, options: &[&str]) -> (bool, String) {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let functions = directory.join(format!("{name}.c"));
    let program = directory.join(name);
    fs::write(&functions, source).unwrap();
    let mut clang = Command::new("clang");
    clang.args(["-std=gnu17", "-DVB_HOST", "-Wall", "-Wextra", "-Werror"]);
    // Without new names, Clang and the computer's C library use their own versions.
    for function in ["memcpy", "memmove", "memset", "memcmp"] {
        clang.arg(format!("-D{function}=our_{function}"));
    }
    // An unaligned word is undefined behavior, which works on this computer.
    clang.args(["-fsanitize=undefined", "-fsanitize-trap=all"]);
    clang.args(options).arg(&functions);
    clang.args(["memory_functions.c", "runtime.c"].map(|file| format!("{TESTS}/c/{file}")));
    let clang = clang.arg("-o").arg(&program).output().unwrap();
    assert!(
        clang.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&clang.stderr)
    );
    let run = Command::new(&program).output().unwrap();
    (run.status.success(), String::from_utf8(run.stdout).unwrap())
}

fn correct() -> String {
    fs::read_to_string(format!("{TESTS}/libc/memory.c")).unwrap()
}

#[test]
fn our_functions_are_correct() {
    let source = correct();
    let results =
        ["-O0", "-O1", "-O2", "-Os"].map(|level| run(&format!("memory{level}"), &source, &[level]));
    assert!(results[0].0, "{}", results[0].1);
    assert_eq!(results[0].1.len(), "01234567\n".len());
    assert!(
        results.iter().all(|result| *result == results[0]),
        "{results:?}"
    );
}

#[test]
fn wrong_functions_are_found() {
    let source = correct();
    for (number, (mistake, old, new)) in MISTAKES.into_iter().enumerate() {
        assert_eq!(source.matches(old).count(), 1, "{mistake}: {old}");
        let (succeeds, printed) = run(
            &format!("wrong-memory-{number}"),
            &source.replace(old, new),
            &["-O1"],
        );
        assert!(!succeeds, "not found: {mistake}: {printed}");
    }
}
