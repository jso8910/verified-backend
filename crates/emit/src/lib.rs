//! Writes the LLVM target for a [`TargetModel`], as `llvm/README.md` describes.
//!
//! Most of a target is fixed C++ in `templates`, which reads generated tables.
//! So the C++ can be reviewed once, and what changes with the ISA is data.
mod arrays;
mod clang;
mod codegen;
mod description;
mod forms;
mod idioms;
mod machine_code;
pub mod names;
pub mod operands;
mod processor;
mod relocations;
mod rules;
mod template;
pub mod trial;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use ::rules::{Rule, RuleSet};
use model::TargetModel;

use crate::{description::Described, rules::Combines, template::template};

pub use crate::rules::{
    Refusal, RulePseudo, RulePseudos, additions_change_nothing_else, check as check_rules, pseudos,
};

/// File contents by path, relative to the target's directory.
pub type Files = BTreeMap<String, String>;

/// Every file of the target. `machine_number` goes into its ELF files.
/// `llvm/README.md` explains which numbers are possible.
///
/// When `rule_set` is `None`, the target has empty rule tables and no
/// instruction selector. The generated code begins with `note`, which says what is not
/// proved about the rules, or that they are not from a run.
pub fn emit(
    model: &TargetModel,
    machine_number: u16,
    rule_set: Option<&RuleSet>,
    note: &str,
) -> Result<Files, String> {
    emit_with_named(model, machine_number, rule_set, &[], note)
}

/// Like [`emit`], but the compiler also has these `combine` rules, and applies them only if
/// the hidden option `-NAME-test-combines` names them. For tests, also with wrong rules.
pub fn emit_with_named(
    model: &TargetModel,
    machine_number: u16,
    rule_set: Option<&RuleSet>,
    named: &[Rule],
    note: &str,
) -> Result<Files, String> {
    let table = ("", "Rules.inc");
    let (mut files, rules, _) = emit_with(
        model,
        machine_number,
        (rule_set, named),
        note,
        table,
        &mut Described::default(),
    )?;
    files.insert(table.1.into(), rules);
    Ok(files)
}

/// Like [`emit`], but the table of the rules is not among the files. `Rules.cpp` gets it
/// from the file `table`, and has these further includes. The final compiler and the one for
/// trials both get their `combine` rules here.
fn emit_with(
    model: &TargetModel,
    machine_number: u16,
    (rule_set, named): (Option<&RuleSet>, &[Rule]),
    note: &str,
    table: (&str, &str),
    described: &mut Described,
) -> Result<(Files, String, RulePseudos), String> {
    names::check(model)?;
    let (rules, usual) = rule_set.cloned().map(RuleSet::split_combines).unzip();
    let (rule_set, usual) = (rules.as_ref(), usual.unwrap_or_default());
    let combines = Combines {
        usual: &usual,
        named,
    };
    let mut files = Files::new();
    forms::emit(model, &mut files)?;
    relocations::emit(model, &mut files)?;
    let pseudos = description::emit(model, rule_set, described, &mut files)?;
    let rules = rules::emit(model, rule_set, combines, &pseudos, note, table, &mut files)?;
    clang::emit(model, &mut files)?;
    codegen::emit(model, &mut files)?;
    idioms::emit(model, &mut files)?;
    machine_code::emit(model, machine_number, &mut files)?;
    processor::emit(model, &mut files)?;
    let directories = files
        .keys()
        .filter_map(|p| p.strip_suffix("/CMakeLists.txt"));
    let directories: Vec<_> = directories
        .map(|directory| format!("add_subdirectory({directory})"))
        .collect();
    template!("CMakeLists.txt").fill(
        &mut files,
        &[
            ("ID", &model.names.id),
            ("SUBDIRECTORIES", &directories.join("\n")),
        ],
    );
    Ok((files, rules, pseudos))
}

/// Makes `directory` contain exactly `files`. Unchanged files keep their time,
/// so that a build compiles only what changed.
///
/// This deletes files, so it never follows a link: `directory` must not be one, and those
/// inside it are removed like other files that do not belong there.
pub fn write(directory: &Path, files: &Files) -> io::Result<()> {
    if directory.is_symlink() {
        return Err(io::Error::other("this folder is a link"));
    }
    fs::create_dir_all(directory)?;
    for path in existing_files(directory)? {
        let relative = path.strip_prefix(directory).expect("inside the directory");
        if path.is_symlink() || !relative.to_str().is_some_and(|p| files.contains_key(p)) {
            fs::remove_file(path)?;
        }
    }
    for (path, contents) in files {
        let path = directory.join(path);
        if fs::read(&path).is_ok_and(|old| old == contents.as_bytes()) {
            continue;
        }
        fs::create_dir_all(path.parent().expect("has a file name"))?;
        fs::write(path, contents)?;
    }
    Ok(())
}

fn existing_files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = vec![];
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        match entry.file_type()?.is_dir() {
            true => files.extend(existing_files(&entry.path())?),
            false => files.push(entry.path()),
        }
    }
    Ok(files)
}
