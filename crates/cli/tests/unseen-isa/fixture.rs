// **⚠ Fixture is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. The rules: "The ISA that nobody used" in docs/decisions.md of verified-backend.

use cli::unseen::Target;
use isa_abi::Abi;
use isa_spec::machine::Machine;

pub const NAME: &str = "unseenfixture";
pub const ADD: &str = "UNSEEN_ADD";
pub const REGISTER: &str = "unseenreg15";

pub const TARGETS: &[Target] = &[Target {
    name: NAME,
    warning_name: "Fixture",
    specification,
}];

/// Reuse the smallest fixed-width toy with a complete target model. Change
/// names only on this separate machine, so a disclosure is easy to identify.
fn specification() -> (Machine, Abi) {
    let (mut machine, mut abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
    machine.name = NAME.into();
    for instruction in &mut machine.isa.instructions {
        if instruction.name == "add" {
            instruction.name = ADD.to_ascii_lowercase();
        }
    }
    for form in &mut machine.syntax.forms {
        if form.instruction == "add" {
            form.instruction = ADD.to_ascii_lowercase();
            form.name = ADD.into();
            form.text = form.text.replacen("add", &form.instruction, 1);
        }
    }
    for role in &mut abi.registers.roles {
        role.name = format!("unseenreg{}", role.register.identifier);
    }
    (machine, abi)
}
