//! Instructions are correct if they give what the pattern gives and do nothing
//! else, whatever registers LLVM chooses.
//!
//! LLVM chooses registers in two ways, and a rule must be correct for both:
//!
//! - **Each value stays in one register.** This is so in a pseudo-instruction, and
//!   in code that is inserted after register allocation. `Registers::conditions`
//!   says which choices there are.
//! - **Each instruction has registers of its own.** Otherwise LLVM knows what each
//!   instruction reads and writes. It can move values between the instructions,
//!   calculate them elsewhere, or use an equal value that exists already. So only
//!   one thing is known about two operands of an instruction: if they are in the
//!   same register, they have the same value.
//!
//! The second way includes registers that the first one rules out, such as one
//! for two equal values, and the first one mistakes that the second one hides,
//! such as a value that is overwritten too early.
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

use isa_abi::elf::Formula;
use isa_spec::{
    instruction_semantics::{Expr, bool_const, equal, read_memory, sub},
    isa_specification::ArchitecturalRegister,
    syntax::OperandKind,
};
use model::{
    TargetModel, Write,
    conditions::{any, both, choose, either, negate},
    places::{is_multiple, number, offset, same_number},
    sequence::{Semantics, Sequence},
};
use rules::{
    Node, Operand, Place, PoolValue, RESULT, Rule, Step,
    fits::{Fitted, fitted},
    number::{Number, Unknowns},
    operation::{Meaning, Operation},
    pool_address,
    registers::{Registers, can_be_given, given},
    stack_pointer::{can_be_end, is_open, is_safe},
    test::{About, Case, Placement},
    tree::{Access, Side, Tree},
};

use crate::{
    question::{
        Calculate, Failure, Guarded, Question, Search, chosen_register, implies, same_accesses,
    },
    rewrite::stores,
};

/// See the comment at the top.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    OneForEachValue,
    NewForEachInstruction,
}

pub fn prove(
    model: &TargetModel,
    rule: &Rule,
    steps: &[Step],
    about: About,
    limit: Duration,
) -> Result<(), Failure> {
    let deadline = Instant::now().checked_add(limit);
    check_implicit_writes(model, rule, steps)?;
    let registers = about.registers(model, rule)?;
    let semantics = Semantics::new(model);
    let mut choices = vec![Choice::OneForEachValue];
    if steps.len() > 1 {
        choices.push(Choice::NewForEachInstruction);
    }
    for choice in choices {
        Run::new(model, &semantics, rule, steps, &registers, about, choice)?.prove(deadline)?;
    }
    Ok(())
}

/// Inputs to which a proved rule applies, see [`crate::find_inputs`]. Each value has
/// one register, as in the random tester.
pub fn find(
    model: &TargetModel,
    rule: &Rule,
    steps: &[Step],
    about: About,
    count: usize,
    limit: Duration,
) -> Result<Vec<(String, Search)>, Failure> {
    let registers = about.registers(model, rule)?;
    let semantics = Semantics::new(model);
    let choice = Choice::OneForEachValue;
    let mut run = Run::new(model, &semantics, rule, steps, &registers, about, choice)?;
    let pattern = run.start()?;
    let mut wanted = pattern.has_result;
    let mut after = None;
    if about == About::StackPointer {
        // The evaluator skips other values, because they never occur.
        after = Some(run.execute()?);
        for value in [run.stack_pointer.first(), run.stack_pointer.last()] {
            let value = value.expect("it starts with a value");
            wanted = both(wanted, can_be_end(model, value));
        }
    }
    let Run {
        mut question,
        instructions,
        ..
    } = run;
    question.find_all(
        after.as_ref(),
        &wanted,
        count,
        limit,
        &|question, calculate| case(question, &instructions, about, choice, calculate),
    )
}

