//! What the trial needs to know about one ISA, and one program of the random search.
use std::collections::HashMap;

use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{TargetModel, Write, sequence::Semantics};
use rules::{
    Action, Node, Operand, Place, RESULT, Rule, Step,
    cost::least_cycles,
    number::{Constants, Number},
    select::operand_value,
};
use search::{
    code::{Code, LANES, Lanes, Memory},
    instructions::{Position, kind},
    numbers::{literals, templates},
    pattern::Kind,
    trial::ADDRESS,
};

/// The most operands of an instruction that a program can use.
pub const OPERANDS: usize = 6;
/// Values that a program can keep besides those of the pattern.
pub const SPARE: usize = 5;

/// A place for a value. The first are the pattern's registers, then spare ones, then
/// the registers that instructions use without an operand, such as flags, and at the
/// end the registers that never change.
pub type Cell = u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Register {
        read: Cell,
        write: Cell,
    },
    /// The bits of a fixed number.
    Raw(u32),
    /// One of the numbers of the operand that are calculated from constants.
    Calculated(u16),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Instruction {
    /// Index in [`Machine::forms`].
    pub form: u16,
    pub fields: [Field; OPERANDS],
}

pub type Program = Vec<Option<Instruction>>;

pub enum Part {
    Register {
        reads: bool,
        writes: bool,
        slot: usize,
        target: ArchitecturalRegister,
    },
    Number {
        input: usize,
        bits: u32,
        raws: Vec<u32>,
        /// Numbers from constants, with the raw value for each input.
        calculated: Vec<(Operand, Vec<Lanes>)>,
    },
}

pub struct Form {
    pub form: usize,
    pub code: Code,
    pub parts: Vec<Part>,
    /// Registers without an operand: the cell, where the value goes in, and if it is
    /// read and written.
    pub implicit: Vec<(Cell, usize, ArchitecturalRegister, bool, bool)>,
    pub cycles: u32,
}

pub struct Machine<'m> {
    pub model: &'m TargetModel<'m>,
    pub forms: Vec<Form>,
    /// Forms whose operands are of the same kinds.
    pub alike: Vec<Vec<u16>>,
    pub inputs: usize,
    /// Cells that an operand can name and write.
    pub named: usize,
    pub implicit: Vec<ArchitecturalRegister>,
    pub fixed: Vec<(ArchitecturalRegister, u32)>,
    /// Forms that cannot run here, with the reason.
    pub skipped: Vec<(String, String)>,
}

impl<'m> Machine<'m> {
    /// `wanted` are instructions with numbers that the search starts from.
    pub fn new(
        model: &'m TargetModel<'m>,
        is_load: bool,
        registers: usize,
        constants: &[String],
        wanted: &[Step],
    ) -> Result<Self, String> {
        let semantics = Semantics::new(model);
        let mut machine = Self {
            model,
            forms: vec![],
            alike: vec![],
            inputs: registers,
            named: registers + SPARE,
            implicit: vec![],
            fixed: vec![],
            skipped: vec![],
        };
        for register in &model.machine.isa.registers {
            if let Some(value) = model.abi.registers.constant(*register) {
                machine.fixed.push((*register, value));
            }
        }
        let mut usable = vec![];
        for form in 0..model.syntax.forms.len() {
            let found = kind(model, form, Position::SecondOfTwo)?;
            let is_needed = found == Some(Kind::Value) || is_load && found == Some(Kind::Load);
            if !is_needed || model.syntax.forms[form].operands.len() > OPERANDS {
                continue;
            }
            for (register, _) in &model.instructions[form].implicit {
                let is_fixed = machine.fixed.iter().any(|(known, _)| known == register);
                if !is_fixed && !machine.implicit.contains(register) {
                    machine.implicit.push(*register);
                }
            }
            usable.push(form);
        }
        let mut kinds: HashMap<Vec<(bool, bool, u32)>, Vec<u16>> = HashMap::new();
        for form in usable {
            match machine.form(&semantics, form, constants, wanted) {
                Ok(ready) => {
                    let signature = ready.parts.iter().map(|part| match part {
                        Part::Register { reads, writes, .. } => (*reads, *writes, 0),
                        Part::Number { bits, .. } => (false, false, *bits),
                    });
                    let alike = kinds.entry(signature.collect()).or_default();
                    alike.push(machine.forms.len() as u16);
                    machine.forms.push(ready);
                }
                Err(reason) => {
                    let name = model.syntax.forms[form].form.name.to_string();
                    machine.skipped.push((name, reason));
                }
            }
        }
        machine.alike = vec![vec![]; machine.forms.len()];
        for same in kinds.into_values() {
            for form in &same {
                machine.alike[usize::from(*form)] = same.clone();
            }
        }
        Ok(machine)
    }

