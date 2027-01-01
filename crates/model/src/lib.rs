//! What the generators need to know about a target.
//!
//! Everything here is derived from the ISA specification, its syntax table and
//! the ABI. Generators read this and never look at instruction effects, so
//! that each fact is derived in one place.
mod accesses;
mod context;
mod display;
mod form;
mod idioms;
mod inputs;
mod instruction;
mod limits;
pub mod meaning;
pub mod processor;
mod products;
mod relocation;
pub mod sequence;
mod unknown;

/// Combines one-bit expressions, and leaves out parts that are constant.
pub mod conditions {
    pub use crate::{
        context::{all, any, both, either, negate},
        form::choose,
    };
}

/// Registers and addresses in expressions.
pub mod places {
    pub use crate::{
        context::{number, same_number, selector},
        form::offset,
        instruction::is_multiple,
    };
}

use std::time::Duration;

use isa_abi::Abi;
use isa_spec::{
    isa_specification::ArchitecturalRegister,
    machine::Machine,
    syntax::{AsmForm, ResolvedSyntax},
};

pub use accesses::{find_lost_access, refusal as lost_access};
pub use context::{QUESTION_LIMIT, hide_limit, no_answer};
pub use form::encodable;
pub use relocation::Relocated;

use crate::{context::Context, form::Form, idioms::Search, instruction::Facts};

/// Whether the effects in the ISA specification are all that the instruction does,
/// for all operands and states. If the manual leaves a case undefined, they may
/// not be relied on there. See [`Undefined`](isa_spec::isa_specification::Undefined).
pub fn does_only_its_effects(form: &AsmForm, facts: &InstructionModel) -> bool {
    form.side_effects.is_none() && facts.undefined.is_empty()
}

/// What an instruction does besides the effects in the ISA specification, after
/// "it has".
///
/// This is the only text of this reason, because a person or an LLM that writes
/// a rule must see it wherever it matters.
pub fn undescribed_effect(form: &AsmForm) -> Option<String> {
    let effect = form.side_effects.as_ref()?;
    Some(format!(
        "an effect that the ISA specification does not describe: it {effect}"
    ))
}

/// Refuses an instruction whose effects are not all in the ISA specification.
pub fn refuse_undescribed_effect(form: &AsmForm) -> Result<(), String> {
    undescribed_effect(form).map_or(Ok(()), |effect| {
        Err(format!(
            "`{}` cannot be used in a rule. It has {effect}. A proof would ignore this effect.",
            form.name
        ))
    })
}

/// For an operand that is the distance from the PC to a word that the
/// instruction loads, what the instruction adds to that.
pub fn pool_address(model: &TargetModel, form: usize, operand: usize) -> Option<i64> {
    let [memory] = &model.instructions[form].memory[..] else {
        return None;
    };
    let address = memory.address.as_ref()?;
    let is_pool = !memory.write
        && memory.bytes == 4
        && address.base == Base::Fixed(model.machine.isa.pc)
        && address.offset == Some(operand);
    is_pool.then_some(address.constant)
}

pub struct TargetModel<'a> {
    pub machine: &'a Machine,
    pub abi: &'a Abi,
    pub names: TargetNames,
    pub syntax: ResolvedSyntax<'a>,
    /// One for each assembly form, in the order of `syntax.forms`.
    pub instructions: Vec<InstructionModel>,
    pub idioms: Idioms,
    /// Bounds each question to the solver about the target or the work list.
    pub question_limit: Duration,
}

/// Names derived from [`Machine::name`]. `llvm/README.md` has the rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetNames {
    /// C++ identifier and directory name, such as `VBToymin`.
    pub id: String,
    /// Architecture in the target triple, such as `vbtoymin`.
    pub triple: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionModel {
    /// Size in bytes.
    pub size: u8,
    /// In the order of the form's operands.
    pub operands: Vec<OperandModel>,
    /// Registers accessed without an operand that names them, such as flags
    /// and link registers. Leaves out the PC and hard-wired registers.
    pub implicit: Vec<(ArchitecturalRegister, Access)>,
    /// Operands with names, and the values for which the instruction reads no flag,
    /// whatever the other operands are. Empty if it never reads one. Lanai's stores to
    /// the sum of two registers read the carry flag only if this operand is `addc` or
    /// `subb`.
    pub reads_no_flag: Vec<(usize, i64)>,
    /// Whether an effect reads the PC, unless an operand names it. What the
    /// instruction does then depends on its address.
    pub reads_pc: bool,
    /// The reasons of the cases that the manual leaves undefined. Leaves out
    /// those that cannot happen in this form, whatever its operands are.
    pub undefined: Vec<String>,
    pub memory: Vec<MemoryModel>,
    /// How the instruction changes the PC. `None` if it always continues with
    /// the next instruction. Leaves out writes through an operand that names
    /// the PC, which [`OperandModel::registers`] shows.
    pub transfer: Option<Transfer>,
    /// Instructions executed after this one before a transfer takes effect, if
    /// no operand names the PC as a destination.
    pub delay_slots: u8,
}

