//! Tests of the machine-code layer that `vb generate` writes, with LLVM's tools
//! built from it. `scripts/e2e.sh ISA mc` builds them and runs this.
mod assembler;
mod calls;
mod clang;
mod codegen;
mod forms;
mod frames;
mod relocations;
mod rules;
mod run;
mod select;
mod tools;

use anyhow::Result;
use cli::with_model;
use tools::Tools;

#[test]
#[ignore = "needs LLVM's tools, run scripts/e2e.sh ISA mc"]
fn machine_code() -> Result<()> {
    let isa = std::env::var("VB_ISA").expect("VB_ISA names the ISA");
    with_model(&isa, |model, machine_number| {
        let tools = Tools::new(model, machine_number);
        clang::check(model.abi, &tools);
        calls::check(model, &tools);
        codegen::check(model, machine_number, &tools);
        rules::check(&isa, model, &tools);
        run::check(model, &tools);
        frames::check(model, &tools);
        select::check(model, &tools);
        forms::check(model, &tools);
        forms::check_object(model, machine_number, &tools);
        relocations::check(model, machine_number, &tools);
        assembler::check(&isa, model, &tools);
        Ok(())
    })
}