    pub fn cells(&self) -> usize {
        self.named + self.implicit.len() + self.fixed.len()
    }

    fn fixed_cell(&self, register: ArchitecturalRegister) -> Option<Cell> {
        let index = self
            .fixed
            .iter()
            .position(|(known, _)| *known == register)?;
        Some((self.named + self.implicit.len() + index) as Cell)
    }

    fn form(
        &self,
        semantics: &Semantics,
        form: usize,
        constants: &[String],
        wanted: &[Step],
    ) -> Result<Form, String> {
        let model = self.model;
        let facts = &model.instructions[form];
        let resolved = &model.syntax.forms[form].operands;
        let mut registers = vec![];
        for (facts, operand) in facts.operands.iter().zip(resolved) {
            registers.push(if operand.operand.kind == OperandKind::Register {
                let mut named = facts.registers.iter().map(|(_, register)| *register);
                let free =
                    named.find(|r| model.is_allocatable(*r) && !registers.contains(&Some(*r)));
                Some(free.ok_or("too few registers")?)
            } else {
                None
            });
        }
        let mut code = Code::new(semantics, model, form, &registers)?;
        for (register, value) in &self.fixed {
            let input = code.register(*register);
            *code.input(input) = [(*value).into(); LANES];
        }
        let pc = code.register(model.machine.isa.pc);
        *code.input(pc) = [ADDRESS.into(); LANES];
        let mut parts = vec![];
        for (index, register) in registers.iter().enumerate() {
            let access = &facts.operands[index].access;
            if let Some(register) = register {
                parts.push(Part::Register {
                    reads: access.needs_old_value(),
                    writes: access.write != Write::Never,
                    slot: code.register(*register),
                    target: *register,
                });
                continue;
            }
            let operand = &resolved[index];
            let is_named = matches!(operand.operand.kind, OperandKind::Names(_));
            let mut calculated: Vec<Operand> = vec![];
            for constant in constants {
                for template in templates(constant, operand) {
                    calculated.push(match is_named {
                        true => Operand::Named(template.number),
                        false => Operand::Number(template.number),
                    });
                }
            }
            let own = wanted.iter().filter(|step| step.form == form);
            calculated.extend(own.map(|step| step.operands[index].clone()));
            calculated.dedup();
            calculated.retain(|operand| {
                matches!(operand, Operand::Named(_))
                    || matches!(operand, Operand::Number(number) if number.has_constants())
            });
            let bits = operand.bits.len() as u32;
            if bits > 32 {
                return Err("a number with more than 32 bits".into());
            }
            let mut raws: Vec<u32> = vec![];
            for literal in literals(operand) {
                raws.push(operand.encode(literal)? as u32);
            }
            // Halves of masks, and distances to the left on an ISA that shifts so.
            if bits > 5 && !is_named {
                let more = (-32..=32).chain([0x5555, 0x3333, 0x0f0f, 0x00ff, 0xff00, 0xaaaa]);
                raws.extend(
                    more.filter_map(|n| operand.encode(n).ok())
                        .map(|raw| raw as u32),
                );
            }
            raws.sort_unstable();
            raws.dedup();
            parts.push(Part::Number {
                input: code.field(index).ok_or("an operand without a field")?,
                bits,
                raws,
                calculated: calculated
                    .into_iter()
                    .map(|operand| (operand, vec![]))
                    .collect(),
            });
        }
        let mut implicit = vec![];
        for (register, access) in &facts.implicit {
            let position = self.implicit.iter().position(|known| known == register);
            let Some(position) = position else { continue };
            let cell = (self.named + position) as Cell;
            let slot = code.register(*register);
            let writes = access.write != Write::Never;
            implicit.push((cell, slot, *register, access.needs_old_value(), writes));
        }
        Ok(Form {
            form,
            code,
            parts,
            implicit,
            cycles: least_cycles(model, form),
        })
    }

