//! Runs compiled functions in the simulator.
use std::path::Path;

use model::TargetModel;
use sim::Program;

use crate::{codegen::return_mir, tools::Tools};

/// Compiles a file of LLVM's assembly language or machine code text, and links
/// it. `arguments` are for `llc`.
pub fn compile(
    model: &TargetModel,
    tools: &Tools,
    name: &str,
    source: &str,
    arguments: &[&str],
) -> Program {
    let input = tools.write(name, source);
    let object = tools.path(&format!("{name}.o"));
    let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
    tools
        .llc(&[&output, arguments].concat(), &input)
        .succeeded();

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/c/link.ld");
    let elf = tools.path(&format!("{name}.elf"));
    let (script, output) = (script.to_str().unwrap(), elf.to_str().unwrap());
    // There is no _start, because the simulator calls single functions.
    let arguments = ["--entry=0", "-T", script, "-o", output];
    tools.run("ld.lld", &arguments, &[&object]).succeeded();
    let elf = std::fs::read(elf).unwrap();
    Program::load(&model.machine, &tools.abi, &elf).unwrap()
}

/// Calls a function and returns the contents of the result registers.
pub fn call(program: &Program, function: &str, arguments: &[u32]) -> Vec<u32> {
    let address = program.symbol(function).expect("is in the program");
    match program.call(address, arguments, 1_000_000) {
        Ok(call) => call.results,
        Err(failure) => panic!("{function}{arguments:x?}: {failure}"),
    }
}

/// Calls a function that only returns.
pub fn check(model: &TargetModel, tools: &Tools) {
    let text = return_mir(model);
    let source = format!("---\nname: nothing\nbody: |\n  bb.0:\n    {text}\n...\n");
    let pass = format!("-start-before={}-asm-printer", model.names.triple);
    let program = compile(model, tools, "run.mir", &source, &[&pass]);
    call(&program, "nothing", &[]);
}
