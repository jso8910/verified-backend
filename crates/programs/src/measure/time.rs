//! Which marks the cycles of a program belong to.
//!
//! A mark is a local symbol `$rule.NAME` at an instruction. The whole instruction belongs to
//! it, and nothing behind the instruction does. No compiler writes marks yet.
use std::collections::BTreeMap;

use object::{
    Object, ObjectSection, ObjectSegment, ObjectSymbol, SectionKind, SegmentFlags,
    read::elf::ElfFile32,
};
use sim::{Exit, Options, Program};

use super::{
    Failure, Measure,
    compare::List,
    list::{self, LEVELS, Rules, built},
};
use crate::in_parallel;

/// What the names of marks start with. The simulator does not show symbols with a `$`.
const PREFIX: &str = "$rule.";

/// The cycles of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Time {
    /// All of them: those of the marks and those without one.
    pub cycles: u64,
    /// For each name, the cycles of all instructions with this mark. It is 0 if none of them
    /// ran.
    pub marked: BTreeMap<String, u64>,
    /// The cycles of the instructions without a mark. Whoever shows shares must show these
    /// too, because otherwise the others look larger than they are.
    pub unmarked: u64,
}

/// One program of a [`List`]. It has no name, because these numbers must not get into a log
/// with one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timed {
    /// The index in [`List::groups`].
    pub group: Option<usize>,
    /// The error names the program and the level.
    pub time: Result<Time, Failure>,
}

impl Time {
    /// `file` is the linked file that `program` was loaded from, and `exit` is from a run of
    /// it with [`Options::records_executed`].
    ///
    /// Fails if two marks are at one address, or if a mark is where no instruction starts: not
    /// in code, at bytes that are no instruction, or inside an instruction that ran or that has
    /// a mark. **Not found:** a mark at data between instructions, or inside an instruction
    /// that never ran, if the bytes there look like an instruction. It gets no cycles, and
    /// takes none away from another mark.
    pub fn of(program: &Program, file: &[u8], exit: &Exit) -> Result<Self, String> {
        let executed = exit.executed.as_ref();
        let executed = executed.ok_or("the run did not record its instructions")?;
        let marks = marks(file)?;
        // Each instruction that is known to be one, with the name of its mark.
        let ran = executed.keys().map(|address| (*address, None));
        let mut instructions: BTreeMap<_, _> = ran.collect();
        instructions.extend(marks.iter().map(|(address, name)| (*address, Some(name))));
        let mut last_end = 0;
        for (&address, &name) in &instructions {
            let what = |address, name: Option<&String>| match name {
                Some(name) => format!("the mark {name} at {address:#x}"),
                None => format!("the instruction at {address:#x}"),
            };
            let this = || what(address, name);
            let size = program.instruction_size(address);
            let size = size.ok_or_else(|| format!("{}: no instruction starts there", this()))?;
            if u64::from(address) < last_end {
                let mut before = instructions.range(..address);
                let (&before, &other) = before.next_back().expect("it set the end");
                return Err(format!("{} is inside {}", this(), what(before, other)));
            }
            last_end = u64::from(address) + u64::from(size);
        }

        let names = marks.values().map(|name| (name.clone(), 0));
        let mut marked: BTreeMap<_, _> = names.collect();
        let mut unmarked = 0;
        for (address, cycles) in executed {
            let mark = marks.get(address);
            *mark.map_or(&mut unmarked, |name| marked.get_mut(name).unwrap()) += cycles;
        }
        Ok(Self {
            cycles: exit.cycles,
            marked,
            unmarked,
        })
    }
}

