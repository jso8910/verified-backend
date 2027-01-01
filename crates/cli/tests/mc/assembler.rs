//! Assembles instructions and data, with numbers and with symbols that the
//! assembler or the linker resolves.
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};

use isa_abi::elf::{AddendStorage, Bits, ByteOrder, Formula, Patch, Relocation};
use isa_spec::syntax::{AsmInstruction, OperandKind, Token};
use isa_testing::random_words;
use model::{
    TargetModel,
    processor::{Numbers, Processor, Range},
};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    forms::valid_words,
    relocations::{TEXT, apply, values},
    tools::{ElfFile, Run, Tools, decode, nop, print, stored},
};

pub fn check(isa: &str, model: &TargetModel, tools: &Tools) {
    check_cases(isa, tools);
    check_limits(isa, model, tools);
    check_numbers(model, tools);
    check_symbols(model, tools);
    check_padding(model, tools);
    check_directives(model, tools);
}

/// The two parts of each line of a file in `tests/asm`, whose README describes them.
fn cases(isa: &str, kind: &str) -> Vec<(String, String)> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/asm");
    let path = directory.join(format!("{isa}.{kind}"));
    let text = if path.exists() {
        fs::read_to_string(path).unwrap()
    } else {
        String::new()
    };
    let cases = text
        .lines()
        .map(|line| line.split_once(" => ").expect("has =>"));
    cases
        .map(|(left, right)| (left.into(), right.into()))
        .collect()
}

/// What the backend tells LLVM about numbers in instructions, just inside and just outside
/// of every limit.
fn check_limits(isa: &str, model: &TargetModel, tools: &Tools) {
    let processor = Processor::derive(model).unwrap();
    let shifts = |bits: u32| {
        let shifts = (0..32).filter(|shift| bits >> shift & 1 == 1);
        Numbers(
            shifts
                .map(|n| Range {
                    first: n,
                    last: n,
                    step: 1,
                })
                .collect(),
        )
    };
    let mut answers = vec![
        ("add".to_owned(), processor.added),
        ("compare".to_owned(), processor.compared),
    ];
    for (name, sizes) in [("load", processor.loads), ("store", processor.stores)] {
        for (bytes, addresses) in [1, 2, 4].into_iter().zip(sizes) {
            // A second register without a shift needs no number.
            if addresses.shifts > 1 {
                answers.push((format!("{name}{bytes}.shift"), shifts(addresses.shifts)));
            }
            answers.push((format!("{name}{bytes}"), addresses.offsets));
        }
    }
    let mut statements = cases(isa, "limits");
    let mut count = 0;
    for (question, numbers) in answers {
        let own = statements.extract_if(.., |(name, _)| *name == question);
        let own: Vec<_> = own.map(|(_, statement)| statement).collect();
        assert_eq!(own.is_empty(), numbers.0.is_empty(), "{isa}: {question}");
        let near = numbers.0.iter().flat_map(|range| {
            let step = i64::from(range.step);
            let ends = [i64::from(range.first), i64::from(range.last)];
            ends.into_iter()
                .flat_map(move |end| [-step, -1, 0, 1, step].map(|distance| end + distance))
        });
        let near: BTreeSet<_> = near.filter_map(|value| i32::try_from(value).ok()).collect();
        // Without a shift, the assembler wants no number.
        let is_shift = question.ends_with(".shift");
        let near = near.into_iter().filter(|value| !is_shift || *value != 0);
        let near: Vec<_> = near.collect();
        // An operand can be signed or not, so a number is written in both ways.
        let texts = |value: i32| {
            own.iter().flat_map(move |statement| {
                let opposite = i64::from(value.wrapping_neg());
                [
                    (i64::from(value), opposite),
                    (
                        i64::from(value as u32),
                        i64::from(value.wrapping_neg() as u32),
                    ),
                ]
                .map(|(value, opposite)| {
                    let statement = statement.replace("{}", &value.to_string());
                    statement.replace("{-}", &opposite.to_string())
                })
            })
        };
        let text: Vec<_> = near.iter().flat_map(|value| texts(*value)).collect();
        let name = format!("limits-{question}");
        let run = assemble(tools, &name, &(text.join("\n") + "\n"));
        let source = tools.path(&format!("{name}.s"));
        let refused: BTreeSet<_> = run
            .complaints(&source)
            .iter()
            .map(|(line, _)| *line)
            .collect();
        let each = 2 * own.len();
        for (index, value) in near.iter().enumerate() {
            let mut lines = (1..=each).map(|line| index * each + line);
            let is_accepted = lines.any(|line| !refused.contains(&line));
            assert_eq!(
                is_accepted,
                numbers.contains(*value),
                "{isa}: {question} {value}"
            );
        }
        count += near.len();
    }
    assert!(statements.is_empty(), "{isa}: not asked: {statements:?}");
    println!("{count} numbers near the limits of instructions");
}

