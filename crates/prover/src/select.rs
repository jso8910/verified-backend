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
//!   calculate them elsewhere, or use an equal value that exists already. It does
//!   this for each operand by itself, so an instruction that reads a value twice
//!   can find it in two registers. So only one thing is known about two operands of
//!   an instruction: if they are in the same register, they have the same value.
//!   A flag that an instruction does not read, according to the target model, has a
//!   new unknown value there. See [`Run::forgotten`].
//!
//! The second way includes registers that the first one rules out, such as one
//! for two equal values, or two for the same one. The first one finds mistakes that
//! the second one hides, such as a value that is overwritten too early. This is so
//! for rules with one instruction, too.
//!
//! In both ways, an operand of the pattern that is only read can also be in a register
//! that never changes, such as RISC-V's `x0`. See `Registers::constants`.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Duration,
};

use isa_abi::elf::Formula;
use isa_spec::{
    instruction_semantics::{Expr, bool_const, constant, equal, read_memory, sub},
    isa_specification::ArchitecturalRegister,
    syntax::OperandKind,
};
use model::{
    TargetModel, Write,
    conditions::{any, both, choose, either, negate},
    is_flag,
    places::{is_multiple, number, offset, same_number},
    sequence::{Semantics, Sequence, Verdict},
};
use rules::{
    Node, Operand, Place, PoolValue, RESULT, Rule, Step,
    fits::{Fitted, fitted},
    number::{Number, Unknowns},
    operation::{Meaning, Operation},
    pool_address,
    registers::{Registers, can_be_given, given, never_changing},
    stack_pointer::{can_be_end, is_open, is_safe},
    test::{About, Case, Chosen, Placement},
    tree::{Access, Side, Tree},
};

use crate::{
    method::Budget,
    question::{
        Calculate, Calculated, Failure, Guarded, Question, Search, chosen_register, implies, open,
        same_accesses,
    },
    rewrite::stores,
    steps::Help,
};

/// See the comment at the top.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    OneForEachValue,
    NewForEachInstruction,
}

const CHOICES: [Choice; 2] = [Choice::OneForEachValue, Choice::NewForEachInstruction];

pub fn prove(
    model: &TargetModel,
    rule: &Rule,
    steps: &[Step],
    about: About,
    help: &Help,
    budget: &Budget,
) -> Result<(), Failure> {
    check_values(model, steps)?;
    check_implicit_writes(model, rule, steps)?;
    let registers = about.registers(model, rule)?;
    let semantics = Semantics::new(model);
    let ask = |constants: Constants| -> Result<(), Failure> {
        for choice in CHOICES {
            let question = Question::new(model, &semantics, rule, help)?;
            Run::new(question, steps, &registers, about, choice, constants)?.prove(budget)?;
        }
        Ok(())
    };
    let blamed = RefCell::default();
    match ask(Constants::Tried { blamed: &blamed }) {
        // Nobody would look for the reason in a register that the rule does not name.
        Err(Failure::Wrong(example))
            if !blamed.borrow().is_empty() && ask(Constants::LeftOut).is_ok() =>
        {
            let blamed: Vec<_> = blamed.take().into_iter().collect();
            Err(Failure::Wrong(format!(
                "{example}. The rule is wrong only because the compiler can put an operand \
                 in a register that never changes, here {}",
                blamed.join(" and ")
            )))
        }
        answer => answer,
    }
}

/// Whether an operand of the pattern can be in a register that never changes.
#[derive(Clone, Copy)]
enum Constants<'c> {
    /// As the compiler can do it. `blamed` gets those of a counterexample, in words.
    Tried {
        blamed: &'c RefCell<BTreeSet<String>>,
    },
    /// Only to find out whether a rule is wrong for no other reason. This proves nothing.
    LeftOut,
}

/// Inputs to which a proved rule applies, see [`crate::find_inputs`], for both ways in
/// which LLVM chooses registers.
pub fn find(
    model: &TargetModel,
    rule: &Rule,
    steps: &[Step],
    about: About,
    count: usize,
    limit: Duration,
) -> Result<Vec<(String, Search)>, Failure> {
    let registers = about.registers(model, rule)?;
    let (semantics, help) = (Semantics::new(model), Help::default());
    // Only a counterexample needs these names.
    let blamed = RefCell::default();
    let constants = Constants::Tried { blamed: &blamed };
    let mut all = vec![];
    for choice in CHOICES {
        let question = Question::new(model, &semantics, rule, &help)?;
        let mut run = Run::new(question, steps, &registers, about, choice, constants)?;
        let pattern = run.start()?;
        let mut wanted = pattern.has_result;
        // This also says which registers can be the same one, and then the inputs have the
        // same value there.
        let after = run.execute()?;
        if about == About::StackPointer {
            // The evaluator skips other values, because they never occur.
            for value in [run.stack_pointer.first(), run.stack_pointer.last()] {
                let value = value.expect("it starts with a value");
                wanted = both(wanted, can_be_end(model, value));
            }
        }
        let Run {
            mut question,
            numbers,
            instructions,
            ..
        } = run;
        let code = Code {
            about,
            choice,
            constants,
            steps,
            numbers: &numbers,
            instructions: &instructions,
        };
        let case = |question: &Question, calculate: Calculate| code.case(question, calculate);
        let found = question.find_all(Some(&after), &wanted, count, limit, &case)?;
        all.extend(found.into_iter().map(|(what, search)| match choice {
            Choice::OneForEachValue => (what, search),
            Choice::NewForEachInstruction => {
                let what = format!("{what} with registers for each operand");
                (what.trim_start().to_owned(), search)
            }
        }));
    }
    Ok(all)
}

