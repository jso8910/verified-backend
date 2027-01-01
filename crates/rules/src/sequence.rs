//! Which registers instructions use besides those that LLVM chooses.
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{Access, TargetModel, Write};

use crate::{
    Node, Operand, Place, Rule, Step, number::Constants, operation::Operation,
    select::operand_value,
};

/// What instructions in a row do with registers that LLVM does not choose.
/// Registers with a hard-wired value don't count.
#[derive(Default)]
pub struct Sequence {
    /// Read, unless an earlier instruction wrote them.
    pub uses: Vec<ArchitecturalRegister>,
    pub defs: Vec<ArchitecturalRegister>,
    /// Whether an instruction reads what an earlier one wrote.
    pub passes_value: bool,
}

impl Sequence {
    /// Adds an instruction whose operands name `reads` and `writes`, and which does this
    /// with registers that no operand names.
    pub fn add(
        &mut self,
        model: &TargetModel,
        implicit: &[(ArchitecturalRegister, Access)],
        reads: impl IntoIterator<Item = ArchitecturalRegister>,
        writes: impl IntoIterator<Item = ArchitecturalRegister>,
    ) {
        let is_variable = |r: &ArchitecturalRegister| model.abi.registers.constant(*r).is_none();
        let read = implicit.iter().filter(|(_, a)| a.needs_old_value());
        for register in reads.into_iter().chain(read.map(|(r, _)| *r)) {
            if self.defs.contains(&register) {
                self.passes_value = true;
            } else if is_variable(&register) && !self.uses.contains(&register) {
                self.uses.push(register);
            }
        }
        let written = implicit.iter().filter(|(_, a)| a.write != Write::Never);
        for register in writes.into_iter().chain(written.map(|(r, _)| *r)) {
            if is_variable(&register) && !self.defs.contains(&register) {
                self.defs.push(register);
            }
        }
    }
}

impl Step {
    /// What the instruction does with registers that none of its operands names, such as
    /// flags. Everything that decides whether a rule can be used must take it from here,
    /// and so must everything that tells LLVM which flags are read.
    ///
    /// The name of an operator can decide that the instruction reads no flag. That counts
    /// only if the rule fixes the name. If it depends on a constant of the pattern, the
    /// instruction reads all flags that it can read.
    pub fn implicit(&self, model: &TargetModel) -> Vec<(ArchitecturalRegister, Access)> {
        model.instructions[self.form].implicit_with(|index| {
            let operand = &self.operands[index];
            let (Operand::Number(number) | Operand::Named(number)) = operand else {
                return None;
            };
            let is_fixed = !number.has_constants();
            let value = || operand_value(model, self.form, index, operand, &Constants::new());
            is_fixed.then(value)?.ok()?
        })
    }

    /// The registers that LLVM's description of the instruction says it reads, but that it
    /// does not read with these operands.
    pub fn never_read(&self, model: &TargetModel) -> Vec<ArchitecturalRegister> {
        let needed =
            |(register, access): &(_, Access)| access.needs_old_value().then_some(*register);
        let ours: Vec<_> = self.implicit(model).iter().filter_map(needed).collect();
        let described = model.instructions[self.form].implicit.iter();
        let described = described.filter_map(needed);
        described
            .filter(|register| !ours.contains(register))
            .collect()
    }
}

/// The fixed registers that the operands of an instruction read and write.
fn named(step: &Step) -> [Vec<ArchitecturalRegister>; 2] {
    let (mut reads, mut writes) = (vec![], vec![]);
    for operand in &step.operands {
        if let Operand::Register { input, output } = operand {
            for (place, registers) in [(input, &mut reads), (output, &mut writes)] {
                if let Some(Place::Fixed(register)) = place {
                    registers.push(*register);
                }
            }
        }
    }
    [reads, writes]
}

impl Rule {
    /// What its instructions do with the registers that it fixes.
    pub fn sequence(&self, model: &TargetModel) -> Sequence {
        let mut sequence = Sequence::default();
        for step in self.steps() {
            let [reads, writes] = named(step);
            sequence.add(model, &step.implicit(model), reads, writes);
        }
        sequence
    }

    /// For each instruction, the fixed registers that it writes and nobody reads:
    /// no later instruction of the rule does before the next write, and only the
    /// result leaves the rule. An instruction that may keep the old value reads it.
    pub fn unread_writes(&self, model: &TargetModel) -> Vec<Vec<ArchitecturalRegister>> {
        let mut read_later = Vec::from_iter(self.into);
        let steps = self.steps().iter().rev();
        let unread = steps.map(|step| {
            let [reads, writes] = named(step);
            // Who reads a hard-wired register does not get what was written.
            let is_constant = |r: &_| model.abi.registers.constant(*r).is_some();
            let mut unread: Vec<_> = writes.iter().copied().filter(is_constant).collect();
            let mut alone = Sequence::default();
            alone.add(model, &step.implicit(model), reads, writes);
            let written = alone.defs.iter().copied();
            unread.extend(written.filter(|register| !read_later.contains(register)));
            read_later.retain(|register| !alone.defs.contains(register));
            read_later.extend(alone.uses);
            unread
        });
        let mut unread: Vec<_> = unread.collect();
        unread.reverse();
        unread
    }

    /// The fixed registers that it changes besides its result, such as flags.
    pub fn changes(&self, model: &TargetModel) -> Vec<ArchitecturalRegister> {
        let mut changed = self.sequence(model).defs;
        changed.retain(|register| self.into != Some(*register));
        changed
    }