/// The statements that are equal, and those that are errors.
fn check_cases(isa: &str, tools: &Tools) {
    let assemble_all = |name: &str, statements: Vec<String>| {
        let run = assemble(tools, name, &(statements.join("\n") + "\n"));
        (
            run,
            tools.path(&format!("{name}.s")),
            tools.path(&format!("{name}.o")),
        )
    };

    let (left, right): (Vec<_>, Vec<_>) = cases(isa, "same").into_iter().unzip();
    let count = left.len();
    let (run, _, left) = assemble_all("same-left", left);
    run.succeeded();
    let (run, _, right) = assemble_all("same-right", right);
    run.succeeded();
    assert_same(&left, &ElfFile::read(&right).unwrap().text);

    let (statements, messages): (Vec<_>, Vec<_>) = cases(isa, "refused").into_iter().unzip();
    let (run, source, _) = assemble_all("refused-cases", statements);
    let messages = messages.iter().map(|message| format!("error: {message}"));
    let messages: Vec<_> = messages.collect();
    let expected: Vec<_> = (1..).zip(messages.iter().map(String::as_str)).collect();
    assert_eq!(run.complaints(&source), expected);
    println!("{count} equal statements, {} refused", expected.len());
}

/// Every instruction that the printer can write assembles to the same bytes.
fn check_numbers(model: &TargetModel, tools: &Tools) {
    let (mut text, mut expected) = (String::new(), vec![]);
    for word in valid_words(model) {
        let (instruction, size) = decode(model, &word).unwrap();
        let form = &model.syntax.forms[instruction.form];
        let aliases = model.syntax.aliases_of(&instruction);
        let spellings = std::iter::once(&form.text).chain(aliases.map(|alias| &alias.text));
        for spelling in spellings {
            writeln!(text, "{}", print(model, spelling, &instruction)).unwrap();
            expected.extend(&word[..size]);
        }
    }
    let object = tools.path("numbers.o");
    assemble(tools, "numbers", &text).succeeded();
    let result = ElfFile::read(&object).unwrap();
    assert_eq!(result.flags, model.abi.elf.flags);
    assert_eq!(result.relocations, 0);
    assert_same(&object, &expected);
    println!("{} lines assembled", text.lines().count());
}

/// Compares `.text` of an ELF file.
fn assert_same(file: &Path, expected: &[u8]) {
    let actual = ElfFile::read(file).unwrap().text;
    let around = |offset: usize| offset.saturating_sub(4)..(offset + 8).min(actual.len());
    let different = actual.iter().zip(expected).position(|(a, b)| a != b);
    if let Some(offset) = different {
        let (actual, expected) = (&actual[around(offset)], &expected[around(offset)]);
        panic!(
            "{} at {offset:#x}: {actual:x?}, not {expected:x?}",
            file.display()
        );
    }
    assert_eq!(actual.len(), expected.len(), "{}", file.display());
}

/// Assembles `name`.s to `name`.o.
fn assemble(tools: &Tools, name: &str, text: &str) -> Run {
    let source = tools.write(&format!("{name}.s"), text);
    let object = tools.path(&format!("{name}.o"));
    let arguments = ["--filetype=obj", "-o", object.to_str().unwrap()];
    tools.llvm_mc(&arguments, &source)
}

/// Where the value of a symbol comes from.
#[derive(Clone, Copy, PartialEq)]
enum Definition {
    /// Another file.
    Elsewhere,
    /// This file gives its address.
    Absolute,
    /// This file gives its distance from the place that uses it.
    Label,
    /// As `Label`, and the text subtracts the place that uses it.
    Difference,
}

const DEFINITIONS: [Definition; 4] = [
    Definition::Elsewhere,
    Definition::Absolute,
    Definition::Label,
    Definition::Difference,
];

