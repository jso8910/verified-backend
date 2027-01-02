//! Which marks the cycles of a program belong to.
//!
//! A mark is a local symbol `$rule:NAME` at an instruction. The whole instruction belongs to
//! it, and nothing behind the instruction does. `NAME` is a [`Mark`]. The generated compiler
//! writes them with its option `-TRIPLE-test-rule-marks`.
//!
//! With the same option, a local symbol `$uses:RULE:COUNT` at the start of a function says in how
//! many places the compiler used this rule for the function. So each function that is linked
//! has its own. More symbols say which operations the instructions calculate: operations.rs reads
//! them.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use object::{
    Object, ObjectSection, ObjectSegment, ObjectSymbol, SectionKind, SegmentFlags,
    read::elf::ElfFile32,
};
use sim::{Exit, Options, Program};

use super::{
    Failure, Measure,
    compare::List,
    list::{self, LEVELS, Rules, built},
    mark::{Mark, PREFIX, with_root},
    operations::{Ran, operations},
};
use crate::in_parallel;

/// The cycles of one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Time {
    /// All of them: those of the marks and those without one.
    pub cycles: u64,
    /// For each mark, the cycles of all instructions that have exactly this one. It is 0 if
    /// none of them ran. So no cycle is here twice.
    pub marked: BTreeMap<Mark, u64>,
    /// The cycles of the instructions without a mark. Whoever shows shares must show these
    /// too, because otherwise the others look larger than they are.
    pub unmarked: u64,
    /// In how many places of the program the compiler used each rule, also where nothing ran. A
    /// rule without such a place is missing.
    pub uses: BTreeMap<String, u64>,
    /// The functions of which anything with a root ran, by the addresses where they start.
    pub functions: BTreeMap<u32, Arc<Ran>>,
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

/// The programs that [`Measure::times`] has finished, so that it can go on after a stop. Only
/// for one list and one set of rules: whoever has others needs a new value.
#[derive(Debug, Default)]
pub struct Finished(Mutex<BTreeMap<usize, Time>>);