/// After register allocation, Rules.cpp inserts instructions without looking at
/// what they write besides their operands. Inside a pseudo-instruction, an operand
/// can be in a register that an earlier instruction writes like this.
fn check_implicit_writes(model: &TargetModel, rule: &Rule, steps: &[Step]) -> Result<(), Failure> {
    for step in steps {
        for (register, access) in &model.instructions[step.form].implicit {
            if access.write != Write::Never
                && can_be_given(model, *register)
                && rule.into != Some(*register)
            {
                let role = model.abi.registers.get(*register);
                return Err(Failure::Unsupported(format!(
                    "`{}` writes {} without an operand for it, and LLVM can have another value \
                     in that register",
                    model.syntax.forms[step.form].form.name,
                    role.map_or("a register", |role| &role.name),
                )));
            }
        }
    }
    Ok(())
}

/// An instruction of the rule and what it may do.
struct Instruction {
    address: Expr,
    /// The number of the register of each value that it uses.
    registers: BTreeMap<String, Expr>,
    /// The raw bits of the operands that are not registers.
    operands: HashMap<usize, Expr>,
    /// The word near the code that it loads.
    pool: Option<Expr>,
}

struct Run<'r> {
    question: Question<'r>,
    registers: &'r Registers,
    steps: &'r [Step],
    about: About,
    /// Whether the steps of the stack pointer are part of the claim.
    is_about_sp: bool,
    /// Its values, from the one before the rule on.
    stack_pointer: Vec<Expr>,
    choice: Choice,
    /// The register of each value, if it has only one.
    numbers: BTreeMap<String, Expr>,
    /// What the compiler knows to be in each place, if it moves values between
    /// instructions.
    held: Vec<(Place, Expr)>,
    instructions: Vec<Instruction>,
}

impl<'r> Run<'r> {
    fn new(
        model: &'r TargetModel<'r>,
        semantics: &'r Semantics<'r>,
        rule: &'r Rule,
        steps: &'r [Step],
        registers: &'r Registers,
        about: About,
        choice: Choice,
    ) -> Result<Self, Failure> {
        let names_sp = rule.into == Some(model.abi.registers.stack_pointer);
        Ok(Self {
            question: Question::new(model, semantics, rule)?,
            registers,
            steps,
            about,
            is_about_sp: about == About::StackPointer || names_sp && is_open(model, rule)?,
            stack_pointer: vec![],
            choice,
            numbers: BTreeMap::new(),
            held: vec![],
            instructions: vec![],
        })
    }

    /// Everything before the first instruction. Returns what the pattern does.
    fn start(&mut self) -> Result<Tree, Failure> {
        self.choose_registers()?;
        for index in 0..self.steps.len() {
            let instruction = self.instruction(index)?;
            self.instructions.push(instruction);
        }
        let rule = self.question.rule;
        let pattern = self.question.describe(&rule.pattern, Side::Pattern)?;
        // The program never does what is undefined.
        self.question.assume(pattern.has_behavior.clone());
        Ok(pattern)
    }