    /// Calculates the operands with constants for new inputs. An operand that cannot
    /// hold the number gets a value that [`Self::run`] refuses.
    pub fn add_batch(&mut self, constants: &[Constants]) -> Result<(), String> {
        for form in &mut self.forms {
            for (index, part) in form.parts.iter_mut().enumerate() {
                let Part::Number { calculated, .. } = part else {
                    continue;
                };
                let operand = &self.model.syntax.forms[form.form].operands[index];
                for (number, batches) in calculated {
                    let mut lanes = [u64::MAX; LANES];
                    for (lane, constants) in lanes.iter_mut().zip(constants) {
                        let value = operand_value(self.model, form.form, index, number, constants)?;
                        if let Some(value) = value {
                            *lane = operand.encode(value).map_or(u64::MAX, |raw| raw);
                        }
                    }
                    batches.push(lanes);
                }
            }
        }
        Ok(())
    }

    pub fn remove_batch(&mut self) {
        for part in self.forms.iter_mut().flat_map(|form| &mut form.parts) {
            if let Part::Number { calculated, .. } = part {
                for (_, batches) in calculated {
                    batches.pop();
                }
            }
        }
    }

    /// Runs one instruction for the inputs of a batch. Returns the number of inputs for
    /// which it does something undefined, or `None` if there is no such instruction.
    pub fn run(
        &mut self,
        instruction: &Instruction,
        batch: usize,
        cells: &mut [Lanes],
    ) -> Option<u32> {
        let form = &mut self.forms[usize::from(instruction.form)];
        for (part, field) in form.parts.iter().zip(&instruction.fields) {
            match (part, field) {
                (
                    Part::Register {
                        reads: true, slot, ..
                    },
                    Field::Register { read, .. },
                ) => {
                    *form.code.input(*slot) = cells[usize::from(*read)];
                }
                (Part::Number { input, .. }, Field::Raw(raw)) => {
                    *form.code.input(*input) = [u64::from(*raw); LANES];
                }
                (
                    Part::Number {
                        input, calculated, ..
                    },
                    Field::Calculated(index),
                ) => {
                    let lanes = &calculated[usize::from(*index)].1[batch];
                    if lanes.contains(&u64::MAX) {
                        return None;
                    }
                    *form.code.input(*input) = *lanes;
                }
                _ => {}
            }
        }
        for (cell, slot, _, reads, _) in &form.implicit {
            if *reads {
                *form.code.input(*slot) = cells[usize::from(*cell)];
            }
        }
        form.code.run(LANES, Memory::Any);
        let mut undefined = 0;
        for lane in 0..LANES {
            if !form.code.is_encodable(lane) {
                return None;
            }
            undefined += u32::from(!form.code.is_defined(lane));
        }
        // All values are read before the first is written.
        for (part, field) in form.parts.iter().zip(&instruction.fields) {
            let (
                Part::Register {
                    reads,
                    writes: true,
                    target,
                    ..
                },
                Field::Register { read, write },
            ) = (part, field)
            else {
                continue;
            };
            let old = if *reads {
                cells[usize::from(*read)]
            } else {
                [0; LANES]
            };
            if usize::from(*write) < self.named {
                cells[usize::from(*write)] = std::array::from_fn(|lane| {
                    form.code
                        .written(*target, lane)
                        .map_or(old[lane], u64::from)
                });
            }
        }
        for (cell, _, register, _, writes) in &form.implicit {
            if *writes {
                for lane in 0..LANES {
                    if let Some(value) = form.code.written(*register, lane) {
                        cells[usize::from(*cell)][lane] = value.into();
                    }
                }
            }
        }
        Some(undefined)
    }

