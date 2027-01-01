//! `Target.td`: the registers and instructions as LLVM's code generator sees
//! them. Encodings and assembly text are in the table of `forms.rs` instead.
use std::{collections::HashSet, fmt::Write};

use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{Destination, InstructionModel, TargetModel};
use rules::{RuleSet, sequence::Sequence};
use serde::{Deserialize, Serialize};

use crate::{
    Files, RulePseudos, idioms, names,
    operands::{Layout, layout},
    rules::{self as emit_rules, Description},
    template::template,
};

/// Writes `Target.td` and `Rules.td`, and returns which pseudo-instruction each rule has.
/// `described` has what LLVM was already built with, and gets everything that is new.
pub fn emit(
    model: &TargetModel,
    rule_set: Option<&RuleSet>,
    described: &mut Described,
    files: &mut Files,
) -> Result<RulePseudos, String> {
    let constants: HashSet<_> = model
        .abi
        .registers
        .constants
        .iter()
        .map(|(register, _)| *register)
        .collect();
    let mut registers = String::new();
    for role in &model.abi.registers.roles {
        let (name, number) = (names::register(role), role.register.identifier);
        let text = names::string(&role.name);
        let prefix = if constants.contains(&role.register) {
            "let isConstant = true in "
        } else {
            ""
        };
        writeln!(
            registers,
            "{prefix}def {name} : VBRegister<{number}, {text}>;"
        )
        .expect("writing to a string");
    }
    let mut classes = Classes::new(model);
    let reg_bank_class = classes.name(members(model, |register| register.width == 32));
    let mut instructions = String::new();
    for index in 0..model.instructions.len() {
        let instruction = instruction(model, index, &mut classes);
        let name = &model.syntax.forms[index].form.name;
        instructions += &instruction.map_err(|error| format!("{name}: {error}"))?;
    }
    let idioms = idioms::definitions(model, &mut classes)?;
    described.start(model, &mut classes)?;
    let descriptions = &mut described.descriptions;
    let pseudos = emit_rules::describe(model, rule_set, &mut classes, descriptions)?;
    files.insert("Rules.td".into(), emit_rules::definitions(descriptions));
    described.classes = classes.register_names(model)?;
    let flags = members(model, |register| register.width == 1);
    let flags = match &*flags {
        [] => String::new(),
        _ => format!(
            "\nlet CopyCost = -1, isAllocatable = false, Size = 32 in\n  \
             def Flags : RegisterClass<\"{}\", [i1], 32, (add\n  {})>;\n",
            model.names.id,
            names(model, &flags),
        ),
    };
    let callee_saved = members(model, |register| {
        model
            .abi
            .registers
            .get(register)
            .is_some_and(|role| role.preservation == Preservation::Callee)
    });
    // The return address comes last, because saving it can need a register.
    let mut saved = callee_saved.clone();
    if let ReturnAddress::Register(register) = model.abi.registers.return_address {
        saved.push(register);
    }
    let [callee_saved, saved] = [callee_saved, saved].map(|registers| match &*registers {
        [] => "(add)".into(),
        _ => format!("(add {})", names(model, &registers)),
    });
    let stack_pointer = names::register_of(model, model.abi.registers.stack_pointer)?;
    template!("Target.td").fill(
        files,
        &[
            ("ID", &model.names.id),
            ("REGISTERS", &registers),
            ("ALLOCATABLE", &names(model, &classes.sets[0])),
            ("CLASSES", &classes.definitions(model)),
            ("FLAGS", &flags),
            ("CALLEE_SAVED", &callee_saved),
            ("SAVED", &saved),
            ("REG_BANK_CLASS", &reg_bank_class),
            ("STACK_POINTER", &stack_pointer),
            ("IDIOMS", idioms.trim_end()),
            ("INSTRUCTIONS", &instructions),
        ],
    );
    Ok(pseudos)
}

/// The pseudo-instructions of rules that LLVM is built with, and the register classes that
/// they name. Their numbers depend on the order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Described {
    /// All classes of the target, with the names of their registers.
    pub(crate) classes: Vec<Vec<String>>,
    pub(crate) descriptions: Vec<Description>,
}