    /// Runs all instructions.
    fn execute(&mut self) -> Result<Sequence<'r>, Failure> {
        let sp = number(self.question.model.abi.registers.stack_pointer);
        self.stack_pointer = vec![self.question.before.register(&sp, 32)?];
        let mut after = self.question.semantics.sequence();
        for index in 0..self.steps.len() {
            self.run(&mut after, index)?;
        }
        Ok(after)
    }

    fn prove(mut self, deadline: Option<Instant>) -> Result<(), Failure> {
        let pattern = self.start()?;
        let mut after = self.execute()?;
        if self.about == About::StackPointer {
            let is_safe = is_safe(self.question.model, &self.stack_pointer);
            return self.show(after, vec![is_safe], &pattern.has_result, deadline);
        }
        let mut parts = self.writes(&mut after);
        if self.is_about_sp {
            parts.push(is_safe(self.question.model, &self.stack_pointer));
        }
        if self.choice == Choice::OneForEachValue {
            parts.extend(self.keeps_registers(&mut after)?);
        }
        let stores = stores(&pattern);
        parts.extend(self.accesses(&mut after, &pattern.loads, &stores));
        parts.push(match pattern.meaning {
            Meaning::Value(value) => {
                let result = self.result(&mut after)?;
                implies(&pattern.has_result, equal(result, value))
            }
            Meaning::Store { address, value } => {
                // `accesses` shows that this is the only store.
                let bytes = value.expr_width().expect("a store has a width") / 8;
                let stored = after.memory(&address, bytes)?;
                implies(&pattern.has_result, equal(stored, value))
            }
            Meaning::Branch(condition) => self.jumps(&mut after, condition)?,
        });
        parts.push(self.keeps_memory(&mut after, &stores)?);
        self.show(after, parts, &pattern.has_result, deadline)
    }

    fn show(
        &self,
        after: Sequence,
        parts: Vec<Expr>,
        has_result: &Expr,
        deadline: Option<Instant>,
    ) -> Result<(), Failure> {
        self.question
            .show(Some(after), parts, has_result, deadline, |calculate| {
                let instructions = &self.instructions;
                case(
                    &self.question,
                    instructions,
                    self.about,
                    self.choice,
                    calculate,
                )
            })
    }

    /// The unknown number of a register that can be each of the candidates.
    fn new_register(&mut self, candidates: &[ArchitecturalRegister]) -> Result<Expr, Failure> {
        let first = candidates
            .first()
            .ok_or("no register can hold a value".to_owned())?;
        let selector = self.question.unknown(first.identifier_width.into());
        // LLVM chooses only among the registers of the operand's class.
        let options = candidates
            .iter()
            .map(|r| same_number(&selector, &number(*r)));
        self.question.assume(any(options));
        Ok(selector)
    }

    /// Gives the pattern's operands their values.
    fn choose_registers(&mut self) -> Result<(), Failure> {
        let rule = self.question.rule;
        let mut names = vec![];
        rule.pattern.visit(&mut |node| {
            if let Node::Register(name) = node
                && !names.contains(name)
            {
                names.push(name.clone());
            }
        });
        if self.choice == Choice::NewForEachInstruction {
            for name in names {
                let value = self.question.unknown(32);
                self.held
                    .push((Place::Virtual(name.clone()), value.clone()));
                self.question.values.insert(name, value);
            }
            for register in given(self.question.model) {
                let value = self.question.before.register(&number(register), 32)?;
                self.held.push((Place::Fixed(register), value));
            }
            return Ok(());
        }
        let registers = self.registers;
        for (name, candidates) in registers.classes() {
            let selector = self.new_register(candidates)?;
            self.numbers.insert(name.into(), selector);
        }
        for name in names {
            let value = self.question.before.register(&self.numbers[&name], 32)?;
            self.question.values.insert(name, value);
        }
        for apart in registers.conditions() {
            // LLVM's register allocator ensures this through `@earlyclobber`, tied
            // operands and what it knows of each instruction, and `keepsApart` in
            // Rules.cpp where registers are chosen already.
            let [written, other] = [&apart.written, &apart.other].map(|p| self.number_of(p));
            let copied = apart.copied.as_ref().map(|copied| self.number_of(copied));
            let copied = copied.map(|copied| same_number(&copied, &written));
            let differ = negate(same_number(&written, &other));
            let condition = either(differ, copied.unwrap_or(bool_const(false)));
            self.question.assume(condition);
        }
        Ok(())
    }

    /// The register of a place, if every value has only one.
    fn number_of(&self, place: &Place) -> Expr {
        match place {
            Place::Virtual(name) => self.numbers[name].clone(),
            Place::Fixed(register) => number(*register),
        }
    }

    /// Everything about an instruction that is known before the rule runs.
    fn instruction(&mut self, index: usize) -> Result<Instruction, Failure> {
        let step = &self.steps[index];
        // LLVM can insert others between two instructions, so nothing is known
        // about their distance.
        let address = self.question.unknown(32);
        self.question.assume_instruction(&address);
        let mut instruction = Instruction {
            address,
            registers: self.numbers.clone(),
            operands: HashMap::new(),
            pool: None,
        };
        if self.choice == Choice::NewForEachInstruction {
            instruction.registers = self.registers_of(step)?;
        }
        let mut known = vec![None; step.operands.len()];
        for (position, operand) in step.operands.iter().enumerate() {
            let Some(bits) = self.operand(step, position, operand, &mut instruction)? else {
                continue;
            };
            if !matches!(operand, Operand::Symbol { .. }) {
                known[position] = Some(bits.clone());
            }
            instruction.operands.insert(position, bits);
        }
        // `applies` in Rules.cpp checks this for the numbers, and the assembler for
        // the distance to a word near the code.
        let encodable = self.question.semantics.encodable(step.form, &known);
        self.question.assume(encodable);
        Ok(instruction)
    }

    /// New registers for what an instruction uses.
    fn registers_of(&mut self, step: &Step) -> Result<BTreeMap<String, Expr>, Failure> {
        let model = self.question.model;
        let facts = &model.instructions[step.form].operands;
        let mut candidates: BTreeMap<&String, Vec<ArchitecturalRegister>> = BTreeMap::new();
        for (operand, facts) in step.operands.iter().zip(facts) {
            let Operand::Register { input, output } = operand else {
                continue;
            };
            let Some(Place::Virtual(name)) = operand.register() else {
                continue;
            };
            let class = self.registers.classes().find(|(known, _)| known == name);
            let (_, class) = class.expect("every value has a class");
            // LLVM can read the stack pointer in place of a copy of it. A result
            // is there only if the class of the whole rule says so.
            let is_input = output.is_none() && input.is_some();
            let can_be = |r: &ArchitecturalRegister| {
                model.is_allocatable(*r) || class.contains(r) || is_input && can_be_given(model, *r)
            };
            let named = facts.registers.iter().map(|(_, register)| *register);
            let named: Vec<_> = named.filter(can_be).collect();
            candidates
                .entry(name)
                .and_modify(|all| all.retain(|register| named.contains(register)))
                .or_insert(named);
        }
        // The other question is only about results in the stack pointer.
        if self.about == About::StackPointer
            && let Some(candidates) = candidates.get_mut(&RESULT.to_owned())
        {
            candidates.retain(|r| *r == model.abi.registers.stack_pointer);
        }
        let mut registers = BTreeMap::new();
        for (name, candidates) in candidates {
            registers.insert(name.clone(), self.new_register(&candidates)?);
        }
        // The compiler gives two operands that must differ, or that are both
        // written, different registers.
        let number = |operand: &Operand| match operand.register() {
            Some(Place::Virtual(name)) => Some(registers[name].clone()),
            Some(Place::Fixed(register)) => Some(number(*register)),
            None => None,
        };
        let is_written = |operand: &&Operand| {
            matches!(
                operand,
                Operand::Register {
                    output: Some(_),
                    ..
                }
            )
        };
        let written: Vec<_> = step.operands.iter().filter(is_written).collect();
        let mut apart = vec![];
        for (index, a) in written.iter().enumerate() {
            apart.extend(written[index + 1..].iter().map(|b| [*a, *b]));
        }
        let distinct = &model.syntax.forms[step.form].distinct;
        apart.extend(distinct.iter().map(|pair| pair.map(|i| &step.operands[i])));
        for [a, b] in apart {
            if let (Some(a), Some(b)) = (number(a), number(b)) {
                self.question.assume(negate(same_number(&a, &b)));
            }
        }
        Ok(registers)
    }

    /// The raw bits of an operand that is not a register.
    fn operand(
        &mut self,
        step: &Step,
        position: usize,
        operand: &Operand,
        instruction: &mut Instruction,
    ) -> Result<Option<Expr>, Failure> {
        let model = self.question.model;
        let own = &instruction.address;
        Ok(match operand {
            Operand::Register { .. } => None,
            Operand::Number(_) | Operand::Named(_) => {
                let constants = &self.question.constants;
                let Fitted { fits, bits } = fitted(model, step.form, position, operand, constants)?;
                // `applies` in Rules.cpp uses the rule only then.
                self.question.assume(fits);
                Some(bits)
            }
            Operand::Symbol { operator, symbol } => {
                let all = &model.abi.elf.relocations;
                let known = &model.instructions[step.form].operands[position].relocations;
                let found = known.iter().filter(|r| all[**r].operator == *operator);
                let address = self.question.addresses[symbol].clone();
                let kind = &model.syntax.forms[step.form].operands[position]
                    .operand
                    .kind;
                // The distance that fields of zero stand for.
                let distance = match kind {
                    OperandKind::PcRelative { offset } => i64::from(*offset),
                    _ => 0,
                };
                let mut choices = vec![];
                for &relocation in found {
                    let value = match all[relocation].formula {
                        Formula::Absolute => address.clone(),
                        Formula::PcRelative => offset(sub(address.clone(), own.clone()), -distance),
                        Formula::SameAsHighPart => {
                            return Err(Failure::Unsupported(
                                "a relocation that names another instruction".into(),
                            ));
                        }
                    };
                    let semantics = self.question.semantics;
                    choices.push(semantics.relocated(step.form, position, relocation, &value)?);
                }
                // Which one the assembler writes does not matter if they all do the
                // same, such as those for calls and other jumps on ARM.
                let relocated = choices.pop().ok_or("no relocation fits".to_owned())?;
                if choices.iter().any(|other| *other != relocated) {
                    return Err(Failure::Unsupported(
                        "relocations with the same operator that do different things".into(),
                    ));
                }
                // The linker reports an error otherwise.
                self.question.assume(relocated.fits);
                Some(relocated.bits)
            }
            Operand::Pool(value) => {
                let value = match value {
                    PoolValue::Number(number) => self.question.calculate(number)?,
                    PoolValue::Symbol(symbol) => self.question.addresses[symbol].clone(),
                };
                let address = self.question.unknown(32);
                // WordPlacement.cpp puts the word at an address like this, and in
                // reach of the instruction. Nothing else is known about where it
                // is.
                self.question.assume(is_multiple(address.clone(), 4));
                self.question
                    .assume(equal(read_memory(address.clone(), 32), value));
                let added = pool_address(model, step.form, position);
                let added = added.ok_or("no word near the code".to_owned())?;
                let read_offset = i64::from(model.machine.pc_read_offset);
                let distance = offset(sub(address.clone(), own.clone()), -(read_offset + added));
                let name = "distance".to_owned();
                let constants = Unknowns::from([(name.clone(), distance)]);
                let number = Operand::Number(Number::Constant(name));
                let Fitted { fits, bits } =
                    fitted(model, step.form, position, &number, &constants)?;
                self.question.assume(fits);
                instruction.pool = Some(address);
                Some(bits)
            }
        })
    }

    /// Adds an instruction to the sequence.
    fn run(&mut self, after: &mut Sequence, index: usize) -> Result<(), Failure> {
        let model = self.question.model;
        let step = &self.steps[index];
        let instruction = &self.instructions[index];
        let facts = &model.instructions[step.form];
        let selector = |place: &Place| match place {
            Place::Virtual(name) => instruction.registers[name].clone(),
            Place::Fixed(register) => number(*register),
        };
        let is_split = self.choice == Choice::NewForEachInstruction;

        // What the compiler puts where before the instruction.
        let mut placed = vec![];
        let mut changed = vec![];
        for operand in &step.operands {
            let Operand::Register {
                input: Some(input),
                output,
            } = operand
            else {
                continue;
            };
            let destination = selector(output.as_ref().unwrap_or(input));
            let is_copied = output.as_ref().is_some_and(|output| output != input);
            let held = self.held.iter().find(|(place, _)| place == input);
            let value = match (input, held) {
                // This includes registers that never change, such as a zero.
                _ if !is_split && is_copied => after.register(&selector(input), 32)?,
                (_, Some((_, value))) => value.clone(),
                (Place::Fixed(_), None) if is_copied => {
                    self.question.before.register(&selector(input), 32)?
                }
                _ => continue,
            };
            if output.is_some() {
                changed.push((destination.clone(), value.clone()));
            }
            placed.push((destination, value));
        }
        if is_split {
            for (place, value) in &self.held {
                if let Place::Fixed(register) = place
                    && self.is_needed(*register, index)
                {
                    placed.push((number(*register), value.clone()));
                }
            }
        }
        // Of these, only the copies that it changes move the stack pointer. If it
        // only reads the stack pointer, the value is there already.
        let sp = number(model.abi.registers.stack_pointer);
        let mut moved = vec![];
        for (destination, value) in changed.iter().filter(|_| self.is_about_sp) {
            moved.push(choose(
                same_number(destination, &sp),
                value.clone(),
                self.last_sp(&moved),
            ));
        }
        after.place(&instruction.address, &placed)?;

        let mut operands = vec![];
        for (position, operand) in step.operands.iter().enumerate() {
            operands.push(match operand.register() {
                None => instruction.operands[&position].clone(),
                Some(place) => self.register_bits(step, position, selector(place))?,
            });
        }
        let linked = step.operands.iter().enumerate();
        let linked = linked.filter(|(_, operand)| matches!(operand, Operand::Symbol { .. }));
        let linked: Vec<_> = linked.map(|(position, _)| position).collect();
        let pushed = after.push_linked(step.form, &operands, &linked);
        pushed.map_err(Failure::Unsupported)?;

        if self.is_about_sp {
            let may_change = self.may_change(index).into_iter();
            let is_written = any(may_change.map(|register| same_number(&register, &sp)));
            let value = after.register(&sp, 32)?;
            moved.push(choose(is_written, value, self.last_sp(&moved)));
            self.stack_pointer.extend(moved);
        }

        if is_split {
            let outputs = step.operands.iter().filter_map(|operand| match operand {
                Operand::Register { output, .. } => output.clone(),
                _ => None,
            });
            let implicit = facts.implicit.iter();
            let implicit = implicit
                .filter(|(_, access)| access.write != Write::Never)
                .filter(|(r, _)| can_be_given(model, *r) || self.question.rule.into == Some(*r));
            let implicit = implicit.map(|(register, _)| Place::Fixed(*register));
            for place in outputs.chain(implicit) {
                let value = after.register(&selector(&place), 32)?;
                self.held.retain(|(known, _)| *known != place);
                self.held.push((place, value));
            }
        }
        Ok(())
    }

    /// The stack pointer after the values in `moved`, which are not in
    /// `stack_pointer` yet.
    fn last_sp(&self, moved: &[Expr]) -> Expr {
        let last = moved.last().or(self.stack_pointer.last());
        last.expect("it starts with a value").clone()
    }

    /// Whether the compiler must keep a register's value before this instruction,
    /// because it or a later one reads it, or because it is the result.
    fn is_needed(&self, register: ArchitecturalRegister, index: usize) -> bool {
        let place = Place::Fixed(register);
        self.question.rule.into == Some(register)
            || self.steps[index..].iter().any(|step| {
                let implicit = &self.question.model.instructions[step.form].implicit;
                step.operands.iter().any(|operand| {
                    matches!(operand, Operand::Register { input: Some(input), .. } if *input == place)
                }) || implicit
                    .iter()
                    .any(|(r, access)| *r == register && access.needs_old_value())
            })
    }

    /// The raw bits that name a register.
    fn register_bits(&self, step: &Step, position: usize, selector: Expr) -> Result<Expr, Failure> {
        let model = self.question.model;
        let operand = &model.syntax.forms[step.form].operands[position];
        let named = model.instructions[step.form].operands[position]
            .registers
            .iter();
        let named = named.map(|(value, register)| Ok((operand.encode(*value)?, *register)));
        let named: Vec<_> = named.collect::<Result<_, String>>()?;
        Ok(chosen_register(
            &selector,
            &named,
            operand.bits.len() as u16,
        ))
    }

    /// The numbers of all registers that LLVM knows an instruction to change: those
    /// of its operands, and those that the model lists. The last instruction of a
    /// branch also changes the PC.
    fn may_change(&self, index: usize) -> Vec<Expr> {
        let model = self.question.model;
        let step = &self.steps[index];
        let outputs = step.operands.iter().filter_map(|operand| match operand {
            Operand::Register {
                output: Some(output),
                ..
            } => Some(match output {
                Place::Virtual(name) => self.instructions[index].registers[name].clone(),
                Place::Fixed(register) => number(*register),
            }),
            _ => None,
        });
        let implicit = model.instructions[step.form].implicit.iter();
        let implicit = implicit.filter(|(_, access)| access.write != Write::Never);
        let implicit = implicit.map(|(register, _)| number(*register));
        let pattern = &self.question.rule.pattern;
        let is_branch = matches!(pattern, Node::Operation(Operation::Branch, _));
        let is_last = index + 1 == self.steps.len();
        let pc = (is_branch && is_last).then(|| number(model.machine.isa.pc));
        outputs.chain(implicit).chain(pc).collect()
    }

    /// Each instruction writes only registers that LLVM knows about, even if the
    /// value is the same as before.
    fn writes(&self, after: &mut Sequence) -> Vec<Expr> {
        let writes = after.register_writes().into_iter().map(|write| {
            let allowed = self.may_change(write.instruction).into_iter();
            implies(
                &write.condition,
                any(allowed.map(|allowed| same_number(&write.register, &allowed))),
            )
        });
        writes.collect()
    }

    /// Every other register is as before. This follows from [`Self::writes`], but
    /// it is what the rule is about, and it needs no list of writes. Every
    /// register has its own number and width here, also the flags.
    fn keeps_registers(&mut self, after: &mut Sequence) -> Result<Vec<Expr>, Failure> {
        let isa = &self.question.model.machine.isa;
        let changed = (0..self.steps.len()).flat_map(|index| self.may_change(index));
        let changed: Vec<_> = changed.collect();
        let mut kept = vec![];
        for register in isa
            .registers
            .iter()
            .filter(|r| **r != isa.pc)
            .chain([&isa.pc])
        {
            let selector = number(*register);
            let before = match *register == isa.pc {
                true => after.next_address(),
                false => self
                    .question
                    .before
                    .register(&selector, register.width.into())?,
            };
            let is_kept = equal(after.register(&selector, register.width.into())?, before);
            let may_change = any(changed
                .iter()
                .map(|changed| same_number(changed, &selector)));
            kept.push(either(may_change, is_kept));
        }
        Ok(kept)
    }

    /// The instructions access memory exactly as the pattern does. Besides that,
    /// they load the words that are near the code for them.
    fn accesses(&self, after: &mut Sequence, loads: &[Access], stores: &[Access]) -> [Expr; 2] {
        let reads = after.memory_reads().into_iter().map(|read| {
            let is_pool = match &self.instructions[read.instruction].pool {
                Some(pool) if read.bytes == 4 => same_number(pool, &read.address),
                _ => bool_const(false),
            };
            Guarded {
                condition: both(read.condition, negate(is_pool)),
                access: Access {
                    address: read.address,
                    bytes: read.bytes,
                },
            }
        });
        let writes = after.memory_writes().into_iter().map(|write| Guarded {
            condition: write.condition,
            access: Access {
                address: write.address,
                bytes: write.bytes,
            },
        });
        let writes: Vec<_> = writes.collect();
        let reads = Vec::from_iter(reads);
        [same_accesses(loads, &reads), same_accesses(stores, &writes)]
    }

    /// Any byte that the pattern does not store is as before.
    fn keeps_memory(&mut self, after: &mut Sequence, stores: &[Access]) -> Result<Expr, Failure> {
        let address = self.question.unknown(32);
        let is_stored = any(stores.iter().flat_map(|store| {
            let bytes = 0..i64::from(store.bytes);
            bytes.map(|index| same_number(&offset(store.address.clone(), index), &address))
        }));
        let before = self.question.before.memory(&address, 1)?;
        let kept = equal(after.memory(&address, 1)?, before);
        Ok(either(is_stored, kept))
    }

    /// The value of the pattern.
    fn result(&self, after: &mut Sequence) -> Result<Expr, Failure> {
        let place = self.question.rule.result();
        if self.choice == Choice::NewForEachInstruction {
            let held = self.held.iter().find(|(known, _)| *known == place);
            let held = held.map(|(_, value)| value.clone());
            return Ok(held.ok_or("no instruction writes the result".to_owned())?);
        }
        Ok(after.register(&self.number_of(&place), 32)?)
    }

    /// The program goes to the label exactly if the condition is true, and to the
    /// next instruction otherwise.
    fn jumps(&self, after: &mut Sequence, condition: Expr) -> Result<Expr, Failure> {
        let model = self.question.model;
        let last = self.steps.len() - 1;
        let facts = &model.instructions[self.steps[last].form];
        let pc = number(model.machine.isa.pc);
        let nop = model.instructions[model.idioms.nop.form].size;
        let slots = i64::from(facts.delay_slots) * i64::from(nop);
        // The instructions in the delay slots do nothing, so only their size
        // matters.
        let next = offset(after.next_address(), slots);
        let writes = after.register_writes().into_iter();
        let jumps = any(writes
            .filter(|write| write.instruction == last)
            .map(|write| both(write.condition, same_number(&write.register, &pc))));
        let target = choose(jumps, after.register(&pc, 32)?, next.clone());
        let label = self.question.rule.label();
        let label = &self.question.addresses[label.ok_or("a branch has a label".to_owned())?];
        Ok(equal(target, choose(condition, label.clone(), next)))
    }
}