impl Finished {
    fn with<T>(&self, action: impl FnOnce(&mut BTreeMap<usize, Time>) -> T) -> T {
        // Each change adds one complete program, so nothing is half done after a crash.
        action(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Time {
    /// The cycles of the instructions that each rule wrote. With those that have no mark, they
    /// are all cycles.
    pub fn rules(&self) -> BTreeMap<&str, u64> {
        self.sums(|mark| [&*mark.rule])
    }

    /// The cycles of the instructions that came from each rewrite. They overlap: the cycles are
    /// also those of a rule, and of each other rewrite that the instruction came from.
    pub fn rewrites(&self) -> BTreeMap<&str, u64> {
        self.sums(|mark| mark.rewrites.iter().map(String::as_str))
    }

    /// The cycles of the instructions with any purpose. Each counts once, and they are also those
    /// of a rule.
    pub fn with_purpose(&self) -> u64 {
        let marked = self.marked.iter();
        let marked = marked.filter(|(mark, _)| !mark.purposes.is_empty());
        marked.map(|(_, cycles)| cycles).sum()
    }

    fn sums<'a, N: IntoIterator<Item = &'a str>>(
        &'a self,
        names: impl Fn(&'a Mark) -> N,
    ) -> BTreeMap<&'a str, u64> {
        let mut sums = BTreeMap::new();
        for (mark, cycles) in &self.marked {
            for name in names(mark) {
                *sums.entry(name).or_default() += cycles;
            }
        }
        sums
    }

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
            let what = |address, name: Option<&Mark>| match name {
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
        let functions = operations(file)?.into_iter();
        let functions = functions.filter_map(|(start, function)| {
            let ran = function.ran(|address| executed.get(&address).copied().unwrap_or_default());
            Some((start, Arc::new(ran?)))
        });
        let functions = functions.collect();
        Ok(Self {
            cycles: exit.cycles,
            marked,
            unmarked,
            uses: uses(file)?,
            functions,
        })
    }
}

impl Measure<'_> {
    /// Runs all programs of the list at `-O2`, the level that decides about speed, and says
    /// which marks their cycles belong to. A program that fails does not stop the others. The
    /// result has the order of the list: the programs of the groups, and then the others.
    ///
    /// `marked` makes the same programs as `rules`, also the library functions, but with
    /// marks. They need two folders, as always. Only the marked files run. Nothing is stored in
    /// the file of [`Self::with_file`].
    ///
    /// The programs in `finished` are not compiled again. Each one that works is added, also if
    /// the others are stopped later. One that fails is not: real time could be the reason.
    ///
    /// None if `is_stopped` said so before the end. It is asked again and again, by several
    /// threads. What runs then still ends: one file of Clang or one program for each thread.
    ///
    /// Fails if a mark is wrong or changes a program: that is a mistake of the compiler, and
    /// then no number is right. Fails as [`Self::measure`] does too.
    pub fn times(
        &self,
        list: &List,
        rules: &Rules,
        marked: &Rules,
        finished: &Finished,
        is_stopped: impl Fn() -> bool + Sync,
    ) -> Result<Option<Vec<Timed>>, String> {
        let programs: Vec<_> = list.programs()?.into_iter().enumerate().collect();
        let timed = in_parallel(&programs, |&(index, (group, program))| {
            if let Some(time) = finished.with(|all| all.get(&index).cloned()) {
                let time = Ok(time);
                return Ok(Some(Timed { group, time }));
            }
            let time = self.time(program, index, [rules, marked], &is_stopped)?;
            if let Some(Ok(time)) = &time {
                finished.with(|all| all.insert(index, time.clone()));
            }
            Ok(time.map(|time| Timed { group, time }))
        });
        timed.into_iter().collect()
    }

    fn time(
        &self,
        program: &list::Program,
        index: usize,
        sets: [&Rules; 2],
        is_stopped: &impl Fn() -> bool,
    ) -> Result<Option<Result<Time, Failure>>, String> {
        let level = LEVELS[0];
        let mut files = vec![];
        for rules in sets {
            if is_stopped() {
                return Ok(None);
            }
            match built(program, index, level, rules) {
                Ok((_, _, file)) => files.push(file),
                Err(failure) => return Ok(Some(Err(failure.of(program, level)))),
            }
        }
        let [normal, file] = files.try_into().expect("there is one for each set");
        let wrong = |error| format!("{} at {level}: {error}", program.name);
        // Before the run, which could fail because of the difference.
        if !loads_the_same(&normal, &file).map_err(wrong)? {
            return Err(wrong("the marks change the program".to_owned()));
        }
        if is_stopped() {
            return Ok(None);
        }
        let options = Options {
            records_executed: true,
            ..program.options
        };
        match self.checked(&file, options, Some(&program.expected)) {
            Ok((loaded, exit)) => {
                let time = Time::of(&loaded, &file, &exit).map_err(wrong)?;
                Ok(Some(Ok(time)))
            }
            Err(failure) => Ok(Some(Err(failure.of(program, level)))),
        }
    }
}

/// Whether two linked files are the same program, apart from what nobody loads, such as
/// symbols.
pub fn loads_the_same(one: &[u8], other: &[u8]) -> Result<bool, String> {
    Ok(Loaded::of(one)? == Loaded::of(other)?)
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

/// The mark at each address of a linked program.
pub fn marks(file: &[u8]) -> Result<BTreeMap<u32, Mark>, String> {
    let marks = placed(file)?.into_iter();
    Ok(marks.map(|(address, (mark, _))| (address, mark)).collect())
}

/// The same, each with the number of its root if it has one.
pub(super) fn placed(file: &[u8]) -> Result<BTreeMap<u32, (Mark, Option<u32>)>, String> {
    let mut marks = BTreeMap::new();
    for (address, name) in in_code(file, PREFIX)? {
        if let Some((other, _)) = marks.insert(address, with_root(&name)?) {
            return Err(format!(
                "the marks {other} and {name} are both at {address:#x}"
            ));
        }
    }
    Ok(marks)
}

/// What the names of the symbols with the number of uses start with.
const PREFIX_OF_USES: &str = "$uses:";

/// In how many places of a linked program the compiler used each rule. A function that the
/// linker removed does not count.
pub fn uses(file: &[u8]) -> Result<BTreeMap<String, u64>, String> {
    let mut uses = BTreeMap::new();
    for (_, text) in in_code(file, PREFIX_OF_USES)? {
        let parts = text.split_once(':');
        let parts = parts.and_then(|(rule, count)| Some((rule, count.parse::<u32>().ok()?)));
        // The compiler writes a number in only one way, and no rule without a use.
        let parts = parts.filter(|(rule, count)| {
            !rule.is_empty() && *count > 0 && format!("{rule}:{count}") == text
        });
        let (rule, count) = parts.ok_or_else(|| format!("the number of uses {text:?} is wrong"))?;
        *uses.entry(rule.to_owned()).or_default() += u64::from(count);
    }
    Ok(uses)
}

/// The symbols whose names start with this, each with its address and the rest of its name. They
/// must be in code.
pub(super) fn in_code(file: &[u8], prefix: &str) -> Result<Vec<(u32, String)>, String> {
    let elf = parsed(file)?;
    let mut found = vec![];
    for symbol in elf.symbols() {
        let name = symbol.name().map_err(|error| error.to_string())?;
        let Some(name) = name.strip_prefix(prefix) else {
            continue;
        };
        let address = symbol.address() as u32;
        let section = symbol.section_index();
        let section = section.and_then(|index| elf.section_by_index(index).ok());
        if section.is_none_or(|section| section.kind() != SectionKind::Text) {
            return Err(format!("the mark {name} at {address:#x} is not in code"));
        }
        found.push((address, name.to_owned()));
    }
    Ok(found)
}
