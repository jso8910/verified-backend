//! Disassembles random words and encodes them again. The ISA's syntax table
//! gives the expected results. It was compared with other assemblers already.
use std::collections::HashSet;

use isa_spec::syntax::{AliasOperand, AsmInstruction, ResolvedAlias};
use isa_testing::random_words;
use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    relocations::write_code,
    tools::{Tools, decode, print, stored},
};

/// At least this many words for each form, and in all.
const WORDS_PER_FORM: usize = 20;
const WORDS: usize = 4000;

/// Random words of every form, and words that every alias can spell.
pub fn valid_words(model: &TargetModel) -> Vec<Vec<u8>> {
    let mut words = vec![];
    let count = WORDS_PER_FORM.max(WORDS / model.syntax.forms.len());
    let mut by_form = vec![vec![]; model.syntax.forms.len()];
    random_words(&model.syntax, count, |form, word| {
        by_form[form].push(word);
        words.push(stored(model, form, word));
    });
    let mut unused = HashSet::new();
    for alias in &model.syntax.aliases {
        let spelled: Vec<_> = by_form[alias.target]
            .iter()
            .filter_map(|word| spell(model, alias, *word))
            .collect();
        if spelled.is_empty() {
            unused.insert(&alias.alias.text);
        }
        words.extend(spelled);
    }
    assert!(unused.is_empty(), "no word tests these aliases: {unused:?}");
    words
}

/// Words of every form with one pair of operands made equal that must differ.
fn equal_words(model: &TargetModel) -> Vec<Vec<u8>> {
    let mut words = vec![];
    random_words(&model.syntax, WORDS_PER_FORM, |index, word| {
        let form = &model.syntax.forms[index];
        for pair in &form.distinct {
            let [a, b] = pair.map(|operand| &form.operands[operand]);
            let equal = word & !b.insert(u64::MAX) | b.insert(a.extract(word));
            assert!(form.equal_operands(equal).is_some());
            words.push(stored(model, index, equal));
        }
    });
    words
}

/// Changes operands of a word until the alias can spell it, if possible.
fn spell(model: &TargetModel, alias: &ResolvedAlias, word: u64) -> Option<Vec<u8>> {
    let form = &model.syntax.forms[alias.target];
    let mut operands = form.decode(word).unwrap();
    let mut named: Vec<(&str, i64)> = vec![];
    for (value, wanted) in operands.iter_mut().zip(&alias.alias.operands) {
        match wanted {
            AliasOperand::Value(wanted) => *value = *wanted,
            AliasOperand::Named(name) | AliasOperand::Several(name) => {
                match named.iter().find(|(known, _)| known == name) {
                    Some((_, first)) => *value = *first,
                    None => named.push((name, *value)),
                }
            }
        }
    }
    let word = form.encode(&operands).ok()?;
    let instruction = AsmInstruction {
        form: alias.target,
        operands,
    };
    let mut aliases = model.syntax.aliases_of(&instruction);
    let applies = aliases.any(|known| std::ptr::eq(known, alias));
    applies.then(|| stored(model, alias.target, word))
}

/// Bytes that are mostly no instruction: valid words with one wrong bit or
/// without their last byte, and random bytes.
fn damaged_words(valid: &[Vec<u8>], longest: usize) -> Vec<Vec<u8>> {
    let mut rng = StdRng::seed_from_u64(2);
    let mut words = vec![];
    for word in valid.iter().step_by(4) {
        let mut wrong = word.clone();
        let bit = rng.random_range(0..8 * wrong.len());
        wrong[bit / 8] ^= 1 << (bit % 8);
        wrong.extend((wrong.len()..longest).map(|_| rng.random::<u8>()));
        words.push(wrong);
    }
    words.extend(valid.iter().step_by(50).map(|w| w[..w.len() - 1].to_vec()));
    words.extend((0..WORDS / 4).map(|_| (0..longest).map(|_| rng.random()).collect()));
    words
}