impl Described {
    /// Gives `classes`, which has those of the instructions, also those of the rules. If
    /// the ones of the instructions have changed, the names in the descriptions can stand
    /// for something else, so nothing of it is used.
    fn start(&mut self, model: &TargetModel, classes: &mut Classes) -> Result<(), String> {
        if !self.classes.starts_with(&classes.register_names(model)?) {
            *self = Self::default();
        }
        for class in self.classes.iter().skip(classes.sets.len()) {
            let set = members(model, |register| {
                names::register_of(model, register).is_ok_and(|name| class.contains(&name))
            });
            classes.sets.push(set);
        }
        Ok(())
    }
}

/// Registers that satisfy a condition, in the ABI's order.
pub(crate) fn members(
    model: &TargetModel,
    condition: impl Fn(ArchitecturalRegister) -> bool,
) -> Vec<ArchitecturalRegister> {
    let registers = model.abi.registers.roles.iter().map(|role| role.register);
    registers.filter(|r| condition(*r)).collect()
}

/// The registers' names, separated by commas.
fn names(model: &TargetModel, registers: &[ArchitecturalRegister]) -> String {
    let roles = registers.iter().map(|r| model.abi.registers.get(*r));
    let names = roles.map(|role| names::register(role.expect("only the ABI's registers")));
    names.collect::<Vec<_>>().join(", ")
}

/// Sets of 32-bit registers, each different and in the ABI's order.
pub(crate) struct Classes {
    /// The first has the allocatable registers. The second has all, so that
    /// every register is in a class, and may be missing if it is the same.
    sets: Vec<Vec<ArchitecturalRegister>>,
}

impl Classes {
    pub(crate) fn new(model: &TargetModel) -> Self {
        let mut classes = Self {
            sets: vec![members(model, |register| model.is_allocatable(register))],
        };
        classes.name(members(model, |register| register.width == 32));
        classes
    }

    /// The name of the class with exactly these registers.
    pub(crate) fn name(&mut self, set: Vec<ArchitecturalRegister>) -> String {
        let known = self.sets.iter().position(|known| *known == set);
        match known.unwrap_or(self.sets.len()) {
            0 => "GPR".into(),
            index => {
                self.sets.extend(known.is_none().then_some(set));
                format!("Registers{index}")
            }
        }
    }

    fn register_names(&self, model: &TargetModel) -> Result<Vec<Vec<String>>, String> {
        let names = |set: &Vec<_>| set.iter().map(|r| names::register_of(model, *r)).collect();
        self.sets.iter().map(names).collect()
    }

    fn definitions(&self, model: &TargetModel) -> String {
        let sets = self.sets.iter().enumerate().skip(1);
        sets.map(|(index, set)| {
            format!(
                "def Registers{index} : RegisterClass<\"{}\", [i32], 32, (add\n  {})>;\n",
                model.names.id,
                names(model, set)
            )
        })
        .collect()
    }
}

fn instruction(model: &TargetModel, index: usize, classes: &mut Classes) -> Result<String, String> {
    let form = &model.syntax.forms[index];
    let facts = &model.instructions[index];
    let layout = layout(model, index);
    let mut operands = vec![];
    let mut constraints = vec![];
    // LLVM gives two results different registers, but it can put a result into
    // the register of an operand that it replaces.
    let is_input = |operand| layout.positions(operand).0.is_none();
    for result in &layout.operands[..layout.results] {
        let mut pairs = form.distinct.iter();
        if pairs.any(|pair| pair.contains(&result.operand) && pair.iter().any(|o| is_input(*o))) {
            let name = &form.operands[result.operand].operand.name;
            constraints.push(early_clobber(name));
        }
    }
    for operand in &layout.operands {
        let name = &form.operands[operand.operand].operand.name;
        let class = match form.operands[operand.operand].operand.kind {
            OperandKind::Register => {
                let registers = facts.operands[operand.operand].registers.iter();
                let registers: HashSet<_> = registers.map(|(_, register)| *register).collect();
                if registers.iter().any(|register| register.width != 32) {
                    return Err(format!(
                        "operand {name} names a flag, which is not supported"
                    ));
                }
                classes.name(members(model, |register| registers.contains(&register)))
            }
            OperandKind::PcRelative { .. } => "Label".into(),
            _ => "i32imm".into(),
        };
        match operand.tied_to {
            Some(_) => {
                constraints.push(format!("$old_{name} = ${name}"));
                operands.push(format!("{class}:$old_{name}"));
            }
            None => operands.push(format!("{class}:${name}")),
        }
    }
    let list = |marker: &str, operands: &[String]| {
        format!("({marker} {})", operands.join(", ")).replace(" )", ")")
    };
    let (results, inputs) = operands.split_at(layout.results);
    let constraints = constraint_list(&constraints);
    let properties = properties(model, index, facts, &layout)?;
    Ok(format!(
        "{properties}def {} : VBInstruction<{}, {}, {}{constraints}>;\n",
        names::opcode(form.form),
        facts.size,
        list("outs", results),
        list("ins", inputs),
    ))
}

