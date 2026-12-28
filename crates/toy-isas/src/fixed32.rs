//! The parts that [`crate::toymin`] and [`crate::toyflags`] share: 16 registers
//! and instructions of 32 bits, with the opcode in the top six.
use isa_abi::{
    Abi,
    elf::{Bits, Formula, Patch, Range, Relocation},
};
use isa_spec::{
    instruction_semantics::{
        Effect, Expr, Register, add, bool_const, concat, constant, fixed_register, immediate_field,
        read_register_field, register_field,
    },
    isa_specification::{Instruction, InstructionField},
    machine::Machine,
    syntax::{Alias, AsmForm, Operand},
};

use crate::common::{self, *};

const FP: Register = Register(13);
const SP: Register = Register(14);
const LR: Register = Register(15);
const ID_WIDTH: u8 = 4;

/// What differs between the two ISAs.
#[derive(Clone, Copy)]
pub struct Fixed32 {
    pub name: &'static str,
    pub pc: Pc,
    /// From a call to the address that it returns to.
    pub link_bytes: u32,
    pub flags: Option<Flags>,
    pub immediates: &'static [ImmediateOp],
    pub signed_loads: bool,
    /// Opcode of the first shift by an immediate. `lui`, the loads and the
    /// stores follow the shifts.
    pub first_shift: u8,
    /// Opcode of `j`. `call`, `jr` and `callr` follow it.
    pub first_jump: u8,
}

fn read(field: &str) -> Expr {
    read_register_field(field, 32)
}

fn write_rd(value: Expr) -> Effect {
    Effect::write_register(register_field("rd"), value)
}

fn opcode(number: u8) -> InstructionField {
    InstructionField::constant(&format!("{number:06b}"))
}

fn destination() -> InstructionField {
    register_operand("rd", ID_WIDTH.into(), false, true)
}

fn source(name: &str) -> InstructionField {
    register_operand(name, ID_WIDTH.into(), true, false)
}

fn offset16() -> [InstructionField; 2] {
    [zeros(2), immediate("imm", 16)]
}

impl Fixed32 {
    /// Calculates from `ra` and `b`, which `fields` encode. Leaves out the
    /// result if `keep` is false.
    fn calculate(
        self,
        (name, number): (&str, u8),
        keep: bool,
        fields: impl IntoIterator<Item = InstructionField>,
        b: Expr,
        (op, rule): (Op, FlagRule),
    ) -> Instruction {
        let result = op(read("ra"), b.clone());
        let flags = self
            .flags
            .map(|f| f.set(rule, read("ra"), b, result.clone()));
        let written = keep.then(|| write_rd(result));
        let rd = if keep { destination() } else { zeros(4) };
        let fields = [opcode(number), rd, source("ra")].into_iter().chain(fields);
        instruction(
            name,
            fields,
            written.into_iter().chain(flags.into_iter().flatten()),
        )
    }

    pub fn with_register(self, name: (&str, u8), keep: bool, op: (Op, FlagRule)) -> Instruction {
        self.calculate(name, keep, [source("rb"), zeros(14)], read("rb"), op)
    }

    pub fn with_immediate(
        self,
        name: (&str, u8),
        keep: bool,
        signed: bool,
        op: (Op, FlagRule),
    ) -> Instruction {
        let b = immediate_value(&["imm"], 16, 0, signed);
        self.calculate(name, keep, offset16(), b, op)
    }

    /// Jumps by a 24-bit distance in instructions.
    pub fn jump(self, name: &str, number: u8, guard: Expr, link: bool) -> Instruction {
        let jump = self.pc.jump(guard, immediate_value(&["imm"], 24, 2, true));
        let fields = [opcode(number), zeros(2), immediate("imm", 24)];
        instruction(name, fields, self.link(link).into_iter().chain([jump]))
    }

    fn jump_register(self, name: &str, number: u8, link: bool) -> Instruction {
        let jump = self.pc.jump_to(bool_const(true), read("ra"));
        let fields = [opcode(number), source("ra"), zeros(22)];
        instruction(name, fields, self.link(link).into_iter().chain([jump]))
    }

    fn link(self, link: bool) -> Option<Effect> {
        let lr = fixed_register(LR, ID_WIDTH.into());
        link.then(|| Effect::write_register(lr, self.pc.after(self.link_bytes)))
    }

    /// `beq` and so on, which compare two registers. Reaches 2^15 instructions.
    pub fn compare_branch(self, name: &str, number: u8, condition: Op) -> Instruction {
        let distance = immediate_value(&["imm"], 16, 2, true);
        let jump = self.pc.jump(condition(read("ra"), read("rb")), distance);
        let fields = [opcode(number), source("ra"), source("rb")];
        instruction(name, fields.into_iter().chain(offset16()), [jump])
    }

    fn loads(self) -> impl Iterator<Item = (&'static str, u16, bool)> {
        let loads = LOADS.into_iter();
        loads.filter(move |(_, _, signed)| self.signed_loads || !signed)
    }

