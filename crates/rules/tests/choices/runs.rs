//! Runs a rule for `toytiny` with every choice of registers, and all inputs.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use isa_spec::{
    evaluator::{PcConvention, PreparedInstruction, ReadState, State},
    isa_specification::{ArchitecturalRegister, DecodeIndex},
    machine::word_to_bits,
    semantic_matching::{BitWord, MachineState},
};
use model::TargetModel;
use rules::{
    Node, Operand, Place, RESULT, Rule,
    choices::{Assignment, Chosen, Compiler, Pick},
    registers::{Registers, never_changing},
};

/// Goes through all possibilities, one after the other.
#[derive(Default)]
pub struct Every {
    /// What was picked, and from how many.
    picks: Vec<(usize, usize)>,
    next: usize,
}

impl Pick for Every {
    fn pick(&mut self, _: usize, all: usize) -> usize {
        if self.next == self.picks.len() {
            self.picks.push((0, all));
        }
        let (picked, before) = self.picks[self.next];
        assert_eq!(before, all, "the same picks must lead to the same question");
        self.next += 1;
        picked
    }

    fn may_share(&mut self) -> bool {
        true
    }
}

impl Every {
    /// Calls `work` once for each possibility, until it returns something.
    pub fn first<R>(mut work: impl FnMut(&mut Self) -> Option<R>) -> Option<R> {
        let mut every = Self::default();
        loop {
            every.next = 0;
            if let Some(found) = work(&mut every) {
                return Some(found);
            }
            every.picks.truncate(every.next);
            loop {
                let (picked, all) = every.picks.last_mut()?;
                *picked += 1;
                if *picked < *all {
                    break;
                }
                every.picks.pop();
            }
        }
    }
}

/// The values of all places, in the order in which they got them.
type Values = Vec<(Place, u32)>;

fn value(values: &Values, place: &Place) -> u32 {
    let mut values = values.iter();
    let found = values.find(|(known, _)| known == place);
    // Nothing names the stack pointer. Its value is none of the four numbers.
    found.map_or(0x1000, |(_, value)| *value)
}

fn put(values: &mut Values, place: Place, new: u32) {
    values.retain(|(known, _)| *known != place);
    values.push((place, new));
}

/// What `r0` to `r3`, `sp` and `lr` hold, by their numbers. The others have 0, also the
/// flag, which no instruction reads.
type Held = [u32; 8];

/// One number for all of these, which are below 8.
fn packed(numbers: impl IntoIterator<Item = u32>) -> usize {
    numbers.into_iter().fold(0, |all, number| {
        assert!(
            number < 8,
            "a register number has three bits, and a value two"
        );
        all << 3 | number as usize
    })
}

/// Executes single instructions, each one only once.
pub struct Cpu<'m> {
    pub model: &'m TargetModel<'m>,
    decoder: DecodeIndex<'m>,
    /// What the registers hold after each instruction, by its form, its registers and
    /// what they held before.
    known: RefCell<HashMap<usize, Held>>,
}

fn selector(register: ArchitecturalRegister) -> BitWord {
    BitWord::new(register.identifier.into(), register.identifier_width.into())
}

impl<'m> Cpu<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            decoder: model.machine.isa.decode_index(),
            known: RefCell::default(),
        }
    }

    /// `registers` has at most three.
    fn execute(&self, form: usize, registers: &[u8], before: Held) -> Result<Held, String> {
        let numbers = registers.iter().map(|r| u32::from(*r));
        let index = (form << 9 | packed(numbers)) << 24 | packed(before);
        if let Some(after) = self.known.borrow().get(&index) {
            return Ok(*after);
        }
        let machine = self.model.machine;
        let syntax = &self.model.syntax.forms[form];
        let numbers: Vec<_> = registers.iter().map(|r| i64::from(*r)).collect();
        let word = syntax.encode(&numbers)?;
        let bits = word_to_bits(word.into(), syntax.pattern.len());
        let decoded = self.decoder.decode(&bits).expect("it is an instruction");
        let prepared = PreparedInstruction::for_machine(&decoded, machine).unwrap();
        let mut state = MachineState::default();
        for register in &machine.isa.registers {
            let value = before.get(usize::from(register.identifier)).copied();
            let value = BitWord::new(value.unwrap_or(0x1000).into(), register.width.into());
            state.write_register(selector(*register), value);
        }
        state.write_register(selector(machine.isa.pc), BitWord::new(0x2000, 32));
        let convention = PcConvention {
            read_offset: machine.pc_read_offset,
            instruction_bytes: self.model.instructions[form].size.into(),
        };
        convention.step(&prepared, &mut state).expect("it can run");
        let mut after = Held::default();
        for register in [0, 1, 2, 3, 6, 7] {
            let value = state.read_register(BitWord::new(register, 3)).unwrap();
            after[register as usize] = value.value as u32;
        }
        self.known.borrow_mut().insert(index, after);
        Ok(after)
    }
}