/// Keeps a result out of the registers of the instruction's operands, except one
/// that it is tied to.
pub(crate) fn early_clobber(result: &str) -> String {
    format!("@earlyclobber ${result}")
}

/// The last argument of an instruction's class, if there are constraints.
/// TableGen does not accept a space before `@earlyclobber`.
pub(crate) fn constraint_list(constraints: &[String]) -> String {
    match constraints {
        [] => String::new(),
        _ => format!(", \"{}\"", constraints.join(",")),
    }
}

/// Assignments that describe what the instruction does besides its results.
fn properties(
    model: &TargetModel,
    index: usize,
    facts: &InstructionModel,
    layout: &Layout,
) -> Result<String, String> {
    let mut registers = Sequence::default();
    registers.add(model, &facts.implicit, [], []);
    let form = &model.syntax.forms[index];
    let has_list = layout
        .operands
        .iter()
        .any(|operand| form.operands[operand.operand].operand.kind == OperandKind::RegisterList);
    let transfer = facts.transfer.as_ref();
    let is_call = transfer.is_some_and(|t| t.link.is_some());
    // An instruction that can do nothing except return.
    let ret = &model.idioms.ret;
    let is_return = ret.form == index && ret.operands.is_empty();
    let leaves = transfer.is_some() && !is_call;
    let is_direct =
        |target: &Destination| matches!(target, Destination::Label(_) | Destination::Absolute(_));
    let flags = [
        // LLVM cannot see the registers of a list. If the manual leaves a case
        // undefined, LLVM must not run the instruction where the program would
        // not, for example before a check of the divisor.
        (
            "hasSideEffects",
            !model::does_only_its_effects(form.form, facts) || has_list,
        ),
        ("mayLoad", facts.memory.iter().any(|m| !m.write)),
        ("mayStore", facts.memory.iter().any(|m| m.write)),
        ("isCall", is_call),
        ("isReturn", is_return),
        ("isTerminator", leaves),
        ("isBranch", leaves && !is_return),
        (
            "isIndirectBranch",
            leaves && !is_return && transfer.is_some_and(|t| !is_direct(&t.target)),
        ),
        (
            "isBarrier",
            leaves && transfer.is_some_and(|t| !t.conditional),
        ),
        ("ReadsPC", facts.reads_pc && transfer.is_none()),
        // `isReMaterializableImpl` in InstrInfo.cpp also looks at the operands.
        (
            "isReMaterializable",
            layout.results == 1 && !has_list && depends_on_operands(model, index, &registers),
        ),
    ];
    let flags = flags.into_iter().filter(|(_, value)| *value);
    let_in(
        model,
        &registers,
        facts.delay_slots,
        flags.map(|(name, _)| name),
    )
}

/// Whether an instruction only calculates a result from its operands, wherever it is: it
/// changes nothing else, such as a flag, and reads no memory, no PC and no other register
/// whose value can change. `registers` are those that it uses besides its operands.
fn depends_on_operands(model: &TargetModel, index: usize, registers: &Sequence) -> bool {
    let facts = &model.instructions[index];
    let is_constant = |register| model.abi.registers.constant(register).is_some();
    model::does_only_its_effects(model.syntax.forms[index].form, facts)
        && facts.memory.is_empty()
        && !facts.reads_pc
        && facts.transfer.is_none()
        && facts.delay_slots == 0
        && registers.defs.is_empty()
        && registers.uses.iter().copied().all(is_constant)
}