    /// The cells that an instruction reads and writes, one bit for each. A flag that
    /// it writes only sometimes counts as read, too.
    pub fn uses(&self, instruction: &Instruction) -> (u64, u64) {
        let form = &self.forms[usize::from(instruction.form)];
        let (mut reads, mut writes) = (0, 0);
        for (part, field) in form.parts.iter().zip(&instruction.fields) {
            if let (
                Part::Register {
                    reads: r,
                    writes: w,
                    ..
                },
                Field::Register { read, write },
            ) = (part, field)
            {
                reads |= u64::from(*r) << read;
                writes |= u64::from(*w) << write;
            }
        }
        for (cell, _, _, r, w) in &form.implicit {
            reads |= u64::from(*r) << cell;
            writes |= u64::from(*w) << cell;
        }
        (reads, writes)
    }

    /// The instructions that the value in a cell depends on, the cells that they need
    /// at the start, and their cycles.
    pub fn live(&self, program: &Program, result: usize) -> (u64, u64, u32) {
        let (mut needed, mut live, mut cycles) = (1u64 << result, 0u64, 0);
        for (index, instruction) in program.iter().enumerate().rev() {
            let Some(instruction) = instruction else {
                continue;
            };
            let (reads, writes) = self.uses(instruction);
            if writes & needed != 0 {
                needed = needed & !writes | reads;
                live |= 1 << index;
                cycles += self.forms[usize::from(instruction.form)].cycles;
            }
        }
        (live, needed, cycles)
    }

    /// The cells that have a known value at the start.
    pub fn known(&self) -> u64 {
        let first_fixed = self.named + self.implicit.len();
        (1 << self.inputs) - 1 | ((1 << self.fixed.len()) - 1) << first_fixed
    }

    /// The rule for a program, where every value has a name of its own.
    pub fn rule(
        &self,
        program: &Program,
        result: usize,
        original: &Rule,
        names: &[String],
    ) -> Rule {
        let (live, ..) = self.live(program, result);
        let mut places: Vec<Option<Place>> = vec![None; self.cells()];
        for (index, name) in names.iter().enumerate() {
            places[index] = Some(Place::Virtual(name.clone()));
        }
        for (index, (register, _)) in self.fixed.iter().enumerate() {
            places[self.named + self.implicit.len() + index] = Some(Place::Fixed(*register));
        }
        // Which instruction leaves the result.
        let lives = || (0..program.len()).filter(|i| live >> i & 1 == 1);
        let last = lives()
            .filter(|i| self.uses(&program[*i].expect("live")).1 >> result & 1 == 1)
            .last();
        let mut count = 0;
        let mut steps = vec![];
        for index in lives() {
            let instruction = program[index].expect("live");
            let form = &self.forms[usize::from(instruction.form)];
            let mut written = vec![];
            let mut operands = vec![];
            for (position, (part, field)) in form.parts.iter().zip(&instruction.fields).enumerate()
            {
                let resolved = &self.model.syntax.forms[form.form].operands[position];
                operands.push(match (part, field) {
                    (Part::Register { reads, writes, .. }, Field::Register { read, write }) => {
                        let input = reads.then(|| places[usize::from(*read)].clone()).flatten();
                        let output = writes.then(|| {
                            let cell = usize::from(*write);
                            if cell >= self.named {
                                return places[cell].clone().expect("a fixed register");
                            }
                            count += 1;
                            let is_result = last == Some(index) && cell == result;
                            let name = if is_result {
                                RESULT.into()
                            } else {
                                format!("v{count}")
                            };
                            written.push((cell, Place::Virtual(name.clone())));
                            Place::Virtual(name)
                        });
                        Operand::Register { input, output }
                    }
                    (Part::Number { .. }, Field::Raw(raw)) => {
                        let value = resolved.decode((*raw).into()).expect("it was encodable");
                        Operand::Number(Number::Literal(value))
                    }
                    (Part::Number { calculated, .. }, Field::Calculated(index)) => {
                        calculated[usize::from(*index)].0.clone()
                    }
                    _ => unreachable!("fields fit the form"),
                });
            }
            for (cell, place) in written {
                places[cell] = Some(place);
            }
            steps.push(Step {
                form: form.form,
                operands,
            });
        }
        Rule {
            name: "found".into(),
            action: Action::Select(steps),
            moves_sp: None,
            ..original.clone()
        }
    }

