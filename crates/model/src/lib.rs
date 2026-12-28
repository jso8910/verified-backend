//! What the generators need to know about a target.
//!
//! Everything here is derived from the ISA specification, its syntax table and
//! the ABI. Generators read this and never look at instruction effects, so
//! that each fact is derived in one place.
use isa_abi::Abi;
use isa_spec::{
    isa_specification::ArchitecturalRegister, machine::Machine, syntax::ResolvedSyntax,
};

pub struct TargetModel<'a> {
    pub machine: &'a Machine,
    pub abi: &'a Abi,
    pub names: TargetNames,
    pub syntax: ResolvedSyntax<'a>,
    /// One for each assembly form, in the order of `syntax.forms`.
    pub instructions: Vec<InstructionModel>,
    pub idioms: Idioms,
}

/// Names derived from [`Machine::name`]. `llvm/README.md` has the rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetNames {
    /// C++ identifier and directory name, such as `VBToyMin`.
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
    /// and link registers. Leaves out the PC and a hard-wired zero register.
    pub implicit: Vec<(ArchitecturalRegister, Access)>,
    pub memory: Vec<MemoryModel>,
    /// How the instruction changes the PC. `None` if it always continues with
    /// the next instruction.
    pub transfer: Option<Transfer>,
    /// Instructions executed after this one before a transfer takes effect.
    pub delay_slots: u8,
}

/// What an instruction does to a register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub read: bool,
    pub write: Write,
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
    /// Registers that a register operand can name, by operand value. Empty for
    /// other operands.
    pub registers: Vec<(i64, ArchitecturalRegister)>,
    /// Access to the named register, or to each one in a register list. It is
    /// the union over all operand values, except for the zero register.
    pub access: Access,
    /// Indexes in `abi.elf.relocations` of those that patch exactly the bits
    /// of this operand.
    pub relocations: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryModel {
    pub write: bool,
    pub bytes: u8,
    /// Whether every execution makes this access.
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
    /// A register's value plus an offset.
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
    /// Goes to a label and stores the return address where the ABI wants it.
    pub call: Idiom,
    pub call_register: Idiom,
    /// Goes to the return address, starting from the state at function entry.
    /// Where a call pushes the return address, this also pops it.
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