/// A piece of code or data with one symbol.
struct Use<'m> {
    /// The text around the symbol.
    before: String,
    after: String,
    /// The bytes before relocation.
    bytes: Vec<u8>,
    relocation: &'m Relocation,
    /// The part of the distance that is always added.
    offset: i64,
}

impl<'m> Use<'m> {
    fn data(relocation: &'m Relocation) -> Option<Self> {
        let size = relocation.size();
        let directive = match size {
            1 => ".byte",
            2 => ".2byte",
            4 => ".4byte",
            _ => return None,
        };
        let bits = Bits::new(0, 0, 8 * size as u8);
        let is_plain = relocation.byte_order == ByteOrder::Data
            && relocation.patches == [Patch::new(0, size as u8, vec![bits])];
        is_plain.then(|| Self {
            before: format!("{directive} "),
            after: match relocation.formula {
                Formula::PcRelative => " - .".into(),
                _ => String::new(),
            },
            bytes: vec![0; size],
            relocation,
            offset: 0,
        })
    }

    /// The instruction with a symbol in place of one operand.
    fn instruction(
        model: &'m TargetModel,
        instruction: &AsmInstruction,
        bytes: &[u8],
        operand: usize,
        relocation: &'m Relocation,
    ) -> Self {
        const SYMBOL: &str = "SYMBOL";
        let form = &model.syntax.forms[instruction.form];
        let name = match &relocation.operator {
            Some(operator) => format!("{operator}({SYMBOL})"),
            None => SYMBOL.into(),
        };
        let mut text = form.text.clone();
        for token in &mut text {
            if *token == Token::Operand(operand) {
                *token = Token::Literal(name.clone());
            }
        }
        let text = print(model, &text, instruction);
        let (before, after) = text.split_once(SYMBOL).unwrap();
        let offset = match form.operands[operand].operand.kind {
            OperandKind::PcRelative { offset } => offset.into(),
            _ => 0,
        };
        Self {
            before: before.into(),
            after: after.into(),
            bytes: bytes.into(),
            relocation,
            offset,
        }
    }

    /// The bytes with the relocated value, if it fits.
    fn result(&self, model: &TargetModel, value: u32) -> Option<Vec<u8>> {
        let mut bytes = self.bytes.clone();
        // A patch may reach beyond a part of a longer sequence.
        (self.relocation.size() <= bytes.len()).then_some(())?;
        apply(model, self.relocation, value, &mut bytes).ok()?;
        Some(bytes)
    }
}

/// Whether assembly means this form when it has `relocation` at an operand.
/// Lanai has two forms of `add %r1, hi(x), %r2`: one adds the high half of `x`
/// as it is, and one shifts it back to its place. The text means the second,
/// whose operand leaves out the same low bits as the relocation.
fn is_meant(model: &TargetModel, form: usize, operand: usize, relocation: &Relocation) -> bool {
    let forms = &model.syntax.forms;
    let low_zeros = |form: usize| forms[form].operands[operand].operand.low_zeros;
    let mut same_text = (0..forms.len()).filter(|other| forms[*other].text == forms[form].text);
    !same_text.any(|other| {
        low_zeros(other) > low_zeros(form) && low_zeros(other) <= lowest_bit(relocation)
    })
}

/// The lowest bit of the value that the relocation stores.
fn lowest_bit(relocation: &Relocation) -> u8 {
    let bits = relocation.patches.iter().flat_map(|patch| &patch.bits);
    bits.map(|bits| bits.value_low).min().unwrap_or(0)
}

/// Whether the relocation leaves out low bits that another one must add.
fn is_high_part(relocation: &Relocation) -> bool {
    1u64 << lowest_bit(relocation) > relocation.alignment.into()
}

/// One use of every operand with every relocation that assembly can ask for.
fn uses<'m>(model: &'m TargetModel) -> Vec<Use<'m>> {
    let relocations = &model.abi.elf.relocations;
    let data = relocations.iter().filter_map(Use::data);
    let mut uses: Vec<_> = data.collect();
    random_words(&model.syntax, 1, |form, word| {
        let bytes = stored(model, form, word);
        let (instruction, _) = decode(model, &bytes).unwrap();
        for (operand, facts) in model.instructions[form].operands.iter().enumerate() {
            let mut operators = vec![];
            for &index in &facts.relocations {
                let relocation = &relocations[index];
                // Assembly gets the first one with an operator.
                if operators.contains(&&relocation.operator) {
                    continue;
                }
                operators.push(&relocation.operator);
                if is_meant(model, form, operand, relocation) {
                    uses.push(Use::instruction(
                        model,
                        &instruction,
                        &bytes,
                        operand,
                        relocation,
                    ));
                }
            }
        }
    });
    uses
}