/// `let ... in` for an instruction that uses these registers besides its
/// operands and has these delay slots and flags.
pub(crate) fn let_in<'a>(
    model: &TargetModel,
    registers: &Sequence,
    delay_slots: u8,
    flags: impl IntoIterator<Item = &'a str>,
) -> Result<String, String> {
    let mut properties = vec![];
    for (name, list) in [("Uses", &registers.uses), ("Defs", &registers.defs)] {
        let list = list.iter().map(|r| names::register_of(model, *r));
        let list = list.collect::<Result<Vec<_>, _>>()?;
        if !list.is_empty() {
            properties.push(format!("{name} = [{}]", list.join(", ")));
        }
    }
    if delay_slots > 0 {
        properties.push(format!("DelaySlots = {delay_slots}"));
    }
    properties.extend(flags.into_iter().map(|flag| format!("{flag} = true")));
    Ok(match &*properties {
        [] => String::new(),
        _ => format!("let {} in\n  ", properties.join(", ")),
    })
}

#[cfg(test)]
mod tests {
    use isa_abi::Abi;
    use isa_spec::{
        instruction_semantics::{Effect, Register, fixed_register, read_register_field, xor_expr},
        isa_specification::{InstructionField, fields_differ},
        machine::Machine,
        syntax::Operand,
    };

    use super::*;

    fn toy(name: &str) -> (Machine, Abi) {
        let mut toys = toy_isas::all().into_iter();
        toys.find(|(machine, _)| machine.name == name).unwrap()
    }

    /// Calls `check` with the model of a toy ISA.
    fn with_model(name: &str, check: impl FnOnce(TargetModel)) {
        let (machine, abi) = toy(name);
        check(TargetModel::derive(&machine, &abi).unwrap());
    }

    fn described(model: &TargetModel) -> Result<String, String> {
        let mut files = Files::new();
        emit(model, None, &mut Described::default(), &mut files)?;
        Ok(files.remove("Target.td").unwrap())
    }

    #[test]
    fn instructions_are_described() {
        for (name, expected) in [
            (
                "toyshort",
                "def R_SP : VBRegister<8, \"sp\">;\ndef R_LR : VBRegister<9, \"lr\">;\n",
            ),
            // Results, inputs that are results too, and flags.
            (
                "toyshort",
                "def I_ADDI : VBInstruction<2, (outs Registers2:$rd), \
                 (ins Registers2:$old_rd, i32imm:$imm), \"$old_rd = $rd\">;\n",
            ),
            (
                "toyshort",
                "let Defs = [R_FLAG_Z, R_FLAG_N, R_FLAG_C, R_FLAG_V] in\n  def I_CMPI : ",
            ),
            (
                "toyshort",
                "let Uses = [R_SP], Defs = [R_SP] in\n  def I_ADDSP : ",
            ),
            // Memory.
            (
                "toyshort",
                "let Uses = [R_SP], mayLoad = true in\n  def I_LDSP : ",
            ),
            (
                "toyshort",
                "let Uses = [R_SP], mayStore = true in\n  def I_STSP : ",
            ),
            // Jumps, with and without a condition, delay slot or return address.
            (
                "toyshort",
                "let isTerminator = true, isBranch = true, isBarrier = true in\n  \
                 def I_J : VBInstruction<2, (outs), (ins Label:$target)>;\n",
            ),
            (
                "toyshort",
                "let isTerminator = true, isBranch = true, isIndirectBranch = true, \
                 isBarrier = true in\n  def I_JR : ",
            ),
            (
                "toyshort",
                "let Uses = [R_LR], isReturn = true, isTerminator = true, \
                 isBarrier = true in\n  def I_RET : ",
            ),
            (
                "toyflags",
                "let Uses = [R_FLAG_Z], DelaySlots = 1, isTerminator = true, \
                 isBranch = true in\n  def I_BEQ : ",
            ),
            (
                "toyflags",
                "let Defs = [R_R15], DelaySlots = 1, isCall = true in\n  def I_CALL : ",
            ),
        ] {
            with_model(name, |model| {
                let text = described(&model).unwrap();
                assert!(text.contains(expected), "{name}: no {expected}");
            });
        }
    }