impl Measure<'_> {
    /// Runs all programs of the list at `-O2`, the level that decides about speed, and says
    /// which marks their cycles belong to. A program that fails does not stop the others. The
    /// result has the order of the list: the programs of the groups, and then the others.
    ///
    /// `marked` makes the same programs as `rules`, also the library functions, but with
    /// marks. They need two folders, as always. Only the marked files run. Nothing is stored,
    /// also not in the file of [`Self::with_file`].
    ///
    /// Fails if a mark is wrong or changes a program: that is a mistake of the compiler, and
    /// then no number is right. Fails as [`Self::measure`] does too.
    pub fn times(&self, list: &List, rules: &Rules, marked: &Rules) -> Result<Vec<Timed>, String> {
        let programs: Vec<_> = list.programs()?.into_iter().enumerate().collect();
        let timed = in_parallel(&programs, |&(index, (group, program))| {
            let time = self.time(program, index, rules, marked)?;
            Ok(Timed { group, time })
        });
        timed.into_iter().collect()
    }

    fn time(
        &self,
        program: &list::Program,
        index: usize,
        rules: &Rules,
        marked: &Rules,
    ) -> Result<Result<Time, Failure>, String> {
        let level = LEVELS[0];
        let file_of = |rules| built(program, index, level, rules).map(|(_, _, file)| file);
        let files = file_of(rules).and_then(|normal| Ok((normal, file_of(marked)?)));
        let (normal, file) = match files {
            Ok(files) => files,
            Err(failure) => return Ok(Err(failure.of(program, level))),
        };
        let wrong = |error| format!("{} at {level}: {error}", program.name);
        // Before the run, which could fail because of the difference.
        if Loaded::of(&normal).map_err(wrong)? != Loaded::of(&file).map_err(wrong)? {
            return Err(wrong("the marks change the program".to_owned()));
        }
        let options = Options {
            records_executed: true,
            ..program.options
        };
        match self.checked(&file, options, Some(&program.expected)) {
            Ok((loaded, exit)) => Time::of(&loaded, &file, &exit).map(Ok).map_err(wrong),
            Err(failure) => Ok(Err(failure.of(program, level))),
        }
    }
}

/// All of a linked file that can change what the program does, except the addresses of
/// `vb_output`, `vb_exit` and `vb_stack_top`: the linker script fixes them, or they follow from
/// the segments.
#[derive(PartialEq, Eq)]
struct Loaded {
    entry: u64,
    segments: Vec<Segment>,
}

#[derive(PartialEq, Eq)]
struct Segment {
    address: u64,
    /// In memory, where it can be longer than its content.
    size: u64,
    flags: SegmentFlags,
    content: Vec<u8>,
}

impl Loaded {
    fn of(file: &[u8]) -> Result<Self, String> {
        let elf = parsed(file)?;
        let segments = elf.segments().map(|segment| {
            Ok(Segment {
                address: segment.address(),
                size: segment.size(),
                flags: segment.flags(),
                content: segment.data().map_err(|error| error.to_string())?.to_vec(),
            })
        });
        Ok(Self {
            entry: elf.entry(),
            segments: segments.collect::<Result<_, String>>()?,
        })
    }
}

fn parsed(file: &[u8]) -> Result<ElfFile32<'_>, String> {
    ElfFile32::parse(file).map_err(|error| error.to_string())
}

/// The name of the mark at each address.
fn marks(file: &[u8]) -> Result<BTreeMap<u32, String>, String> {
    let elf = parsed(file)?;
    let mut marks = BTreeMap::new();
    for symbol in elf.symbols() {
        let name = symbol.name().map_err(|error| error.to_string())?;
        let Some(name) = name.strip_prefix(PREFIX) else {
            continue;
        };
        let address = symbol.address() as u32;
        let section = symbol.section_index();
        let section = section.and_then(|index| elf.section_by_index(index).ok());
        if section.is_none_or(|section| section.kind() != SectionKind::Text) {
            return Err(format!("the mark {name} at {address:#x} is not in code"));
        }
        if let Some(other) = marks.insert(address, name.to_owned()) {
            return Err(format!(
                "the marks {other} and {name} are both at {address:#x}"
            ));
        }
    }
    Ok(marks)
}