/// What a rule does wrong, in words.
pub type Mistake = String;

/// A rule with what is right for it.
pub struct Runs<'a> {
    pub cpu: &'a Cpu<'a>,
    pub rule: &'a Rule,
    pub compiler: Compiler<'a>,
    /// How many choices there were with new registers for each instruction, and with
    /// one for each value.
    pub choices: [Cell<usize>; 2],
    /// What the generator allows. Only for choices that it allows by mistake: which
    /// ones are right does not come from there.
    generator: Option<Registers>,
    /// A choice that the generator allows, although the description says that the
    /// compiler cannot make it.
    pub unexpected: RefCell<Option<Assignment>>,
}

fn count(choices: &Cell<usize>) {
    choices.set(choices.get() + 1);
}

impl<'a> Runs<'a> {
    pub fn new(cpu: &'a Cpu<'a>, rule: &'a Rule) -> Self {
        // Without a register for some value, no compiler is generated.
        let generator = Registers::new(cpu.model, rule).ok();
        let mut compiler = Compiler::new(cpu.model, rule);
        let sp = Place::Fixed(cpu.model.abi.registers.stack_pointer);
        let result = Place::Virtual(RESULT.into());
        compiler.keeps_sp = generator.as_ref().is_none_or(|generator| {
            let mut conditions = generator.conditions();
            conditions.any(|apart| apart.written == result && apart.other == sp)
        });
        Self {
            cpu,
            rule,
            compiler,
            choices: Default::default(),
            generator,
            unexpected: RefCell::default(),
        }
    }

    /// Whether every operand can name the fixed register that the rule wants there.
    /// The rule check does not ask this.
    pub fn can_name_fixed(&self) -> bool {
        self.rule.steps().iter().all(|step| {
            let facts = &self.cpu.model.instructions[step.form].operands;
            let mut operands = step.operands.iter().zip(facts);
            operands.all(|(operand, facts)| match operand.register() {
                Some(Place::Fixed(register)) => facts.registers.iter().any(|(_, r)| r == register),
                _ => true,
            })
        })
    }

    /// Executes a step. `registers` has one for each operand.
    fn step(&self, step: usize, registers: &Chosen, values: &Values) -> Values {
        let step = &self.rule.steps()[step];
        let mut before = Held::default();
        let mut set = |register: ArchitecturalRegister, value| {
            before[usize::from(register.identifier)] = value;
        };
        for (place, value) in values {
            if let Place::Fixed(register) = place {
                set(*register, *value);
            }
        }
        let operands = || step.operands.iter().zip(registers);
        // The copies come first.
        for copies in [true, false] {
            for (operand, register) in operands() {
                if let Operand::Register {
                    input: Some(input),
                    output,
                } = operand
                    && output.is_some() == copies
                    && (copies || matches!(input, Place::Virtual(_)))
                {
                    set(register.expect("it has one"), value(values, input));
                }
            }
        }
        let numbers = registers.iter().map(|r| r.expect("it has one").identifier);
        let numbers: Vec<_> = numbers.collect();
        let after = self.cpu.execute(step.form, &numbers, before);
        let after = after.unwrap_or_else(|error| panic!("{error}: {:?}", self.rule));
        let mut values = values.clone();
        let get = |register: ArchitecturalRegister| after[usize::from(register.identifier)];
        for (operand, register) in operands() {
            if let Operand::Register {
                output: Some(output),
                ..
            } = operand
            {
                put(
                    &mut values,
                    output.clone(),
                    get(register.expect("it has one")),
                );
            }
        }
        for (register, access) in &self.cpu.model.instructions[step.form].implicit {
            if access.write != model::Write::Never {
                put(&mut values, Place::Fixed(*register), get(*register));
            }
        }
        values
    }

    fn result(&self) -> Place {
        self.rule
            .into
            .map_or_else(|| Place::Virtual(RESULT.into()), Place::Fixed)
    }

    /// The first choice with new registers for each instruction that gives something
    /// else than `expected`.
    pub fn separate(&self, inputs: &Values, expected: u32) -> Option<Mistake> {
        Every::first(|every| {
            let order = self.compiler.order(every);
            // Different registers mostly lead to the same values.
            let mut states = vec![(inputs.clone(), vec![])];
            for (position, &step) in order.iter().enumerate() {
                let mut next: Vec<(Values, Vec<_>)> = vec![];
                for (values, path) in &states {
                    Every::first(|every| {
                        let read = |place: &Place| value(values, place);
                        let chosen = self.compiler.separate(&order, position, read, every)?;
                        let after = self.step(step, &chosen, values);
                        if next.iter().all(|(known, _)| *known != after) {
                            let path: Vec<_> = [&path[..], &[(step, chosen)]].concat();
                            next.push((after, path));
                        }
                        None::<()>
                    });
                }
                states = next;
            }
            if !states.is_empty() {
                count(&self.choices[0]);
            }
            let result = self.result();
            let wrong = states
                .iter()
                .find(|(values, _)| value(values, &result) != expected);
            wrong.map(|(values, path)| {
                let path: Vec<_> = path
                    .iter()
                    .map(|(step, chosen)| show(*step, chosen))
                    .collect();
                let actual = value(values, &result);
                format!("{actual} and not {expected} with {}", path.join(", "))
            })
        })
    }