/// The inputs of an example of the solver, without the state.
fn case(
    question: &Question,
    instructions: &[Instruction],
    about: About,
    choice: Choice,
    calculate: Calculate,
) -> Result<Case, String> {
    let mut case = question.case(calculate)?;
    case.about = about;
    case.is_split = choice == Choice::NewForEachInstruction;
    let placements = instructions.iter();
    let placements = placements.map(|one| placement(question.model, one, calculate));
    case.placements = placements.collect::<Result<_, _>>()?;
    Ok(case)
}

/// The registers and addresses of an instruction in an example of the solver.
fn placement(
    model: &TargetModel,
    instruction: &Instruction,
    calculate: Calculate,
) -> Result<Placement, String> {
    let mut registers = given(model);
    let named = instruction.registers.iter().map(|(name, selector)| {
        let chosen = calculate(selector)?;
        let register = registers.find(|r| u32::from(r.identifier) == chosen);
        registers = given(model);
        let register = register.ok_or("a counterexample has a wrong register")?;
        Ok((name.clone(), register))
    });
    let pool = instruction.pool.as_ref().map(calculate);
    Ok(Placement {
        address: calculate(&instruction.address)?,
        registers: named.collect::<Result<_, String>>()?,
        pool: pool.transpose()?,
    })
}