/// Each place needs only one value at the start of an instruction. Otherwise
/// [`Sequence::place`] would take the two values as equal, and a proof would leave
/// out all other inputs. The rule check refuses such rules too, with the way out.
/// This does not rely on it.
fn check_values(model: &TargetModel, steps: &[Step]) -> Result<(), Failure> {
    for step in steps {
        // A place, and the one whose value must be there.
        let mut needed: Vec<(Place, Place)> = vec![];
        for operand in &step.operands {
            if let Operand::Register {
                input: Some(input),
                output,
            } = operand
            {
                let destination = output.as_ref().unwrap_or(input);
                needed.push((destination.clone(), input.clone()));
                // The compiler copies it from here.
                needed.push((input.clone(), input.clone()));
            }
        }
        let implicit = model.instructions[step.form].implicit.iter();
        let implicit = implicit.filter(|(_, access)| access.needs_old_value());
        needed.extend(implicit.map(|(r, _)| (Place::Fixed(*r), Place::Fixed(*r))));
        for (index, (place, value)) in needed.iter().enumerate() {
            let others = &mut needed[index + 1..].iter();
            if others.any(|(known, other)| known == place && other != value) {
                return Err(Failure::Unsupported(format!(
                    "`{}` needs two values in one register",
                    model.syntax.forms[step.form].form.name,
                )));
            }
        }
    }
    Ok(())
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
    /// The number of the register of each operand, `None` for all others.
    registers: Vec<Option<Expr>>,
    /// The raw bits of the operands that are not registers.
    operands: HashMap<usize, Expr>,
    /// The word near the code that it loads.
    pool: Option<Expr>,
    /// See [`Run::forgotten`].
    forgotten: Vec<(ArchitecturalRegister, Expr)>,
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
    constants: Constants<'r>,
    /// The register of each value, if it has only one.
    numbers: BTreeMap<String, Expr>,
    /// What the compiler knows to be in each place, if it moves values between
    /// instructions.
    held: Vec<(Place, Expr)>,
    /// Each value of an instruction right after it, if a step of the proof can name it.
    written: HashMap<String, Expr>,
    instructions: Vec<Instruction>,
    /// What must be true for every address of a symbol.
    linked: Vec<Linked>,
}

/// An operand that gets a part of the address of a symbol.
struct Linked {
    symbol: String,
    /// The index of the instruction, and its address.
    instruction: usize,
    own: Expr,
    /// Whether the linker accepts the address.
    fits: Expr,
}