impl InstructionModel {
    /// Like [`Self::implicit`], for an instruction whose operands have these values. An
    /// operand without a known value is `None`, and then it can have any.
    pub fn implicit_with(
        &self,
        value: impl Fn(usize) -> Option<i64>,
    ) -> Vec<(ArchitecturalRegister, Access)> {
        let mut chosen = self.reads_no_flag.iter();
        let reads_no_flag = chosen.any(|(operand, known)| value(*operand) == Some(*known));
        let implicit = self.implicit.iter().map(|&(register, mut access)| {
            // A write that may not happen keeps the old value, so it reads it.
            let keeps_value = access.write == Write::Sometimes;
            access.read &= !reads_no_flag || !is_flag(register) || keeps_value;
            (register, access)
        });
        implicit.filter(|(_, a)| *a != Access::default()).collect()
    }

    /// Whether it reads a flag for any values of its operands.
    pub fn can_read_flag(&self) -> bool {
        let mut implicit = self.implicit.iter();
        implicit.any(|(register, access)| is_flag(*register) && access.read)
    }
}

/// A flag has one bit.
pub fn is_flag(register: ArchitecturalRegister) -> bool {
    register.width == 1
}

/// What an instruction does to a register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub read: bool,
    pub write: Write,
}

impl Access {
    /// Whether the result depends on the register's old value. A register that
    /// may keep its old value depends on it.
    pub fn needs_old_value(self) -> bool {
        self.read || self.write == Write::Sometimes
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Write {
    #[default]
    Never,
    /// The register may keep its old value, as in a conditional move. The old
    /// value is then an input, even if `read` is false.
    Sometimes,
    Always,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperandModel {
    /// Registers that a register operand can name, by operand value. For a
    /// register list, by bit number. Empty for other operands.
    pub registers: Vec<(i64, ArchitecturalRegister)>,
    /// Access to the named register, or to each one in a register list. It is
    /// the union over all operand values, except for hard-wired registers. The
    /// write is `Always` if any effect writes the register.
    pub access: Access,
    /// Indexes in `abi.elf.relocations` of those that patch exactly the bits
    /// of this operand. In a label they put the whole value. In an immediate it
    /// can be any part, such as the upper half, which the patches show, but not
    /// bits below its [low zeros](isa_spec::syntax::Operand::low_zeros). An
    /// operand that always has the same value has none.
    pub relocations: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryModel {
    pub write: bool,
    pub bytes: u8,
    /// Whether every execution makes this access. The exception is a load into
    /// a hard-wired register, which may be left out.
    pub definite: bool,
    /// `None` if the address is not a base register plus an offset.
    pub address: Option<Address>,
}

/// `base + offset + constant`, or minus the offset where the operand is
/// negative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub base: Base,
    /// Index of the immediate operand whose value is added.
    pub offset: Option<usize>,
    pub constant: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// Index of a register operand.
    Operand(usize),
    Fixed(ArchitecturalRegister),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub target: Destination,
    pub conditional: bool,
    /// Where the address after the instruction and its delay slots is written.
    /// Each slot counts as one [`Idioms::nop`].
    pub link: Option<Base>,
    /// For a conditional transfer, the index of the form that transfers in
    /// exactly the other cases, given the same operands and state. Proved with
    /// Z3 for all operand values.
    pub inverse: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// Index of a PC-relative operand.
    Label(usize),
    /// Index of an immediate operand that is the target's address.
    Absolute(usize),
    /// A register's value plus an offset, if that is an aligned instruction
    /// address. Other sums may be rounded, as RISC-V's `jalr` does.
    Register(Address),
    /// A value loaded from memory. Index in [`InstructionModel::memory`].
    Memory(usize),
    /// Anything else. Generators must not use such an instruction for control
    /// flow.
    Other,
}

/// Instructions with fixed roles that no rule has to supply. Each is found by
/// search and has only the stated effect, apart from advancing the PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idioms {
    /// Has no effect. Fills delay slots and padding.
    pub nop: Idiom,
    /// Goes to a label.
    pub jump: Idiom,
    /// Goes to the address in a register.
    pub jump_register: Idiom,
    /// Stores the return address where the ABI wants it and goes to a label.
    /// Only the last instruction has an argument. Those before it run in
    /// order, and may change one caller-saved register that passes no argument.
    pub call: Vec<Idiom>,
    /// Like `call`, for the address in a register. If it has several
    /// instructions, the argument must not be the PC, the stack pointer or a
    /// register that they change, which can be the one for the return address. `None` if none was
    /// found.
    pub call_register: Option<Vec<Idiom>>,
    /// Goes to the return address, starting from the state at function entry.
    /// Where a call pushes the return address, this also pops it. The form has
    /// no [`Transfer`] if it is a load that names the PC as its destination.
    pub ret: Idiom,
}

/// An assembly form with some operands chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idiom {
    /// Index in `syntax.forms`.
    pub form: usize,
    pub operands: Vec<IdiomOperand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdiomOperand {
    /// This operand value.
    Value(i64),
    /// The label or register that the idiom is about.
    Argument,
}

impl TargetNames {
    /// Relies on [`Machine::validate`], which allows only lower-case letters
    /// and digits after a first letter.
    fn new(machine: &Machine) -> Self {
        let (first, rest) = machine.name.split_at(1);
        Self {
            id: format!("VB{}{rest}", first.to_ascii_uppercase()),
            triple: format!("vb{}", machine.name),
        }
    }
}

impl<'a> TargetModel<'a> {
    /// Fails with the reason if the generators cannot handle the target.
    pub fn derive(machine: &'a Machine, abi: &'a Abi) -> Result<Self, String> {
        Self::derive_within(machine, abi, QUESTION_LIMIT)
    }

    /// With another limit for each question to the solver.
    pub fn derive_within(
        machine: &'a Machine,
        abi: &'a Abi,
        question_limit: Duration,
    ) -> Result<Self, String> {
        limits::check_machine(machine, abi)?;
        machine.validate()?;
        abi.validate(&machine.isa)?;
        let syntax = machine.syntax.resolve(&machine.isa)?;
        let (instructions, idioms) = derive_instructions(machine, abi, &syntax, question_limit)?;
        Ok(Self {
            machine,
            abi,
            names: TargetNames::new(machine),
            syntax,
            instructions,
            idioms,
            question_limit,
        })
    }

    /// Whether the register allocator may use a register: it has 32 bits and
    /// the ABI does not reserve it.
    pub fn is_allocatable(&self, register: ArchitecturalRegister) -> bool {
        limits::is_allocatable(self.abi, register)
    }
}

fn derive_instructions(
    machine: &Machine,
    abi: &Abi,
    syntax: &ResolvedSyntax,
    question_limit: Duration,
) -> Result<(Vec<InstructionModel>, Idioms), String> {
    let context = Context::new(machine, abi, question_limit);
    let mut facts = vec![];
    for form in &syntax.forms {
        let derived = Form::new(&context, form).and_then(Facts::new);
        facts.push(derived.map_err(|error| format!("{}: {error}", form.form.name))?);
    }
    limits::check_registers(&facts, abi)?;

    let nop = idioms::nop(&facts, syntax)?;
    let slot_size = facts[nop.form].model.size;
    let mut changes = vec![];
    for (index, form) in facts.iter().enumerate() {
        if form.model.transfer.is_none() {
            continue;
        }
        let mut inverse = None;
        for (other, candidate) in facts.iter().enumerate() {
            if other != index && form.is_inverse(candidate)? {
                inverse = Some(other);
                break;
            }
        }
        changes.push((index, form.find_link(slot_size)?, inverse));
    }
    for (index, link, inverse) in changes {
        let transfer = facts[index].model.transfer.as_mut();
        let transfer = transfer.expect("only transfers were compared");
        (transfer.link, transfer.inverse) = (link, inverse);
    }
    let idioms = Search::new(&context, &facts, nop).run()?;
    let models = facts.into_iter().map(|facts| facts.model).collect();
    Ok((models, idioms))
}