    /// The same with one register for each value, also for each choice that only the
    /// generator allows. After register allocation, nothing else would prevent it.
    pub fn whole(&self, inputs: &Values, expected: u32) -> Option<Mistake> {
        let mut described = vec![];
        let run = |assignment: &Assignment| {
            let actual = self.run_whole(assignment, inputs);
            (actual != expected)
                .then(|| format!("{actual} and not {expected} with {}", show_all(assignment)))
        };
        let mistake = Every::first(|every| {
            let are_equal = |a: &Place, b: &Place| value(inputs, a) == value(inputs, b);
            let assignment = self.compiler.whole(are_equal, None, every)?;
            count(&self.choices[1]);
            let mistake = run(&assignment);
            described.push(assignment);
            mistake
        });
        mistake.or_else(|| {
            Every::first(|every| {
                let assignment = self.generated(inputs, every)?;
                if described.contains(&assignment) {
                    return None;
                }
                let mistake = run(&assignment);
                self.unexpected.borrow_mut().get_or_insert(assignment);
                mistake
            })
        })
    }

    /// A choice that the conditions of the generator allow, if there is one after these
    /// picks. Only values that are equal can be in one register at the start.
    fn generated(&self, inputs: &Values, every: &mut Every) -> Option<Assignment> {
        let generator = self.generator.as_ref()?;
        let mut assignment = Assignment::new();
        let constants: Vec<_> = generator.constants().collect();
        for (name, class) in generator.classes() {
            let constants = constants.iter().filter(|(known, _)| *known == name);
            let constants = constants.flat_map(|(_, constants)| *constants);
            let class: Vec<_> = class.iter().chain(constants).collect();
            let register = *class[every.pick(0, class.len())];
            assignment.insert(name.into(), register);
        }
        let home = |place: &Place| register(&assignment, place);
        let is_kept = generator.conditions().all(|apart| {
            let written = home(&apart.written);
            let needs_no_copy = apart.copied.is_some_and(|old| home(&old) == written);
            written != home(&apart.other) || needs_no_copy
        });
        // The stack pointer always holds its own value, also if the pattern does not
        // name it.
        let sp = self.cpu.model.abi.registers.stack_pointer;
        let mut starts = vec![Place::Fixed(sp)];
        starts.extend(never_changing(self.cpu.model).map(|(r, _)| Place::Fixed(r)));
        self.rule.pattern.visit(&mut |node| match node {
            Node::Register(name) => starts.push(Place::Virtual(name.clone())),
            Node::Fixed(register) => starts.push(Place::Fixed(*register)),
            _ => {}
        });
        let is_start =
            |a: &Place, b: &Place| home(a) != home(b) || value(inputs, a) == value(inputs, b);
        let is_possible = is_kept && starts.iter().all(|a| starts.iter().all(|b| is_start(a, b)));
        is_possible.then_some(assignment)
    }

    /// Executes the instructions one after the other, as they are after register
    /// allocation. So a register that is overwritten too early gives a wrong result.
    fn run_whole(&self, assignment: &Assignment, inputs: &Values) -> u32 {
        let home = |place: &Place| usize::from(register(assignment, place).identifier);
        let mut held = Held::default();
        for (place, value) in inputs {
            held[home(place)] = *value;
        }
        for step in self.rule.steps() {
            for operand in &step.operands {
                if let Operand::Register {
                    input: Some(old),
                    output: Some(new),
                } = operand
                {
                    held[home(new)] = held[home(old)];
                }
            }
            let numbers = step.operands.iter().filter_map(Operand::register);
            let numbers: Vec<_> = numbers.map(|place| home(place) as u8).collect();
            let after = self.cpu.execute(step.form, &numbers, held);
            held = after.unwrap_or_else(|error| panic!("{error}: {:?}", self.rule));
        }
        held[home(&self.result())]
    }
}

fn register(assignment: &Assignment, place: &Place) -> ArchitecturalRegister {
    match place {
        Place::Virtual(name) => assignment[name],
        Place::Fixed(register) => *register,
    }
}

pub fn show_all(assignment: &Assignment) -> String {
    let names = assignment
        .iter()
        .map(|(name, r)| format!("${name} in r{}", r.identifier));
    let names: Vec<_> = names.collect();
    names.join(", ")
}

fn show(step: usize, chosen: &Chosen) -> String {
    let registers = chosen
        .iter()
        .flatten()
        .map(|r| format!("r{}", r.identifier));
    let registers: Vec<_> = registers.collect();
    format!("instruction {}: {}", step + 1, registers.join(" "))
}