fn hex(bytes: &[u8]) -> String {
    let bytes: Vec<_> = bytes.iter().map(|byte| format!("{byte:#04x}")).collect();
    bytes.join(",")
}

/// Disassembles an object whose code ends inside an instruction.
pub fn check_object(model: &TargetModel, machine_number: u16, tools: &Tools) {
    const COUNT: usize = 100;
    let words = valid_words(model);
    let words = words.iter().step_by(words.len() / COUNT);
    let mut text: Vec<u8> = words.take(COUNT).flatten().copied().collect();
    let end = text.len();
    text.push(0xff);
    let object = write_code(model, machine_number, tools, text);
    let run = tools.run("llvm-objdump", &["-d", "--disassemble-zeroes"], &[&object]);
    run.succeeded();
    let lines = run.output.lines().map(str::trim_start);
    let start = |line: &str| usize::from_str_radix(line.split_once(": ")?.0, 16).ok();
    let starts: Vec<_> = lines.filter_map(start).collect();
    assert_eq!(starts.len(), COUNT + 1, "{}", run.output);
    assert_eq!(starts[COUNT], end);
}

pub fn check(model: &TargetModel, tools: &Tools) {
    let sizes = model.instructions.iter().map(|i| usize::from(i.size));
    let mut inputs = valid_words(model);
    let valid = inputs.len();
    inputs.extend(damaged_words(&inputs, sizes.max().unwrap()));
    let equal = equal_words(model);
    let refuses = |word: &Vec<u8>| decode(model, word).is_none();
    assert!(equal.iter().all(refuses), "equal registers are accepted");
    println!("{} words with equal registers", equal.len());
    inputs.extend(equal);

    // The tool stops at the first bytes in brackets that are no instruction,
    // then goes on with the next line.
    let text: String = inputs.iter().map(|w| format!("[{}]\n", hex(w))).collect();
    let file = tools.write("words.txt", &text);
    for aliases in [true, false] {
        let (mut expected, mut refused) = (vec![], vec![]);
        for (index, input) in inputs.iter().enumerate() {
            let mut rest = &input[..];
            while !rest.is_empty() {
                let Some((instruction, size)) = decode(model, rest) else {
                    refused.push((index + 1, "invalid instruction encoding"));
                    break;
                };
                let mut known = model.syntax.aliases_of(&instruction);
                let alias = known.find(|alias| aliases && alias.alias.preferred);
                let form = &model.syntax.forms[instruction.form];
                let text = alias.map_or(&form.text, |alias| &alias.text);
                let text = print(model, text, &instruction);
                expected.push((text.trim_end().to_owned(), hex(&rest[..size])));
                rest = &rest[size..];
            }
        }
        let good = refused.iter().all(|(line, _)| *line > valid);
        assert!(good, "the reference refuses its own words");
        assert!(refused.len() > 100, "too few words are refused");

        let mut arguments = vec!["--disassemble", "--show-encoding"];
        if !aliases {
            arguments.extend(["-M", "no-aliases"]);
        }
        let run = tools.llvm_mc(&arguments, &file);
        let encoding = format!("{} encoding: [", model.syntax.syntax.comment);
        let printed = run.output.lines().map(|line| {
            let (text, bytes) = line.split_once(&encoding).expect(line);
            let bytes = bytes.strip_suffix(']').expect(line);
            (text.trim().to_owned(), bytes.to_owned())
        });
        let printed: Vec<_> = printed.collect();
        for (printed, expected) in printed.iter().zip(&expected) {
            assert_eq!(printed, expected);
        }
        assert_eq!(printed.len(), expected.len());
        let complaints: Vec<_> = run.complaints(&file);
        let complaints: Vec<_> = complaints
            .into_iter()
            .map(|(line, message)| (line, message.trim_start_matches("warning: ")))
            .collect();
        assert_eq!(complaints, refused);
        println!(
            "{} instructions printed and encoded, {} words refused{}",
            printed.len(),
            refused.len(),
            if aliases { "" } else { ", without aliases" }
        );
    }
}
