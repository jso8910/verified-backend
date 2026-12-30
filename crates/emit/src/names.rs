//! C++ names for the parts of a target.
//!
//! TableGen puts all records in one namespace, with many of LLVM's own, such as
//! `COPY`. The prefixes keep a target's names apart from those and from each
//! other.
use std::collections::HashMap;

use isa_abi::registers::{RegisterRole, ReturnAddress};
use isa_spec::{isa_specification::ArchitecturalRegister, machine::Endianness, syntax::AsmForm};
use model::TargetModel;

/// Enumerator of a register, such as `R_SP`.
pub fn register(role: &RegisterRole) -> String {
    format!("R_{}", identifier(&role.name))
}

/// Enumerator of the register, which must have a role in the ABI.
pub fn register_of(model: &TargetModel, register: ArchitecturalRegister) -> Result<String, String> {
    let role = model.abi.registers.get(register);
    role.map(self::register).ok_or_else(|| {
        let id = register.identifier;
        format!("the ABI gives register {id} no name")
    })
}

/// Enumerator of the return-address register, or `NoRegister` when calls place
/// it on the stack.
pub(crate) fn return_address(model: &TargetModel) -> Result<String, String> {
    match model.abi.registers.return_address {
        ReturnAddress::Register(register) => register_of(model, register),
        ReturnAddress::Stack { .. } => Ok(format!("{}::NoRegister", model.names.id)),
    }
}

/// Enumerator of the program counter, or `NoRegister` if the ABI gives it no
/// name.
pub(crate) fn program_counter(model: &TargetModel) -> String {
    match model.abi.registers.get(model.machine.isa.pc) {
        Some(role) => register(role),
        None => format!("{}::NoRegister", model.names.id),
    }
}

/// MIR target-flag name for a relocation operator such as `%hi`.
pub fn target_flag_name(operator: &str) -> String {
    let clean = |c: char| match c {
        c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
        _ => '-',
    };
    let body: String = operator
        .trim_start_matches('%')
        .chars()
        .map(clean)
        .collect();
    format!("vb-{body}")
}

/// Opcode of the LLVM instruction for an assembly form, such as `I_ADD`.
pub fn opcode(form: &AsmForm) -> String {
    format!("I_{}", identifier(&form.name))
}

/// How a rule is named where only capital letters, digits and `_` are possible, such as
/// `P_BRANCH_EQ`.
pub fn pseudo(name: &str) -> String {
    format!("P_{}", identifier(name))
}

fn identifier(name: &str) -> String {
    let valid = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    name.to_uppercase().chars().map(valid).collect()
}

/// Enumerator of `llvm::endianness`.
pub fn byte_order(order: Endianness) -> &'static str {
    match order {
        Endianness::Little => "little",
        Endianness::Big => "big",
    }
}

/// `text` as a C++ string literal.
pub fn string(text: &str) -> String {
    let escape = |c: char| match c {
        '"' | '\\' => format!("\\{c}"),
        // At most three octal digits, so a digit after it is not part of it.
        c if !(' '..='~').contains(&c) => {
            let mut buffer = [0; 4];
            let bytes = c.encode_utf8(&mut buffer).bytes();
            bytes.map(|byte| format!("\\{byte:03o}")).collect()
        }
        c => c.into(),
    };
    format!("\"{}\"", text.chars().map(escape).collect::<String>())
}

/// Different registers or forms must not get the same name.
pub fn check(model: &TargetModel) -> Result<(), String> {
    let registers = model.abi.registers.roles.iter();
    let registers = registers.map(|role| (register(role), &role.name));
    let forms = model.syntax.forms.iter().map(|form| form.form);
    let forms = forms.map(|form| (opcode(form), &form.name));
    let mut seen = HashMap::new();
    for (name, source) in registers.chain(forms) {
        if let Some(other) = seen.insert(name.clone(), source) {
            return Err(format!(
                "`{other}` and `{source}` both become {name} in C++"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(string(r#"a"b\"#), r#""a\"b\\""#);
        assert_eq!(string("\t1é"), r#""\0111\303\251""#);
    }

    #[test]
    fn target_flag_names_are_valid_mir_identifiers() {
        assert_eq!(target_flag_name("%hi"), "vb-hi");
        assert_eq!(target_flag_name("%pcrel_hi"), "vb-pcrel-hi");
        assert_eq!(target_flag_name("lo"), "vb-lo");
    }
}