    #[test]
    fn equal_register_sets_share_a_class() {
        with_model("toyshort", |model| {
            let mut classes = Classes::new(&model);
            let allocatable = members(&model, |r| model.is_allocatable(r));
            assert!(allocatable.len() < members(&model, |r| r.width == 32).len());
            assert_eq!(classes.name(allocatable.clone()), "GPR");
            assert_eq!(classes.name(allocatable[1..].to_vec()), "Registers2");
            assert_eq!(classes.name(allocatable[1..].to_vec()), "Registers2");
            assert_eq!(classes.name(allocatable[2..].to_vec()), "Registers3");
            assert_eq!(classes.definitions(&model).matches("def ").count(), 3);
        });
    }

    #[test]
    fn side_effects_are_kept() {
        let (mut machine, abi) = toy_isas::all().swap_remove(0);
        let forms = &mut machine.syntax.forms;
        let form = forms.iter_mut().find(|form| form.name == "XOR").unwrap();
        form.side_effects = Some("does something else".into());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = described(&model).unwrap();
        assert!(text.contains("let hasSideEffects = true in\n  def I_XOR : "));
        assert_eq!(
            text.matches("hasSideEffects = true in\n  def I_").count(),
            1
        );
    }

    /// LLVM must not run them where the program would not.
    #[test]
    fn undefined_cases_are_side_effects() {
        let flag = "hasSideEffects";
        let flagged = instructions_with(flag, &(isa_or1k::machine(), isa_or1k::abi::abi()));
        // `NOP_K` is not undefined, but can have a meaning in a simulator.
        assert_eq!(flagged, ["DIV", "DIVU", "NOP_K"]);
        // The second one always shifts by register 0, which is 0.
        let lanai = (isa_lanai::machine(), isa_lanai::abi::abi());
        let flagged = instructions_with(flag, &lanai);
        let has = |name: &str| flagged.iter().any(|flagged| flagged == name);
        assert!(has("LD_RRM_SH") && !has("LD_RRM_SH_ZERO"), "{flagged:?}");
    }

    /// The instructions with this flag of LLVM.
    fn instructions_with(flag: &str, (machine, abi): &(Machine, Abi)) -> Vec<String> {
        let flag = format!("{flag} = true");
        let model = TargetModel::derive(machine, abi).unwrap();
        let text = described(&model).unwrap();
        let mut found = vec![];
        for (properties, name) in text.split("def I_").zip(text.split("def I_").skip(1)) {
            let before = properties.rsplit_once(';').unwrap().1;
            if before.contains(&flag) {
                found.push(name.split(' ').next().unwrap().into());
            }
        }
        found
    }

    /// LLVM may calculate the results of these again, if their operands are constant. It
    /// does not ask whether that changes a flag that the program still needs.
    #[test]
    fn repeated_instructions_change_nothing_else() {
        let flag = "isReMaterializable";
        // Not `CMP`, which writes flags, a load such as `LDPC` or `LW`, or `ADDSP`, which writes
        // the stack pointer.
        let expected = [
            "MOVI", "ADDI", "MOV", "SLLI", "SRLI", "SRAI", "ADD", "SUB", "AND", "OR", "XOR", "SLL",
            "SRL", "SRA",
        ];
        assert_eq!(instructions_with(flag, &toy("toyshort")), expected);
        for (isa, repeated, others) in [
            // They write flags, read them too, only read them, read the old value, or jump.
            (
                (isa_arm::machine(), isa_arm::abi::aapcs32()),
                &["MOV_I", "MVN_I"][..],
                &["ADDS_I", "MOVS_I", "ADC_I", "MOV_I_COND", "MOV_I_PC"][..],
            ),
            // It reads the PC.
            (
                (isa_riscv::machine(), isa_riscv::abi::ilp32()),
                &["LUI", "ADDI"],
                &["AUIPC"],
            ),
            // Not defined for some distances, and it changes nothing else.
            (
                (isa_lanai::machine(), isa_lanai::abi::abi()),
                &["SH_RI"],
                &["SH_R"],
            ),
        ] {
            let flagged = instructions_with(flag, &isa);
            let model = TargetModel::derive(&isa.0, &isa.1).unwrap();
            let all = described(&model).unwrap();
            let has = |name: &str| flagged.iter().any(|flagged| flagged == name);
            for name in repeated {
                assert!(has(name), "{name}: {flagged:?}");
            }
            for name in others {
                assert!(all.contains(&format!("def I_{name} ")), "{name}");
                assert!(!has(name), "{name}");
            }
        }
    }

