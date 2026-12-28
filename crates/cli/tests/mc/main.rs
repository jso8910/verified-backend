//! Tests of the machine-code layer that `vb generate` writes, with LLVM's tools
//! built from it. `scripts/e2e.sh ISA mc` builds them and runs this.
mod assembler;
mod forms;
mod relocations;
mod tools;

use anyhow::Result;
use cli::with_model;
use tools::Tools;

#[test]
#[ignore = "needs LLVM's tools, run scripts/e2e.sh ISA mc"]
fn machine_code() -> Result<()> {
    let isa = std::env::var("VB_ISA").expect("VB_ISA names the ISA");
    with_model(&isa, |model, machine_number| {
        let tools = Tools::new(model);
        forms::check(model, &tools);
        forms::check_object(model, machine_number, &tools);
        relocations::check(model, machine_number, &tools);
        if tools.has_parser {
            assembler::check(model, &tools);
        } else {
            println!("not tested: assembling, because AsmParser/ is not generated yet");
        }
        Ok(())
    })
}
