//! Compares the places in the C++ templates that insert machine instructions with
//! the list in docs/prover.md. The proof of a rule says nothing about what a
//! template puts next to it, so every such place needs a reason there.
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const TEMPLATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/templates");
const DOCUMENT: &str = include_str!("../../../docs/prover.md");

/// The names of LLVM's functions, and our own, that insert, copy, move or change
/// an instruction. `RuleSelector` inserts the instructions of a rule. All functions of
/// LLVM's `MachineIRBuilder` count too, see [`is_builder`].
const INSERTING: &[&str] = &[
    "BuildMI",
    "BuildCFI",
    "RuleSelector",
    "CreateMachineInstr",
    "CloneMachineInstr",
    "CloneMachineInstrBundle",
    "insertInstr",
    "splice",
    "insertAfter",
    "insertAfterBundle",
    "moveBefore",
    "moveAfter",
    "setDesc",
    "copyPhysReg",
    "storeRegToStackSlot",
    "loadRegFromStackSlot",
    "insertBranch",
    "insertUnconditionalBranch",
    "insertIndirectBranch",
    "insertNoop",
    "insertNoops",
    "bundleWithPred",
    "bundleWithSucc",
    "finalizeBundle",
    "emitWord",
    "EmitToStreamer",
];

/// The same, but sets and lists have functions with these names too. So they only
/// count for a variable that is called `MBB` or ends with `Block`.
const INSERTING_IN_BLOCKS: &[&str] = &["insert", "push_back", "push_front"];

/// Whether this is the name of a function that builds an operation, such as `buildAnd`.
fn is_builder(name: &str) -> bool {
    let rest = name.strip_prefix("build");
    rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
}

fn files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else if path.extension().is_some_and(|e| e == "cpp" || e == "h") {
            found.push(path);
        }
    }
}

fn words(code: &str) -> impl Iterator<Item = (usize, &str)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '@';
    let mut start = 0;
    code.split(move |c| !is_word(c)).map(move |word| {
        let place = start;
        start += word.len() + 1;
        (place, word)
    })
}

/// The names of the functions in `code` that insert instructions. Templates have
/// LLVM's format, so the functions are where lines have no indentation, or two
/// spaces inside a class.
fn inserting(code: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut depth = 0;
    let mut name = String::new();
    for line in code.lines() {
        let line = line.split("//").next().unwrap().trim_end();
        let indent = line.len() - line.trim_start().len();
        let text = line.trim_start();
        let starts = !text.is_empty() && !text.starts_with(['#', '}', ')', ':']);
        if starts && indent == 0 && !line.ends_with(':') {
            let is_class = ["class ", "struct "]
                .iter()
                .any(|word| line.starts_with(word));
            depth = if is_class { 2 } else { 0 };
        }
        let is_start = starts && indent == depth && !line.ends_with(':');
        if is_start && let Some((before, _)) = line.split_once('(') {
            name = words(before).last().map_or("", |(_, word)| word).to_owned();
        }
        // The rest of a line that starts a function can already have its body.
        let body = match is_start {
            true => line.split_once('{').map_or("", |(_, body)| body),
            false => line,
        };
        for (place, word) in words(body) {
            let after = &body[place + word.len()..];
            let is_call = match word {
                // A variable of this type, or a value. Others only name the type.
                "RuleSelector" => {
                    after.starts_with('(') || (after.starts_with(' ') && after.contains('('))
                }
                _ => after.starts_with('('),
            };
            let object = body[..place].trim_end_matches(['.', '-', '>']);
            let is_block = object.ends_with("MBB") || object.ends_with("Block");
            let inserts = INSERTING.contains(&word)
                || is_builder(word)
                || (is_block && INSERTING_IN_BLOCKS.contains(&word));
            if is_call && inserts {
                found.insert(name.clone());
            }
        }
    }
    found
}

#[test]
fn every_insertion_is_documented() {
    let mut paths = vec![];
    files(Path::new(TEMPLATES), &mut paths);
    let mut used = BTreeSet::new();
    for path in paths {
        let code = fs::read_to_string(&path).unwrap();
        // The others only have the instructions of the assembler.
        if !code.contains("llvm/CodeGen/") {
            continue;
        }
        let file = path.strip_prefix(TEMPLATES).unwrap().display().to_string();
        used.extend(
            inserting(&code)
                .iter()
                .map(|name| format!("{file}: {name}")),
        );
    }

    // The entries are `File.cpp: function` in the tables of that section.
    let (_, section) = DOCUMENT
        .split_once("### What the compiler relies on besides the proofs")
        .expect("docs/prover.md has the section");
    let section = section.split("\n### ").next().unwrap();
    let rows = section.lines().filter(|line| line.starts_with('|'));
    let listed: BTreeSet<_> = rows
        .flat_map(|row| row.split('`').skip(1).step_by(2))
        .filter(|entry| entry.contains(".cpp: ") || entry.contains(".h: "))
        .map(str::to_owned)
        .collect();
    let new: Vec<_> = used.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&used).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "the list in docs/prover.md is not current\nnot on it: {new:#?}\nnot in the templates: {gone:#?}"
    );
}

#[test]
fn insertions_are_found() {
    let code = "\
bool first(int A,
           int B) {
  BuildMI(A);
}
void second() { return; }
// BuildMI(comment)
void third(RuleSelector &Selector) {
  RuleSelector::covers(A);
}
class Pass : public Other {
public:
  bool fourth() {
    if (true)
      MBB.splice(A);
  }
  bool fifth() { RuleSelector Selector(A); }
  void sixth() { Names.insert(A); }
};
void seventh() {
  MBB.insert(A);
  RuleSelector(A).select();
}
";
    let expected = ["fifth", "first", "fourth", "seventh"].map(String::from);
    assert_eq!(inserting(code), BTreeSet::from(expected));
}