impl<'r> Run<'r> {
    fn new(
        question: Question<'r>,
        steps: &'r [Step],
        registers: &'r Registers,
        about: About,
        choice: Choice,
        constants: Constants<'r>,
    ) -> Result<Self, Failure> {
        let (model, rule) = (question.model, question.rule);
        let names_sp = rule.into == Some(model.abi.registers.stack_pointer);
        Ok(Self {
            question,
            registers,
            steps,
            about,
            is_about_sp: about == About::StackPointer || names_sp && is_open(model, rule)?,
            stack_pointer: vec![],
            choice,
            constants,
            numbers: BTreeMap::new(),
            held: vec![],
            written: HashMap::new(),
            instructions: vec![],
            linked: vec![],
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

    fn prove(mut self, budget: &Budget) -> Result<(), Failure> {
        let pattern = self.start()?;
        for linked in &self.linked {
            self.fits_always(linked, budget)?;
        }
        let mut after = self.execute()?;
        self.question
            .read_steps(Some((&mut after, &self.written)))?;
        if self.about == About::StackPointer {
            let is_safe = is_safe(self.question.model, &self.stack_pointer);
            // This is not about what the pattern calculates, so steps in between say nothing.
            let calculated = Calculated::default();
            return self.show(
                after,
                vec![is_safe],
                calculated,
                &pattern.has_result,
                budget,
            );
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
        let defined = &pattern.has_result;
        let mut calculated = match pattern.meaning {
            Meaning::Value(value) => {
                let result = self.result(&mut after)?;
                let same = |value| Ok(implies(defined, equal(result.clone(), value)));
                self.question.calculated(&value, defined, false, same)?
            }
            Meaning::Store { address, value } => {
                // `accesses` shows that this is the only store.
                let bytes = value.expr_width().expect("a store has a width") / 8;
                let stored = after.memory(&address, bytes)?;
                let same = |value| Ok(implies(defined, equal(stored.clone(), value)));
                self.question.calculated(&value, defined, false, same)?
            }
            Meaning::Branch(condition) => {
                let same = |condition| self.jumps(&mut after, condition);
                self.question
                    .calculated(&condition, &bool_const(true), true, same)?
            }
        };
        calculated
            .later
            .push(self.keeps_memory(&mut after, &stores)?);
        self.show(after, parts, calculated, defined, budget)
    }

    /// Shows that the linker accepts every address of a symbol, before anything assumes it.
    /// The program chooses the symbol, so a rule that only works for low addresses would
    /// make programs that do not link.
    fn fits_always(&self, linked: &Linked, budget: &Budget) -> Result<(), Failure> {
        let Linked {
            symbol,
            instruction,
            own,
            fits,
        } = linked;
        let place = format!("of `@{symbol}` in instruction {}", instruction + 1);
        match self.question.always(own, fits, budget)? {
            Verdict::Proved => Ok(()),
            Verdict::Refuted(example) => {
                let address = self.question.address_in(symbol, &example)?;
                Err(Failure::Wrong(format!(
                    "the linker does not accept every address {place}, for example \
                     {address:#x}. A rule for the address of a symbol has to work for every \
                     32-bit address"
                )))
            }
            Verdict::Unknown { reason, .. } => {
                let place = format!(" (whether the linker accepts every address {place})");
                Err(Failure::Unknown(open(reason, budget.limit, &place)))
            }
            verdict @ (Verdict::Contradiction | Verdict::Broken { .. }) => Err(Failure::Error(
                format!("the prover has a mistake: an address alone has {verdict:?}"),
            )),
        }
    }

    fn code(&self) -> Code<'_> {
        Code {
            about: self.about,
            choice: self.choice,
            constants: self.constants,
            steps: self.steps,
            numbers: &self.numbers,
            instructions: &self.instructions,
        }
    }

    fn show(
        &self,
        after: Sequence,
        parts: Vec<Expr>,
        calculated: Calculated,
        has_result: &Expr,
        budget: &Budget,
    ) -> Result<(), Failure> {
        let case = |calculate: Calculate| self.code().case(&self.question, calculate);
        self.question
            .show(Some(after), parts, calculated, has_result, budget, case)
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
        let mut constants: BTreeMap<_, _> = registers.constants().collect();
        if let Constants::LeftOut = self.constants {
            constants.clear();
        }
        for (name, candidates) in registers.classes() {
            // The state before the rule has their numbers, so the operand has it too.
            let constants = constants.get(name).copied().unwrap_or_default();
            let selector = self.new_register(&[candidates, constants].concat())?;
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
        let registers = match self.choice {
            Choice::OneForEachValue => {
                let places = step.operands.iter().map(Operand::register);
                places.map(|place| Some(self.number_of(place?))).collect()
            }
            Choice::NewForEachInstruction => self.registers_of(step)?,
        };
        let mut instruction = Instruction {
            address,
            registers,
            operands: HashMap::new(),
            pool: None,
            forgotten: self.forgotten(index),
        };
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

    /// A new unknown value for each flag that the instruction does not read, or that no
    /// earlier one of the rule has written. Only if LLVM knows what each instruction reads
    /// and writes.
    ///
    /// The result of a correct rule does not depend on these values. But what LLVM knows
    /// comes from [`Step::implicit`], and so does the answer whether instructions stay
    /// together. If that is wrong, and the instruction reads a flag after all, LLVM can
    /// have changed it before. Then the rule must be right for every value of it. The
    /// value is new for each instruction, because the flag can change between any two.
    fn forgotten(&mut self, index: usize) -> Vec<(ArchitecturalRegister, Expr)> {
        if self.choice == Choice::OneForEachValue {
            return vec![];
        }
        let model = self.question.model;
        let is_changed = |step: &Step, flag| {
            let mut implicit = model.instructions[step.form].implicit.iter();
            implicit.any(|(register, access)| *register == flag && access.write != Write::Never)
        };
        let implicit = self.steps[index].implicit(model);
        let is_read = |flag| {
            let mut implicit = implicit.iter();
            implicit.any(|(register, access)| *register == flag && access.needs_old_value())
        };
        let earlier = &self.steps[..index];
        let is_known = |flag| is_read(flag) && earlier.iter().any(|step| is_changed(step, flag));
        let registers = model.machine.isa.registers.iter().copied();
        let flags = registers.filter(|register| is_flag(*register));
        // One with a value that never changes is like a number.
        let flags = flags.filter(|flag| model.abi.registers.constant(*flag).is_none());
        flags
            .filter(|flag| !is_known(*flag))
            .map(|flag| (flag, self.question.unknown(1)))
            .collect()
    }

    /// A new register for each operand of an instruction. LLVM looks at each one by
    /// itself, also if two of them read the same value. One that is read and written
    /// has a single register. One that names a fixed register stays there.
    fn registers_of(&mut self, step: &Step) -> Result<Vec<Option<Expr>>, Failure> {
        let model = self.question.model;
        let facts = &model.instructions[step.form];
        let sp = model.abi.registers.stack_pointer;
        let mut registers = vec![];
        let mut written = vec![];
        // Of the values among them.
        let mut results = vec![];
        for (operand, facts) in step.operands.iter().zip(&facts.operands) {
            let is_written = matches!(
                operand,
                Operand::Register {
                    output: Some(_),
                    ..
                }
            );
            let register = match operand.register() {
                None => None,
                Some(Place::Fixed(register)) => Some(number(*register)),
                Some(Place::Virtual(name)) => {
                    let mut classes = self.registers.classes();
                    let class = classes.find(|(known, _)| known == name);
                    let (_, class) = class.expect("every value has a class");
                    let named = facts.registers.iter().map(|(_, register)| *register);
                    let candidates = named.filter(|r| match is_written {
                        // The other question is only about results in the stack
                        // pointer.
                        true if self.about == About::StackPointer && name == RESULT => *r == sp,
                        // A result is in a register that LLVM does not allocate only
                        // if the class of the whole rule says so.
                        true => model.is_allocatable(*r) || class.contains(r),
                        // LLVM can read the stack pointer in place of a copy of it.
                        false => can_be_given(model, *r),
                    });
                    let mut candidates: Vec<_> = candidates.collect();
                    let constants = match is_written {
                        true => vec![],
                        false => self.constants_for(name, &facts.registers),
                    };
                    candidates.extend(constants.iter().map(|(register, _)| *register));
                    let register = self.new_register(&candidates)?;
                    for (constant_register, value) in constants {
                        // It is there only if it has the same value.
                        let is_there = same_number(&register, &number(constant_register));
                        let is_equal = equal(
                            self.question.values[name].clone(),
                            constant(value.into(), 32),
                        );
                        self.question.assume(implies(&is_there, is_equal));
                    }
                    Some(register)
                }
            };
            if is_written {
                written.extend(register.clone());
                if let Some(Place::Virtual(_)) = operand.register() {
                    results.extend(register.clone());
                }
            }
            registers.push(register);
        }
        // The compiler gives two operands that must differ, or that are both
        // written, different registers.
        let mut apart = vec![];
        for (index, a) in written.iter().enumerate() {
            apart.extend(written[index + 1..].iter().map(|b| [a.clone(), b.clone()]));
        }
        let distinct = &model.syntax.forms[step.form].distinct;
        let distinct = distinct
            .iter()
            .map(|pair| pair.map(|i| registers[i].clone()));
        apart.extend(distinct.filter_map(|[a, b]| Some([a?, b?])));
        // The same holds for a register that the instruction writes by itself.
        let implicit = facts.implicit.iter();
        for (register, _) in implicit.filter(|(_, access)| access.write != Write::Never) {
            apart.extend(results.iter().map(|a| [a.clone(), number(*register)]));
        }
        for [a, b] in apart {
            self.question.assume(negate(same_number(&a, &b)));
        }
        Ok(registers)
    }

    /// The registers that never change and that an instruction can read this value from,
    /// with their numbers. Only operands of the pattern can be there: LLVM has no copy to
    /// replace for a value that an instruction of the rule writes.
    fn constants_for(
        &self,
        name: &str,
        named: &[(i64, ArchitecturalRegister)],
    ) -> Vec<(ArchitecturalRegister, u32)> {
        match self.constants {
            Constants::Tried { .. } if self.question.values.contains_key(name) => {
                let is_named = |register| named.iter().any(|(_, r)| *r == register);
                let constants = never_changing(self.question.model);
                constants.filter(|(r, _)| is_named(*r)).collect()
            }
            _ => vec![],
        }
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
                // For a label, the linker reports an error otherwise. For the address of a
                // symbol, `fits_always` shows it first.
                if self.question.is_value(symbol) {
                    self.linked.push(Linked {
                        symbol: symbol.clone(),
                        instruction: self.instructions.len(),
                        own: own.clone(),
                        fits: relocated.fits.clone(),
                    });
                }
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
        let is_split = self.choice == Choice::NewForEachInstruction;

        // What the compiler puts where before the instruction.
        let mut placed = vec![];
        let mut changed = vec![];
        for (operand, register) in step.operands.iter().zip(&instruction.registers) {
            let (
                Operand::Register {
                    input: Some(input),
                    output,
                },
                Some(destination),
            ) = (operand, register)
            else {
                continue;
            };
            let is_copied = output.as_ref().is_some_and(|output| output != input);
            let held = self.held.iter().find(|(place, _)| place == input);
            let value = match (input, held) {
                // This includes registers that never change, such as a zero.
                _ if !is_split && is_copied => after.register(&self.number_of(input), 32)?,
                (_, Some((_, value))) => value.clone(),
                (Place::Fixed(register), None) if is_copied => {
                    self.question.before.register(&number(*register), 32)?
                }
                _ => continue,
            };
            if output.is_some() {
                changed.push((destination.clone(), value.clone()));
            }
            placed.push((destination.clone(), value));
        }
        if is_split {
            // Nothing is known about a register that only other instructions read.
            // LLVM can move those, or copy the value earlier, and then use the
            // register for something else.
            let implicit = step.implicit(model).into_iter();
            for (register, _) in implicit.filter(|(_, access)| access.needs_old_value()) {
                let place = Place::Fixed(register);
                let held = self.held.iter().find(|(known, _)| *known == place);
                placed.extend(held.map(|(_, value)| (number(register), value.clone())));
            }
            let forgotten = instruction.forgotten.iter();
            placed.extend(forgotten.map(|(flag, value)| (number(*flag), value.clone())));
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
        for (position, register) in instruction.registers.iter().enumerate() {
            operands.push(match register {
                None => instruction.operands[&position].clone(),
                Some(register) => self.register_bits(step, position, register)?,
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

        if !self.question.help.has_no_steps() {
            for (operand, register) in step.operands.iter().zip(&instruction.registers) {
                if let (
                    Operand::Register {
                        output: Some(Place::Virtual(name)),
                        ..
                    },
                    Some(register),
                ) = (operand, register)
                {
                    let value = after.register(register, 32)?;
                    self.written.insert(name.clone(), value);
                }
            }
        }
        if is_split {
            let outputs = step.operands.iter().zip(&instruction.registers);
            let outputs = outputs.filter_map(|(operand, register)| match operand {
                Operand::Register { output, .. } => Some((output.clone()?, register.clone()?, 32)),
                _ => None,
            });
            let implicit = facts.implicit.iter();
            let implicit = implicit
                .filter(|(_, access)| access.write != Write::Never)
                .map(|(register, _)| *register)
                .filter(|r| {
                    let is_result = self.question.rule.into == Some(*r);
                    is_flag(*r) || can_be_given(model, *r) || is_result
                });
            let implicit = implicit.map(|r| (Place::Fixed(r), number(r), r.width.into()));
            for (place, register, width) in outputs.chain(implicit) {
                let value = after.register(&register, width)?;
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

    /// The raw bits that name a register.
    fn register_bits(
        &self,
        step: &Step,
        position: usize,
        register: &Expr,
    ) -> Result<Expr, Failure> {
        let model = self.question.model;
        let operand = &model.syntax.forms[step.form].operands[position];
        let named = model.instructions[step.form].operands[position]
            .registers
            .iter();
        let named = named.map(|(value, register)| Ok((operand.encode(*value)?, *register)));
        let named: Vec<_> = named.collect::<Result<_, String>>()?;
        Ok(chosen_register(register, &named, operand.bits.len() as u16))
    }

    /// The numbers of all registers that LLVM knows an instruction to change: those
    /// of its operands, and those that the model lists. The last instruction of a
    /// branch also changes the PC.
    fn may_change(&self, index: usize) -> Vec<Expr> {
        let model = self.question.model;
        let step = &self.steps[index];
        let outputs = step
            .operands
            .iter()
            .zip(&self.instructions[index].registers);
        let outputs = outputs.filter_map(|(operand, register)| match operand {
            Operand::Register {
                output: Some(_), ..
            } => register.clone(),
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

/// The instructions of a rule and their registers, as an example of the solver needs
/// them.
struct Code<'c> {
    about: About,
    choice: Choice,
    constants: Constants<'c>,
    steps: &'c [Step],
    /// See [`Run::numbers`].
    numbers: &'c BTreeMap<String, Expr>,
    instructions: &'c [Instruction],
}

impl Code<'_> {
    /// The inputs of an example of the solver, without the state.
    fn case(&self, question: &Question, calculate: Calculate) -> Result<Case, String> {
        let mut case = question.case(calculate)?;
        case.about = self.about;
        case.registers = self.chosen(question.model, calculate)?;
        let placements = self.instructions.iter();
        let placements = placements.map(|one| {
            let pool = one.pool.as_ref().map(calculate);
            let flags = one.forgotten.iter();
            let flags = flags.map(|(flag, value)| Ok((*flag, calculate(value)? != 0)));
            Ok(Placement {
                address: calculate(&one.address)?,
                pool: pool.transpose()?,
                flags: flags.collect::<Result<_, String>>()?,
            })
        });
        case.placements = placements.collect::<Result<_, String>>()?;
        Ok(case)
    }

    /// The registers in an example of the solver.
    fn chosen(&self, model: &TargetModel, calculate: Calculate) -> Result<Chosen, String> {
        let find = |register: &Expr| {
            let number = calculate(register)?;
            let constants = never_changing(model).map(|(register, _)| register);
            let register = given(model)
                .chain(constants)
                .find(|r| u32::from(r.identifier) == number);
            register.ok_or("a counterexample has a wrong register".to_owned())
        };
        let blame = |value: &str, register: ArchitecturalRegister| {
            if let Constants::Tried { blamed } = self.constants
                && let Some(role) = model.abi.registers.get(register)
                && model.abi.registers.constant(register).is_some()
            {
                let text = format!("`${value}` in `{}`", role.name);
                blamed.borrow_mut().insert(text);
            }
        };
        if self.choice == Choice::OneForEachValue {
            let numbers = self.numbers.iter();
            let assignment = numbers.map(|(name, number)| Ok((name.clone(), find(number)?)));
            let assignment: BTreeMap<_, _> = assignment.collect::<Result<_, String>>()?;
            for (name, register) in &assignment {
                blame(name, *register);
            }
            return Ok(Chosen::ForEachValue(assignment));
        }
        let steps = self.steps.iter().zip(self.instructions);
        let registers = steps.map(|(step, instruction)| {
            let operands = step.operands.iter().zip(&instruction.registers);
            let registers = operands.map(|(operand, number)| match (operand.register(), number) {
                (Some(Place::Fixed(register)), _) => Ok(Some(*register)),
                (Some(Place::Virtual(name)), Some(number)) => {
                    let register = find(number)?;
                    blame(name, register);
                    Ok(Some(register))
                }
                _ => Ok(None),
            });
            registers.collect()
        });
        let registers = registers.collect::<Result<_, String>>()?;
        Ok(Chosen::ForEachOperand(registers))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use isa_abi::Abi;
    use isa_spec::{
        instruction_semantics::{
            Effect, Expr, Register, add, and_expr, constant, derived_value, fixed_register,
            not_expr, read_register, read_register_field, register_field, zero_extend,
        },
        machine::Machine,
    };
    use rules::{Action, RuleSet};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(60);

    fn with_effects(
        (mut machine, abi): (Machine, Abi),
        name: &str,
        effects: Vec<Effect>,
    ) -> (Machine, Abi) {
        let mut instructions = machine.isa.instructions.iter_mut();
        instructions.find(|i| i.name == name).unwrap().effects = effects;
        (machine, abi)
    }

    /// toymin, where `add` does this.
    fn with_add(effects: Vec<Effect>) -> (Machine, Abi) {
        let toymin = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        with_effects(toymin, "add", effects)
    }

    fn write(field: &str, value: Expr) -> Effect {
        Effect::write_register(register_field(field), value)
    }

    fn form(model: &TargetModel, name: &str) -> usize {
        let mut forms = model.syntax.forms.iter();
        forms.position(|form| form.form.name == name).unwrap()
    }

    /// A register of toymin.
    fn named(name: &str) -> ArchitecturalRegister {
        let abi = toy_isas::toymin::abi();
        let mut roles = abi.registers.roles.iter();
        roles.find(|role| role.name == name).unwrap().register
    }

    fn read(place: &Place) -> Operand {
        Operand::Register {
            input: Some(place.clone()),
            output: None,
        }
    }

    /// The rule for this pattern whose only step is `ADD`. The rule check can refuse it, and
    /// so can the reader, so another instruction is there first.
    fn rule_with_add(model: &TargetModel, pattern: &str, operands: [Operand; 3]) -> Rule {
        let text = format!("select wrong\n {pattern}");
        let mut rule = RuleSet::parse(model, &text).unwrap().rules.remove(0);
        rule.action = Action::Select(vec![Step {
            form: form(model, "ADD"),
            operands: operands.into(),
        }]);
        rule
    }

    fn ask(model: &TargetModel, rule: &Rule) -> Result<(), Failure> {
        let budget = Budget::new(None, LIMIT);
        prove(
            model,
            rule,
            rule.steps(),
            About::Rule,
            &Help::default(),
            &budget,
        )
    }

    /// The prover refuses them by itself, even if the rule check misses them.
    #[test]
    fn two_values_in_one_register() {
        let [rd, ra, rb] = ["rd", "ra", "rb"].map(|field| read_register_field(field, 32));
        let r5 = || fixed_register(Register(5), 4);
        let in_place = write("rd", add(add(rd.clone(), ra.clone()), rb.clone()));
        let is_0 = equal(rb.clone(), constant(0, 32));

        // What `add` does, and its operands.
        let [a, b, c, new] = ["a", "b", "c", "t"].map(|name| Place::Virtual(name.into()));
        let fixed = Place::Fixed(named("r5"));
        let replace = |old: &Place, new: &Place| Operand::Register {
            input: Some(old.clone()),
            output: Some(new.clone()),
        };
        let cases = [
            // Another operand reads it.
            (
                vec![in_place.clone()],
                [replace(&a, &fixed), read(&fixed), read(&b)],
                "which `ra` reads",
            ),
            // The instruction reads it by itself, or only sometimes writes it.
            (
                vec![write(
                    "rd",
                    add(
                        add(rd.clone(), ra.clone()),
                        add(rb.clone(), read_register(r5(), 32)),
                    ),
                )],
                [replace(&a, &fixed), read(&b), read(&c)],
                "without an operand for it",
            ),
            (
                vec![
                    in_place.clone(),
                    Effect::write_register_if(is_0, r5(), constant(0, 32)),
                ],
                [replace(&a, &fixed), read(&b), read(&c)],
                "without an operand for it",
            ),
            // An operand reads it and leaves another value in another register.
            (
                vec![in_place.clone(), write("ra", add(ra.clone(), rb.clone()))],
                [replace(&a, &fixed), replace(&fixed, &new), read(&c)],
                "which `ra` reads",
            ),
            // Two operands replace it.
            (
                vec![in_place, write("ra", add(ra, rb))],
                [replace(&a, &fixed), replace(&b, &fixed), read(&c)],
                "different values",
            ),
        ];
        for (effects, operands, reason) in cases {
            let (machine, abi) = with_add(effects);
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let pattern = "(add (add (add $a $b) $c) r5) -> r5\n ORI rd=r5 ra=$a imm=0";
            let rule = rule_with_add(&model, pattern, operands);
            let error = rules::check(&model, &rule).expect_err("no rule may do this");
            assert!(error.contains(reason), "{error}");
            let Err(Failure::Unsupported(reason)) = ask(&model, &rule) else {
                panic!(
                    "the prover must refuse {operands:?}",
                    operands = rule.steps()
                );
            };
            assert!(reason.contains("two values in one register"), "{reason}");
        }
    }

    /// `$a + $b` in `r5`, with an `add` that also does `more`.
    fn sum_and(more: Option<Effect>) -> (Machine, Abi) {
        let [ra, rb] = ["ra", "rb"].map(|field| read_register_field(field, 32));
        with_add([write("rd", add(ra, rb))].into_iter().chain(more).collect())
    }

    /// The rule for it.
    fn sum(model: &TargetModel) -> Rule {
        let [a, b] = ["a", "b"].map(|name| read(&Place::Virtual(name.into())));
        let result = Operand::Register {
            input: None,
            output: Some(Place::Fixed(named("r5"))),
        };
        let pattern = "(add $a $b) -> r5\n ORI rd=r5 ra=$a imm=0";
        rule_with_add(model, pattern, [result, a, b])
    }

    /// Only a branch goes somewhere else. The rule check refuses all others too, and this
    /// does not rely on it.
    #[test]
    fn a_rule_for_a_value_does_not_jump() {
        let pc = number(toy_isas::toymin::machine().isa.pc);
        let jump = Effect::write_register(pc, constant(0x1000, 32));
        for (more, is_right) in [(None, true), (Some(jump), false)] {
            let (machine, abi) = sum_and(more);
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let rule = sum(&model);
            assert_eq!(rules::check(&model, &rule).is_ok(), is_right);
            match ask(&model, &rule) {
                Ok(()) => assert!(is_right, "the prover must refuse a jump"),
                Err(Failure::Wrong(example)) => {
                    assert!(!is_right, "{example}");
                    assert!(example.contains("it changed the PC"), "{example}");
                }
                Err(failure) => panic!("{}", failure.text()),
            }
        }
    }

    /// [`Run::keeps_registers`] finds a register that is missing in the lists of the model,
    /// also without [`Run::writes`].
    #[test]
    fn registers_are_kept_without_a_list_of_writes() {
        let r6 = Effect::write_register(number(named("r6")), constant(0, 32));
        // Here, `add` also writes the flags, which have 1 bit.
        let toyflags = (toy_isas::toyflags::machine(), toy_isas::toyflags::abi());
        for ((machine, abi), changed) in [
            (sum_and(None), None),
            (sum_and(Some(r6)), Some("it changed r6")),
            (toyflags, Some("it changed flag_z")),
        ] {
            let mut model = TargetModel::derive(&machine, &abi).unwrap();
            let add = form(&model, "ADD");
            // Now, nobody knows what it writes besides its operand.
            assert_eq!(
                model.instructions[add].implicit.is_empty(),
                changed.is_none()
            );
            model.instructions[add].implicit.clear();
            let rule = sum(&model);
            let (semantics, help) = (Semantics::new(&model), Help::default());
            let registers = About::Rule.registers(&model, &rule).unwrap();
            let question = Question::new(&model, &semantics, &rule, &help);
            let mut run = Run::new(
                question.ok().unwrap(),
                rule.steps(),
                &registers,
                About::Rule,
                Choice::OneForEachValue,
                Constants::LeftOut,
            )
            .ok()
            .unwrap();
            let pattern = run.start().ok().unwrap();
            let mut after = run.execute().ok().unwrap();
            let kept = run.keeps_registers(&mut after).ok().unwrap();
            let budget = Budget::new(None, LIMIT);
            let (nothing, defined) = (Calculated::default(), &pattern.has_result);
            match run.show(after, kept, nothing, defined, &budget) {
                Ok(()) => assert_eq!(changed, None),
                Err(Failure::Wrong(example)) => {
                    assert!(example.contains(changed.expect(&example)), "{example}");
                }
                Err(failure) => panic!("{}", failure.text()),
            }
        }
    }

    /// The compiler copies a register that never changes, and the copy has its value. In the
    /// stack pointer, this value is one more step.
    #[test]
    fn a_copy_of_a_register_that_never_changes() {
        let [rd, a, b] = ["rd", "rs1", "rs2"].map(|field| read_register_field(field, 32));
        let is_written = not_expr(equal(register_field("rd"), constant(0, 5)));
        let sum = add(rd, add(a, b));
        let in_place = Effect::write_register_if(is_written, register_field("rd"), sum);
        let riscv = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let (machine, abi) = with_effects(riscv, "xor", vec![in_place]);
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for (pattern, result, mistake) in [
            ("(add $a $b)", "$dst", None),
            ("(add (add $a $b) 1)", "$dst", Some("instead of")),
            ("(add $a $b) -> sp", "sp", Some("in unsafe steps")),
        ] {
            let text = format!("select copy\n {pattern}\n XOR rd=x0 -> {result} rs1=$a rs2=$b");
            let rule = RuleSet::parse(&model, &text).unwrap().rules.remove(0);
            match ask(&model, &rule) {
                Ok(()) => assert_eq!(mistake, None, "{text}"),
                Err(Failure::Wrong(example)) => {
                    assert!(example.contains(mistake.expect(&example)), "{example}");
                }
                Err(failure) => panic!("{}", failure.text()),
            }
        }
    }

    /// Only an access of the whole word, at its address, is one to the word near the code.
    #[test]
    fn a_word_near_the_code_has_four_bytes() {
        let address = || derived_value("addr");
        let half = zero_extend(read_memory(address(), 16), 32);
        // The word after it does not change the value.
        let next = read_memory(add(address(), constant(4, 32)), 32);
        let both = add(read_memory(address(), 32), and_expr(next, constant(0, 32)));
        let toyshort = || (toy_isas::toyshort::machine(), toy_isas::toyshort::abi());
        let changed = |value| with_effects(toyshort(), "ldpc", vec![write("rd", value)]);
        let (machine, abi) = toyshort();
        let right = TargetModel::derive(&machine, &abi).unwrap();
        for ((machine, abi), mistake) in [
            (toyshort(), None),
            (changed(half), Some("it loads something else")),
            // Running the example stops at the second address.
            (changed(both), Some("unmapped")),
        ] {
            let mut model = TargetModel::derive(&machine, &abi).unwrap();
            let load = form(&model, "LDPC");
            // The list of the model is wrong, so the rule check finds nothing.
            model.instructions[load].memory = right.instructions[load].memory.clone();
            let text = "select half\n (value #c)\n if c >= 0 && c < 65536\n \
                        LDPC rd=$dst target=pool(c)";
            let rule = RuleSet::parse(&model, text).unwrap().rules.remove(0);
            rules::check(&model, &rule).unwrap();
            match ask(&model, &rule) {
                Ok(()) => assert_eq!(mistake, None),
                Err(Failure::Wrong(example)) => {
                    assert!(example.contains(mistake.expect(&example)), "{example}");
                }
                Err(failure) => panic!("{}", failure.text()),
            }
        }
    }
}
