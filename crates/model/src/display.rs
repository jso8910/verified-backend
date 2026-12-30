//! Prints a model as text that is stable and can be compared.
use std::fmt::{self, Display, Formatter};

use isa_spec::isa_specification::ArchitecturalRegister;

use crate::{
    Access, Address, Base, Destination, Idiom, IdiomOperand, InstructionModel, TargetModel, Write,
};

impl TargetModel<'_> {
    pub(crate) fn register(&self, register: ArchitecturalRegister) -> String {
        match self.abi.registers.get(register) {
            Some(role) => role.name.clone(),
            None if register == self.machine.isa.pc => "pc".into(),
            None => format!("register {}", register.identifier),
        }
    }

    /// Consecutive registers with consecutive values as a range.
    pub(crate) fn named(&self, registers: &[(i64, ArchitecturalRegister)]) -> String {
        let follows = |a: &(i64, ArchitecturalRegister), b: &(i64, ArchitecturalRegister)| {
            b.0 == a.0 + 1 && u16::from(b.1.identifier) == u16::from(a.1.identifier) + 1
        };
        let runs = registers.chunk_by(follows).map(|run| {
            let (first, last) = (run[0], run[run.len() - 1]);
            if run.len() == 1 {
                format!("{}={}", first.0, self.register(first.1))
            } else {
                let names = [first.1, last.1].map(|r| self.register(r));
                format!("{}..{}={}..{}", first.0, last.0, names[0], names[1])
            }
        });
        runs.collect::<Vec<_>>().join(", ")
    }

    fn operand(&self, form: usize, index: usize) -> &str {
        &self.syntax.forms[form].operands[index].operand.name
    }

    fn base(&self, form: usize, base: Base) -> String {
        match base {
            Base::Operand(index) => format!("${}", self.operand(form, index)),
            Base::Fixed(register) => self.register(register),
        }
    }

    fn address(&self, form: usize, address: &Address) -> String {
        let mut text = self.base(form, address.base);
        if let Some(index) = address.offset {
            text += &format!(" + ${}", self.operand(form, index));
        }
        match address.constant {
            0 => {}
            constant if constant < 0 => text += &format!(" - {}", constant.unsigned_abs()),
            constant => text += &format!(" + {constant}"),
        }
        text
    }

    fn idiom(&self, idiom: &Idiom) -> String {
        let form = &self.syntax.forms[idiom.form];
        let mut text = form.form.name.clone();
        for (operand, value) in form.operands.iter().zip(&idiom.operands) {
            let value = match value {
                IdiomOperand::Value(value) => value.to_string(),
                IdiomOperand::Argument => "<argument>".into(),
            };
            text += &format!(" {}={value}", operand.operand.name);
        }
        text
    }

    fn write_form(&self, f: &mut Formatter, form: usize, model: &InstructionModel) -> fmt::Result {
        let resolved = &self.syntax.forms[form];
        write!(f, "\n{}: {} bytes", resolved.form.name, model.size)?;
        if model.delay_slots > 0 {
            write!(f, ", delay slots: {}", model.delay_slots)?;
        }
        writeln!(f)?;
        if let Some(effect) = &resolved.form.side_effects {
            writeln!(
                f,
                "  has an effect that the ISA does not describe: it {effect}"
            )?;
        }
        for reason in &model.undefined {
            writeln!(f, "  the manual does not define it if {reason}")?;
        }
        for (operand, facts) in resolved.operands.iter().zip(&model.operands) {
            let mut parts = vec![];
            if !facts.registers.is_empty() {
                parts.push(format!("names {}", self.named(&facts.registers)));
                parts.push(facts.access.to_string());
            }
            if !facts.relocations.is_empty() {
                let relocations = facts.relocations.iter();
                let names = relocations.map(|&r| self.abi.elf.relocations[r].name.as_str());
                parts.push(names.collect::<Vec<_>>().join(" "));
            }
            if parts.is_empty() {
                parts.push("no relocations".into());
            }
            writeln!(f, "  ${}: {}", operand.operand.name, parts.join("; "))?;
        }
        for pair in &resolved.distinct {
            let [a, b] = pair.map(|index| self.operand(form, index));
            writeln!(f, "  ${a} and ${b} must be different registers")?;
        }
        for (register, access) in &model.implicit {
            writeln!(f, "  implicit {}: {access}", self.register(*register))?;
        }
        for access in &model.memory {
            let verb = match (access.write, access.definite) {
                (true, true) => "stores",
                (true, false) => "may store",
                (false, true) => "loads",
                (false, false) => "may load",
            };
            let address = match &access.address {
                Some(address) => self.address(form, address),
                None => "another kind of address".into(),
            };
            writeln!(f, "  {verb} {} bits at {address}", 8 * access.bytes)?;
        }
        if let Some(transfer) = &model.transfer {
            let verb = if transfer.conditional {
                "may go"
            } else {
                "goes"
            };
            let target = match &transfer.target {
                Destination::Label(index) => format!("label ${}", self.operand(form, *index)),
                Destination::Absolute(index) => {
                    format!("the address ${}", self.operand(form, *index))
                }
                Destination::Register(address) => self.address(form, address),
                Destination::Memory(index) => format!("the value of memory access {index}"),
                Destination::Other => "another kind of target".into(),
            };
            writeln!(f, "  {verb} to {target}")?;
            if let Some(link) = transfer.link {
                writeln!(f, "  return address in {}", self.base(form, link))?;
            }
            if let Some(inverse) = transfer.inverse {
                writeln!(f, "  inverse {}", self.syntax.forms[inverse].form.name)?;
            }
        }
        Ok(())
    }
}

impl Display for TargetModel<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        writeln!(f, "target {}, triple {}", self.names.id, self.names.triple)?;
        let idioms = &self.idioms;
        let one = std::slice::from_ref;
        for (name, steps) in [
            ("nop", Some(one(&idioms.nop))),
            ("jump", Some(one(&idioms.jump))),
            ("jump to register", Some(one(&idioms.jump_register))),
            ("call", Some(&idioms.call[..])),
            ("call to register", idioms.call_register.as_deref()),
            ("return", Some(one(&idioms.ret))),
        ] {
            let text = steps.map_or("none".into(), |steps| {
                let steps = steps.iter().map(|idiom| self.idiom(idiom));
                steps.collect::<Vec<_>>().join("; ")
            });
            writeln!(f, "{name}: {text}")?;
        }
        for (form, model) in self.instructions.iter().enumerate() {
            self.write_form(f, form, model)?;
        }
        Ok(())
    }
}

impl Display for Access {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(match (self.read, self.write) {
            (false, Write::Never) => "unused",
            (true, Write::Never) => "read",
            (false, Write::Sometimes) => "may be written",
            (true, Write::Sometimes) => "read, may be written",
            (false, Write::Always) => "written",
            (true, Write::Always) => "read and written",
        })
    }
}