    /// The program of a rule, to start from. An error names what it cannot have.
    pub fn program(&self, steps: &[Step], names: &[String]) -> Result<Program, String> {
        // The name in each cell. A cell is free again after the last use of its name.
        let mut cells: Vec<Option<String>> = names.iter().cloned().map(Some).collect();
        cells.resize(self.named, None);
        let place = |cells: &mut Vec<Option<String>>, place: &Place| -> Result<Cell, String> {
            let Place::Virtual(name) = place else {
                let Place::Fixed(register) = place else {
                    unreachable!()
                };
                return self
                    .fixed_cell(*register)
                    .ok_or("a certain register".into());
            };
            let known = cells.iter().position(|known| known.as_ref() == Some(name));
            let free = || cells.iter().position(Option::is_none);
            let cell = known.or_else(free).ok_or("too many values")?;
            cells[cell] = Some(name.clone());
            Ok(cell as Cell)
        };
        let is_read = |step: &Step, wanted: &str| {
            step.operands.iter().any(|operand| {
                matches!(operand, Operand::Register { input: Some(Place::Virtual(name)), .. } if name == wanted)
            })
        };
        let mut program = vec![];
        for (number, step) in steps.iter().enumerate() {
            let form = self.forms.iter().position(|form| form.form == step.form);
            let form = form.ok_or("an instruction that the trial does not have")?;
            let mut fields = [Field::Nothing; OPERANDS];
            for (index, (operand, part)) in step
                .operands
                .iter()
                .zip(&self.forms[form].parts)
                .enumerate()
            {
                fields[index] = match (operand, part) {
                    (Operand::Register { input, output }, _) => {
                        let read = input
                            .as_ref()
                            .map(|input| place(&mut cells, input))
                            .transpose()?;
                        let write = output
                            .as_ref()
                            .map(|output| place(&mut cells, output))
                            .transpose()?;
                        Field::Register {
                            read: read.unwrap_or(0),
                            write: write.unwrap_or(0),
                        }
                    }
                    (Operand::Number(number), Part::Number { .. }) if !number.has_constants() => {
                        let value = operand_value(
                            self.model,
                            step.form,
                            index,
                            operand,
                            &Constants::new(),
                        )?;
                        let resolved = &self.model.syntax.forms[step.form].operands[index];
                        Field::Raw(
                            resolved.encode(value.ok_or("a number that does not fit")?)? as u32
                        )
                    }
                    (_, Part::Number { calculated, .. }) => {
                        let found = calculated.iter().position(|(known, _)| known == operand);
                        Field::Calculated(found.ok_or("a symbol or other operand")? as u16)
                    }
                    _ => return Err("an operand of another kind".into()),
                };
            }
            program.push(Some(Instruction {
                form: form as u16,
                fields,
            }));
            for cell in &mut cells {
                let is_needed = |name: &String| {
                    name == RESULT || steps[number + 1..].iter().any(|step| is_read(step, name))
                };
                *cell = cell.take().filter(is_needed);
            }
        }
        Ok(program)
    }
}

/// The names of the pattern's registers and constants, in the order in which they come.
pub fn names(pattern: &Node) -> (Vec<String>, Vec<String>, bool) {
    let (mut registers, mut constants, mut is_simple) = (vec![], vec![], true);
    pattern.visit(&mut |node| match node {
        Node::Register(name) if !registers.contains(name) => registers.push(name.clone()),
        Node::Constant(name) if !constants.contains(name) => constants.push(name.clone()),
        Node::Fixed(_) | Node::Symbol(_) | Node::Label(_) => is_simple = false,
        _ => {}
    });
    (registers, constants, is_simple)
}