    /// Whether its instructions stay one pseudo-instruction until registers are
    /// allocated: if they pass a value in a fixed register or in flags, and for
    /// each branch, because later passes reverse and move whole branches.
    pub fn is_pseudo(&self, model: &TargetModel) -> bool {
        matches!(self.pattern, Node::Operation(Operation::Branch, _))
            || self.sequence(model).passes_value
    }
}

#[cfg(test)]
mod tests {
    use isa_abi::Abi;
    use isa_spec::machine::Machine;

    use super::*;
    use crate::RuleSet;

    /// The names of the registers that each instruction of the rule writes and
    /// nobody reads, separated by spaces.
    fn unread((machine, abi): (Machine, Abi), rule: &str) -> Vec<String> {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rules = RuleSet::parse(&model, rule).unwrap();
        let name = |register| {
            let role = model.abi.registers.get(register);
            role.expect("only the ABI's registers").name.to_string()
        };
        let steps = rules.rules[0].unread_writes(&model).into_iter();
        steps
            .map(|step| step.into_iter().map(name).collect::<Vec<_>>().join(" "))
            .collect()
    }

    fn toyflags() -> (Machine, Abi) {
        (toy_isas::toyflags::machine(), toy_isas::toyflags::abi())
    }

    fn toyshort() -> (Machine, Abi) {
        (toy_isas::toyshort::machine(), toy_isas::toyshort::abi())
    }

    fn arm() -> (Machine, Abi) {
        (isa_arm::machine(), isa_arm::abi::aapcs32())
    }

    #[test]
    fn only_flags_that_a_later_instruction_reads_are_kept() {
        let rule = "select r\n  (add $a $b)\n  ADD rd=$dst ra=$a rb=$b\n";
        assert_eq!(unread(toyflags(), rule), ["flag_z flag_n flag_c flag_v"]);
        // The branch reads one of the four.
        let rule = "select r\n  (branch (eq $a $b) @l)\n  CMP ra=$a rb=$b\n  BEQ target=@l\n";
        assert_eq!(unread(toyflags(), rule), ["flag_n flag_c flag_v", ""]);
    }

    #[test]
    fn a_write_before_another_one_is_unread() {
        let rule = "select r\n  (branch (eq $a $b) @l)\n  CMP ra=$a rb=$a\n  \
                    CMP ra=$a rb=$b\n  BEQ target=@l\n";
        let expected = ["flag_z flag_n flag_c flag_v", "flag_n flag_c flag_v", ""];
        assert_eq!(unread(toyflags(), rule), expected);
        // The addition reads the carry before the subtraction writes it.
        let rule = "select r\n  (sub $a $b)\n  CMN_I rn=$a imm=0\n  \
                    ADC_I rd=$t rn=$a imm=0\n  SUBS_R rd=$dst rn=$t rm=$b\n";
        let expected = ["cpsr_n cpsr_z cpsr_v", "", "cpsr_n cpsr_z cpsr_c cpsr_v"];
        assert_eq!(unread(arm(), rule), expected);
    }

    /// The second comparison keeps the flags of the first one if its condition is
    /// false.
    #[test]
    fn a_conditional_write_reads_the_old_value() {
        let rule = "select r\n  (eq $a $b)\n  CMP_R rn=$a rm=$b\n  \
                    CMP_R_COND rn=$b rm=$a cond=eq\n  MOV_I rd=$t imm=0\n  \
                    MOV_I_COND rd=$t -> $dst imm=1 cond=eq\n";
        let [first, second, rest @ ..] = &unread(arm(), rule)[..] else {
            panic!("there are four instructions");
        };
        assert!(!first.contains("cpsr_z"), "{first}");
        assert!(!second.contains("cpsr_z"), "{second}");
        assert_eq!(rest, ["", ""]);
    }

    /// It is read and written by one instruction.
    #[test]
    fn a_carry_that_is_passed_on_is_kept() {
        let rule = "select r\n  (add $a $b)\n  CMN_I rn=$a imm=0\n  \
                    ADCS_I rd=$t rn=$a imm=0\n  ADC_R rd=$dst rn=$t rm=$b\n";
        let expected = ["cpsr_n cpsr_z cpsr_v", "cpsr_n cpsr_z cpsr_v", ""];
        assert_eq!(unread(arm(), rule), expected);
    }

    /// The second instruction reads 0, and not what the first one wrote.
    #[test]
    fn a_write_to_a_hard_wired_register_is_unread() {
        let rule = "select r\n  (add $a $b)\n  ADD rd=x0 rs1=$a rs2=$b\n  \
                    ADD rd=$t rs1=$a rs2=x0\n  ADD rd=$dst rs1=$t rs2=$b\n";
        let riscv = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        assert_eq!(unread(riscv, rule), ["zero", "", ""]);
    }

    #[test]
    fn the_result_is_never_unread() {
        let rule = "select r\n  (add sp #c) -> sp\n  ADDSP imm=c\n";
        assert_eq!(unread(toyshort(), rule), [""]);
        let rule = "select r\n  (copy $a) -> lr\n  SETLR rs=$a\n";
        assert_eq!(unread(toyshort(), rule), [""]);
        // The first value is not the result.
        let rule = "select r\n  (copy $a) -> lr\n  SETLR rs=$a\n  SETLR rs=$a\n";
        assert_eq!(unread(toyshort(), rule), ["lr", ""]);
    }
}