    fn instructions(self) -> Vec<Instruction> {
        let mut all = vec![
            instruction("nop", [opcode(0), zeros(26)], []),
            instruction(
                "mov",
                [opcode(1), destination(), source("ra"), zeros(18)],
                [write_rd(read("ra"))],
            ),
        ];
        for (number, (name, op, rule)) in (2..).zip(ALU) {
            all.push(self.with_register((name, number), true, (op, rule)));
        }
        for (number, &(name, signed, op, rule)) in (16..).zip(self.immediates) {
            all.push(self.with_immediate((name, number), true, signed, (op, rule)));
        }
        let mut numbers = self.first_shift..;
        let mut next = || numbers.next().unwrap();
        for (name, op) in SHIFTS {
            let amount = [immediate("shamt", 5), zeros(13)];
            let value = extend(immediate_field("shamt"), 5, false);
            let op = (op, FlagRule::Logic);
            all.push(self.calculate((name, next()), true, amount, value, op));
        }
        all.push(instruction(
            "lui",
            [
                opcode(next()),
                destination(),
                zeros(6),
                immediate("imm", 16),
            ],
            [write_rd(concat([immediate_field("imm"), constant(0, 16)]))],
        ));
        let address = || add(read("ra"), immediate_value(&["imm"], 16, 0, true));
        let access = |number, register| {
            let fields = [opcode(number), register, source("ra")];
            fields.into_iter().chain(offset16())
        };
        for (name, width, signed) in self.loads() {
            let fields = access(next(), destination());
            all.push(memory_access(name, fields, address(), |address| {
                write_rd(load(address, width, signed))
            }));
        }
        for (name, width) in STORES {
            let fields = access(next(), source("rs"));
            all.push(memory_access(name, fields, address(), |address| {
                store(address, read("rs"), width)
            }));
        }
        let jump = self.first_jump;
        all.extend([
            self.jump("j", jump, bool_const(true), false),
            self.jump("call", jump + 1, bool_const(true), true),
            self.jump_register("jr", jump + 2, false),
            self.jump_register("callr", jump + 3, true),
        ]);
        all
    }

    /// The operand for the label of [`Self::jump`] and [`Self::compare_branch`].
    pub fn label(self) -> Operand {
        self.pc.label(["imm"], 2)
    }

    fn forms(self) -> Vec<AsmForm> {
        let r = Operand::register;
        let number = |signed| Operand::immediate("imm", signed, ["imm"]);
        let shamt = Operand::immediate("shamt", false, ["shamt"]);
        let shifts = SHIFTS.map(|shift| shift.0);
        let loads = self.loads().map(|load| load.0);
        let mut all = vec![
            form("nop", "", &[]),
            form("mov", "$rd, $ra", &[r("rd"), r("ra")]),
            form("lui", "$rd, $imm", &[r("rd"), number(false)]),
        ];
        all.extend(register_forms(ALU.map(|op| op.0)));
        all.extend(self.immediates.iter().map(|&(name, signed, ..)| {
            form(name, "$rd, $ra, $imm", &[r("rd"), r("ra"), number(signed)])
        }));
        all.extend(forms(
            shifts,
            "$rd, $ra, $shamt",
            &[r("rd"), r("ra"), shamt],
        ));
        for (names, data) in [
            (loads.collect::<Vec<_>>(), "rd"),
            (STORES.map(|store| store.0).into(), "rs"),
        ] {
            let operands = [r(data), number(true), r("ra")];
            all.extend(forms(names, &format!("${data}, $imm($ra)"), &operands));
        }
        all.extend(forms(["j", "call"], "$target", &[self.label()]));
        all.extend(forms(["jr", "callr"], "$ra", &[r("ra")]));
        all
    }

    /// The shared instructions and those that only this ISA has.
    pub fn machine(self, instructions: Vec<Instruction>, forms: Vec<AsmForm>) -> Machine {
        let mut registers = gprs(16, ID_WIDTH);
        registers.extend(self.flags.into_iter().flat_map(Flags::registers));
        let instructions = [self.instructions(), instructions].concat();
        let isa = isa(registers, instructions, gpr(SP, ID_WIDTH), self.pc);
        let mut machine = machine(self.name, isa, self.pc, [self.forms(), forms].concat());
        machine.syntax.aliases = vec![Alias::new("ret", "JR", "15").preferred()];
        machine
    }

    /// `relocations` holds the names, numbers and field widths of those for
    /// labels.
    pub fn abi(self, machine_number: u16, labels: &[(&str, u32, u8)]) -> Abi {
        let purposes = Purposes {
            sp: gpr(SP, ID_WIDTH),
            fp: gpr(FP, ID_WIDTH),
            lr: gpr(LR, ID_WIDTH),
            zero: None,
        };
        let general = gprs(16, ID_WIDTH);
        let flags = self.flags.map(Flags::roles).unwrap_or_default();
        let registers = registers(general.clone(), flags, purposes, |id| id < 7);
        let relocations = |prefix: &str| -> Vec<Relocation> {
            let patch = |low, width| Patch::new(0, 4, vec![Bits::new(low, 0, width)]);
            // `ori` zero-extends, so the high half needs no rounding.
            let half = |name, number, low| {
                let (formula, patch) = (Formula::Absolute, patch(low, 16));
                let name = format!("{prefix}_{name}");
                relocation(&name, number, formula, Range::Wrapping, 1, patch)
            };
            let label = |&(name, number, width): &(&str, u32, u8)| {
                let (range, patch) = (Range::Signed(width + 2), patch(2, width));
                let name = format!("{prefix}_{name}");
                relocation(&name, number, Formula::PcRelative, range, 4, patch)
            };
            let halves = [
                half("HI16", 4, 16).operator("%hi"),
                half("LO16", 5, 0).operator("%lo"),
            ];
            halves.into_iter().chain(labels.iter().map(label)).collect()
        };
        let (arguments, results) = (&general[..4], &general[..2]);
        common::abi(
            self.name,
            machine_number,
            registers,
            arguments,
            results,
            8,
            relocations,
        )
    }
}

/// Instructions that calculate `rd` from `ra` and `rb`.
pub fn register_forms<const N: usize>(names: [&str; N]) -> Vec<AsmForm> {
    let operands = ["rd", "ra", "rb"].map(Operand::register);
    forms(names, "$rd, $ra, $rb", &operands)
}