    #[test]
    fn hidden_effects_are_kept() {
        with_model("toymin", |mut model| {
            let forms = &model.syntax.forms;
            let xor = forms
                .iter()
                .position(|form| form.form.name == "XOR")
                .unwrap();
            let addi = forms
                .iter()
                .position(|form| form.form.name == "ADDI")
                .unwrap();
            // As in a conditional move to a fixed register.
            let access = model::Access {
                read: false,
                write: model::Write::Sometimes,
            };
            let register = model.abi.registers.roles[1].register;
            model.instructions[xor].implicit = vec![(register, access)];
            // LLVM cannot see which registers a list has.
            let operands = &mut model.syntax.forms[addi].operands;
            let list = operands.last_mut().unwrap();
            list.operand = Box::leak(Box::new(Operand {
                kind: OperandKind::RegisterList,
                ..list.operand.clone()
            }));
            let text = described(&model).unwrap();
            assert!(text.contains("let Uses = [R_R1], Defs = [R_R1] in\n  def I_XOR : "));
            assert!(text.contains("let hasSideEffects = true in\n  def I_ADDI : "));
        });
    }

    #[test]
    fn operands_that_name_flags_are_refused() {
        with_model("toyflags", |mut model| {
            let mut operands = model.instructions.iter_mut().flat_map(|i| &mut i.operands);
            let operand = operands.find(|o| !o.registers.is_empty()).unwrap();
            operand.registers[0].1.width = 1;
            let error = described(&model).unwrap_err();
            assert!(error.contains("names a flag"), "{error}");
        });
    }

    /// An instruction of an idiom can read a second register, whose value does not
    /// matter, but which must not be the one with the address.
    #[test]
    fn idioms_keep_registers_different() {
        let toys = toy_isas::all().into_iter();
        let (mut machine, abi) = { toys }.find(|toy| toy.0.name == "toymin").unwrap();
        let instructions = &mut machine.isa.instructions;
        let find = |name| instructions.iter().position(|i| i.name == name).unwrap();
        let (add, call) = (find("add"), find("callr"));
        let second = instructions[add].forms[0].fields[3].clone();
        let unused = InstructionField::constant(&"0".repeat(18));
        let form = &mut instructions[call].forms[0];
        form.fields.pop();
        form.fields.extend([second, unused]);
        form.when = fields_differ(["ra", "rb"]);
        let read = |field| read_register_field(field, 32);
        let address = xor_expr(xor_expr(read("ra"), read("rb")), read("rb"));
        let pc = machine.isa.pc;
        let pc = fixed_register(Register(pc.identifier), pc.identifier_width.into());
        let effects = &mut instructions[call].effects;
        *effects.last_mut().unwrap() = Effect::write_register(pc, address);
        let mut forms = machine.syntax.forms.iter_mut();
        let form = forms.find(|form| form.name == "CALLR").unwrap();
        form.text += ", $rb";
        form.operands.push(Operand::register("rb"));

        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = described(&model).unwrap();
        // The idiom reads `r0`, and the call changes `r14`.
        let start = text.find("def CALL_REGISTER : ").unwrap();
        let class = text[start..].split("(ins ").nth(1).unwrap();
        let class = class.split(':').next().unwrap();
        let start = text.find(&format!("def {class} : ")).unwrap();
        let class = text[start..].split(";\n").next().unwrap();
        assert!(
            class.contains("R_R1,") && !class.contains("R_R0"),
            "{class}"
        );
    }

    #[test]
    fn constants_and_callee_saved_regs_are_described() {
        with_model("toymin", |model| {
            let text = described(&model).unwrap();
            let csr =
                "def CSR : CalleeSavedRegs<(add R_R7, R_R8, R_R9, R_R10, R_R11, R_R12, R_R13)>;";
            assert!(text.contains(csr), "{text}");
            assert!(text.contains("def GPRRegBank : RegisterBank<\"GPR\", [Registers1]>;"));
            assert!(text.contains("let Defs = [R_R14], Uses = [R_R14], hasSideEffects"));
            assert!(!text.contains("isConstant = true"));
        });
        with_model("toymixed", |model| {
            let text = described(&model).unwrap();
            assert!(
                text.contains("let isConstant = true in def R_R0 : VBRegister<0, \"r0\">;"),
                "{text}"
            );
        });
    }
}