/// Source text and the bytes that it should give.
#[derive(Default)]
struct Source {
    text: String,
    /// Definitions of the symbols from `Definition::Elsewhere`.
    others: String,
    expected: Vec<u8>,
    /// The number of the line with each use.
    lines: Vec<usize>,
}

impl Source {
    /// Adds a use whose symbol, plus `addend`, gives `value`.
    fn push(&mut self, used: &Use, definition: Definition, addend: u32, value: u32) {
        let symbol = format!("symbol{}", self.lines.len());
        let is_relative = used.relocation.formula == Formula::PcRelative;
        let distance = i64::from(value.cast_signed()) + used.offset - i64::from(addend);
        let place = i64::from(TEXT) + self.expected.len() as i64;
        let address = distance + if is_relative { place } else { 0 };
        match definition {
            Definition::Elsewhere => {
                writeln!(self.others, ".globl {symbol}\n{symbol} = {address}").unwrap();
            }
            Definition::Absolute => {}
            Definition::Label | Definition::Difference => {
                writeln!(self.text, "{symbol} = . + {distance}").unwrap();
            }
        }
        let place = if definition == Definition::Difference {
            " - ."
        } else {
            ""
        };
        self.push_line(used, &format!("{symbol}+{addend}{place}"));
        if definition == Definition::Absolute {
            // Before its use, this would be a number and not an address.
            writeln!(self.text, "{symbol} = {address}").unwrap();
        }
    }

    fn push_line(&mut self, used: &Use, symbol: &str) {
        writeln!(self.text, "{}{symbol}{}", used.before, used.after).unwrap();
        self.lines.push(self.text.lines().count());
    }
}

/// Random addends that the object file can hold.
fn addend(model: &TargetModel, relocation: &Relocation, rng: &mut StdRng) -> u32 {
    if model.abi.elf.addends == AddendStorage::InPlace && is_high_part(relocation) {
        return 0;
    }
    8 * rng.random_range(0..8)
}

fn check_symbols(model: &TargetModel, tools: &Tools) {
    let mut rng = StdRng::seed_from_u64(5);
    let (low, other): (Vec<_>, Vec<_>) = uses(model)
        .into_iter()
        .partition(|used| used.relocation.formula == Formula::SameAsHighPart);
    let mut good = Source::default();
    // LLVM checks data without relocations before instructions.
    let (mut bad, mut bad_data) = (Source::default(), Source::default());
    let mut relocations = 0;
    let in_place = model.abi.elf.addends == AddendStorage::InPlace;
    for used in &other {
        let is_relative = used.relocation.formula == Formula::PcRelative;
        // The linker needs the high part to find the value of a low part.
        let is_paired = !low.is_empty() && is_high_part(used.relocation);
        for definition in DEFINITIONS {
            // The assembler knows a distance only within a section.
            let is_resolved = match definition {
                Definition::Elsewhere => false,
                // The object would hold the address as the addend, which the
                // relocated bits may be too narrow for.
                Definition::Absolute if is_relative && in_place => continue,
                Definition::Absolute => !is_relative,
                Definition::Label if !is_relative => continue,
                Definition::Label => !is_paired,
                Definition::Difference if is_relative => continue,
                Definition::Difference => true,
            };
            let mut has_good = false;
            for value in values(used.relocation, &mut rng) {
                let addend = addend(model, used.relocation, &mut rng);
                let Some(bytes) = used.result(model, value) else {
                    if is_resolved {
                        let is_data =
                            used.before.starts_with('.') && definition == Definition::Absolute;
                        let bad = if is_data { &mut bad_data } else { &mut bad };
                        bad.push(used, definition, addend, value);
                    }
                    continue;
                };
                // A few are enough, since there are many uses.
                if has_good && !rng.random_ratio(1, 8) {
                    continue;
                }
                has_good = true;
                let high = good.expected.len();
                good.push(used, definition, addend, value);
                good.expected.extend(bytes);
                if is_resolved {
                    continue;
                }
                relocations += 1;
                for low in &low {
                    let Some(bytes) = low.result(model, value) else {
                        continue;
                    };
                    let label = format!("high{}", good.expected.len());
                    let back = good.expected.len() - high;
                    writeln!(good.text, "{label} = . - {back}").unwrap();
                    good.push_line(low, &label);
                    good.expected.extend(bytes);
                    relocations += 1;
                }
            }
            assert!(has_good, "no value of {} fits", used.relocation.name);
        }
    }
    writeln!(bad.text, "number = 0").unwrap();
    for used in &other {
        let relocation = used.relocation;
        if relocation.formula == Formula::Absolute {
            let has_distance = other.iter().any(|other| {
                let relocation = other.relocation;
                let is_distance = relocation.formula == Formula::PcRelative;
                is_distance && other.before == used.before
            });
            if !has_distance {
                bad.push_line(used, "elsewhere - .");
            }
        }
    }
    for low in &low {
        bad.push_line(low, "elsewhere+4");
        bad.push_line(low, "number");
    }

    // Printing the parsed instructions must not change them.
    let source = tools.write("unprinted.s", &good.text);
    let printed = tools.llvm_mc(&["--filetype=asm"], &source);
    printed.succeeded();
    assemble(tools, "symbols", &printed.output).succeeded();
    assemble(tools, "others", &good.others).succeeded();
    let (object, others) = (tools.path("symbols.o"), tools.path("others.o"));
    assert_eq!(ElfFile::read(&object).unwrap().relocations, relocations);
    let linked = tools.path("symbols.linked");
    tools
        .link(TEXT, &[], &[&object, &others], &linked)
        .succeeded();
    // The other file's empty `.text` has an alignment.
    good.expected
        .resize(good.expected.len().next_multiple_of(4), 0);
    assert_same(&linked, &good.expected);

    for (name, bad) in [("refused-words", &bad), ("refused-data", &bad_data)] {
        let run = assemble(tools, name, &bad.text);
        let complaints = run.complaints(&tools.path(&format!("{name}.s")));
        let lines: Vec<_> = complaints.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, bad.lines, "{}", run.errors);
        assert_eq!(run.success, bad.lines.is_empty());
    }
    println!(
        "{} symbols resolved, {} refused",
        good.lines.len(),
        bad.lines.len() + bad_data.lines.len()
    );
}

/// Alignment inside code adds instructions that do nothing.
fn check_padding(model: &TargetModel, tools: &Tools) {
    let instruction = nop(model);
    let form = &model.syntax.forms[instruction.form];
    let bytes = stored(
        model,
        instruction.form,
        form.encode(&instruction.operands).unwrap(),
    );
    let nop = print(model, &form.text, &instruction);

    let text = format!("{nop}\n.p2align 4\n{nop}\n.byte 1\n.p2align 4\n{nop}\n");
    let mut expected = bytes.repeat(16 / bytes.len() + 1);
    // Zeros end the word that the data started.
    expected.push(1);
    expected.resize(expected.len().next_multiple_of(bytes.len()), 0);
    while expected.len() < 48 {
        expected.extend(&bytes);
    }
    expected.truncate(32);
    expected.extend(&bytes);
    assemble(tools, "padding", &text).succeeded();
    assert_eq!(
        ElfFile::read(&tools.path("padding.o")).unwrap().text,
        expected
    );
}

/// Directives that would make LLVM write wrong bytes are errors.
fn check_directives(model: &TargetModel, tools: &Tools) {
    let elf = &model.abi.elf;
    let mut cases = vec![(".cfi_startproc\n.cfi_endproc\n".into(), 1)];
    let mut data = elf.relocations.iter().filter_map(Use::data);
    let word = data.find(|used| used.bytes.len() == 4);
    if let Some(word) = word
        && elf.addends == AddendStorage::InPlace
    {
        // The place is in the gap, so it cannot hold the addend.
        let name = &word.relocation.name;
        let text =
            format!("start: .4byte 0\n.p2align 12\n.4byte 1\n.reloc start+16, {name}, start+4\n");
        cases.push((text, 4));
    }
    for (text, line) in cases {
        let run = assemble(tools, "directives", &text);
        let complaints = run.complaints(&tools.path("directives.s"));
        let lines: Vec<_> = complaints.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [line], "{}", run.errors);
        assert!(!run.success);
    }
}
