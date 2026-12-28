//! Tests the GlobalISel target scaffolding through `llc`.
use std::{
    collections::{BTreeSet, HashSet},
    fmt::Write as _,
    path::{Path, PathBuf},
};

use emit::{names, operands::layout};
use isa_abi::{
    elf::{AddendStorage, Formula},
    registers::{Preservation, RegisterRole},
};
use isa_spec::{
    isa_specification::ArchitecturalRegister, machine::Endianness, syntax::OperandKind,
};
use model::{IdiomOperand, TargetModel, Write};

use crate::tools::{ElfFile, Run, Tools};

pub fn check(model: &TargetModel, machine_number: u16, tools: &Tools) {
    check_unreachable(model, machine_number, tools);
    check_regbankselect(tools);
    check_registers(model, tools);
    check_asm_printer(model, tools);
    println!("codegen scaffolding checked");
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/codegen")
        .join(name)
}

/// MIR physical register spelling for `role`, e.g. `$r_sp`.
fn mir_reg(role: &RegisterRole) -> String {
    format!("${}", names::register(role).to_ascii_lowercase())
}

fn mir_reg_of(model: &TargetModel, register: ArchitecturalRegister) -> String {
    let role = model
        .abi
        .registers
        .get(register)
        .expect("register has an ABI role");
    mir_reg(role)
}

/// Checks that the tool failed with the message `expected`.
fn assert_error(run: &Run, expected: &str) {
    assert!(
        !run.success,
        "expected failure containing {expected:?}, but command succeeded:\n{}",
        run.output
    );
    assert!(
        run.errors.contains(expected),
        "expected {expected:?} in stderr:\n{}",
        run.errors
    );
}

/// Renders one `MachineInstr` in MIR syntax from `model`'s operand layout.
fn format_mir(model: &TargetModel, form_idx: usize, operands: &[String]) -> String {
    let layout = layout(model, form_idx);
    let opcode = names::opcode(model.syntax.forms[form_idx].form);
    let mut rendered: Vec<String> = layout
        .operands
        .iter()
        .map(|op| operands[op.operand].clone())
        .collect();
    for (register, access) in &model.instructions[form_idx].implicit {
        let register = mir_reg_of(model, *register);
        if access.needs_old_value() {
            rendered.push(format!("implicit {register}"));
        }
        if access.write != Write::Never {
            rendered.push(format!("implicit-def {register}"));
        }
    }
    let (defs, uses) = rendered.split_at(layout.results);
    let mut line = String::new();
    if !defs.is_empty() {
        write!(line, "{} = ", defs.join(", ")).unwrap();
    }
    line.push_str(&opcode);
    if !uses.is_empty() {
        write!(line, " {}", uses.join(", ")).unwrap();
    }
    line
}

/// Valid MIR operand values for `form_idx`, verified against `form.encode`.
fn default_operands(model: &TargetModel, form_idx: usize) -> Option<Vec<String>> {
    default_operands_with(model, form_idx, None)
}

/// Like [`default_operands`], fixing operand `fixed` to `(value, text)`.
fn default_operands_with(
    model: &TargetModel,
    form_idx: usize,
    fixed: Option<(usize, i64, String)>,
) -> Option<Vec<String>> {
    let form = &model.syntax.forms[form_idx];
    let facts = &model.instructions[form_idx];
    let mut choices: Vec<Vec<(i64, String)>> = vec![];
    for (op_idx, operand) in form.operands.iter().enumerate() {
        if let Some((idx, val, text)) = &fixed
            && *idx == op_idx
        {
            choices.push(vec![(*val, text.clone())]);
            continue;
        }
        let mut opts = vec![];
        match &operand.operand.kind {
            OperandKind::Register => {
                // Prefer allocatable registers so constrained classes encode cleanly.
                let regs = &facts.operands[op_idx].registers;
                for &(value, reg) in regs.iter().filter(|(_, r)| model.is_allocatable(*r)) {
                    opts.push((value, mir_reg_of(model, reg)));
                }
                for &(value, reg) in regs.iter().filter(|(_, r)| !model.is_allocatable(*r)) {
                    opts.push((value, mir_reg_of(model, reg)));
                }
            }
            OperandKind::Names(entries) => {
                for &(value, _) in entries {
                    opts.push((i64::from(value), value.to_string()));
                }
            }
            OperandKind::RegisterList => {
                if let Some(&(bit, _)) = facts.operands[op_idx].registers.first() {
                    let mask = 1i64 << bit;
                    opts.push((mask, mask.to_string()));
                }
            }
            _ => {
                for candidate in [0, 4, 1, -4] {
                    if operand.encode(candidate).is_ok() {
                        opts.push((candidate, candidate.to_string()));
                    }
                }
            }
        }
        if opts.is_empty() {
            return None;
        }
        choices.push(opts);
    }

    // Try the first choice for each operand, falling back to a bounded search
    // if an encoding constraint rejects the default combination.
    let mut values: Vec<i64> = choices.iter().map(|c| c[0].0).collect();
    let mut texts: Vec<String> = choices.iter().map(|c| c[0].1.clone()).collect();
    if form.encode(&values).is_ok() {
        return Some(texts);
    }
    for op_idx in 0..choices.len() {
        for (val, text) in &choices[op_idx] {
            values[op_idx] = *val;
            texts[op_idx] = text.clone();
            if form.encode(&values).is_ok() {
                return Some(texts);
            }
        }
        values[op_idx] = choices[op_idx][0].0;
        texts[op_idx] = choices[op_idx][0].1.clone();
    }
    None
}

/// Renders an `Idiom` as a MIR instruction, substituting `arg` for `Argument`.
fn format_idiom(model: &TargetModel, idiom: &model::Idiom, arg: Option<&str>) -> String {
    let form = &model.syntax.forms[idiom.form];
    let facts = &model.instructions[idiom.form];
    let operands: Vec<String> = idiom
        .operands
        .iter()
        .enumerate()
        .map(|(op_idx, op)| match op {
            IdiomOperand::Argument => arg.expect("idiom expects an argument").into(),
            IdiomOperand::Value(value) => {
                if form.operands[op_idx].operand.kind == OperandKind::Register {
                    let &(_, reg) = facts.operands[op_idx]
                        .registers
                        .iter()
                        .find(|(v, _)| v == value)
                        .expect("idiom register exists");
                    mir_reg_of(model, reg)
                } else {
                    value.to_string()
                }
            }
        })
        .collect();
    format_mir(model, idiom.form, &operands)
}

fn check_unreachable(model: &TargetModel, machine_number: u16, tools: &Tools) {
    let input = fixture("unreachable.ll");
    for opt in ["-O0", "-O2"] {
        let asm = tools.llc(&[opt, "-filetype=asm", "-o", "-"], &input);
        asm.succeeded();
        assert!(asm.output.contains("empty:"), "{opt}:\n{}", asm.output);

        let obj_path = tools.path(&format!("unreachable{opt}.o"));
        let obj = tools.llc(
            &[opt, "-filetype=obj", "-o", obj_path.to_str().unwrap()],
            &input,
        );
        obj.succeeded();
        let elf = ElfFile::read(&obj_path);
        assert_eq!(elf.machine, machine_number);
        assert_eq!(elf.flags, model.abi.elf.flags);
        assert_eq!(
            elf.big_endian,
            model.machine.data_endianness == Endianness::Big
        );
        assert!(
            elf.symbols.iter().any(|s| s == "empty"),
            "missing symbol `empty`: {:?}",
            elf.symbols
        );
    }
}

fn check_regbankselect(tools: &Tools) {
    let input = fixture("regbankselect.mir");
    let run = tools.llc(
        &[
            "-run-pass=regbankselect",
            // There are no rules for legal instructions yet.
            "-disable-gisel-legality-check",
            "-verify-machineinstrs",
            "-o",
            "-",
        ],
        &input,
    );
    run.succeeded();
    assert!(
        run.output.contains("regBankSelected: true"),
        "{}",
        run.output
    );
    for expected in [":gpr(s32)", ":gpr(s1)", ":gpr(p0)"] {
        assert!(
            run.output.contains(expected),
            "missing {expected} in:\n{}",
            run.output
        );
    }
}

/// The registers that LLVM's verifier calls undefined when a function with
/// `live_ins` runs `first` and then reads every register in `reads`. LLVM never
/// calls a reserved register undefined.
fn undefined_registers(
    tools: &Tools,
    frame_pointer: &str,
    live_ins: &[String],
    first: &str,
    reads: &[String],
) -> BTreeSet<String> {
    let live_ins = match live_ins {
        [] => String::new(),
        _ => format!("    liveins: {}\n", live_ins.join(", ")),
    };
    let reads: String = reads
        .iter()
        .map(|register| format!("    KILL implicit {register}\n"))
        .collect();
    let mir = format!(
        "---\nname: registers\ntracksRegLiveness: true\nbody: |\n  bb.0:\n\
         {live_ins}    {first}\n{reads}...\n"
    );
    let path = tools.write("registers.mir", &mir);
    let frame_pointer = format!("-frame-pointer={frame_pointer}");
    let arguments = [
        "-run-pass=none",
        "-verify-machineinstrs",
        &frame_pointer,
        "-o",
        "-",
    ];
    let run = tools.llc(&arguments, &path);
    let mut undefined = BTreeSet::new();
    let mut lines = run.errors.lines();
    while let Some(line) = lines.next() {
        if !line.starts_with("*** Bad machine code") {
            continue;
        }
        assert!(
            line.contains("Using an undefined physical register"),
            "{}",
            run.errors
        );
        let operand = lines.find(|line| line.starts_with("- operand")).unwrap();
        undefined.insert(operand.rsplit(' ').next().unwrap().to_owned());
    }
    assert_eq!(run.success, undefined.is_empty(), "{}", run.errors);
    undefined
}

fn check_registers(model: &TargetModel, tools: &Tools) {
    let registers = &model.abi.registers;
    let is_reserved = |role: &RegisterRole| role.preservation == Preservation::Reserved;
    let all: Vec<_> = registers.roles.iter().map(mir_reg).collect();
    let usable = || registers.roles.iter().filter(|role| !is_reserved(role));
    let live_ins: Vec<_> = usable().map(mir_reg).collect();

    // Without live-ins, exactly the registers that aren't reserved are undefined.
    let mut expected: BTreeSet<_> = live_ins.iter().cloned().collect();
    let undefined = |frame_pointer| undefined_registers(tools, frame_pointer, &[], "KILL", &all);
    assert_eq!(undefined("none"), expected);
    expected.remove(&mir_reg_of(model, registers.frame_pointer));
    assert_eq!(undefined("all"), expected);

    // After a call, only the registers that the callee preserves have a value.
    let clobbered = usable()
        .filter(|role| role.preservation != Preservation::Callee)
        .map(mir_reg)
        .collect();
    let undefined = undefined_registers(tools, "none", &live_ins, "KILL csr", &all);
    assert_eq!(undefined, clobbered);

    // Only a register that the callee preserves has to be saved.
    for (preservation, saved) in [(Preservation::Caller, false), (Preservation::Callee, true)] {
        let role = usable().find(|r| r.register.width == 32 && r.preservation == preservation);
        let register = mir_reg(role.expect("the ABI has such a register"));
        let mir = format!(
            "---\nname: clobber\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
             dead {register} = IMPLICIT_DEF\n...\n"
        );
        let path = tools.write("clobber.mir", &mir);
        let arguments = ["-run-pass=prolog-epilog", "-frame-pointer=none", "-o", "-"];
        let run = tools.llc(&arguments, &path);
        if saved {
            assert_error(&run, "unit 16");
        } else {
            run.succeeded();
        }
    }
}

fn is_immediate(kind: &OperandKind) -> bool {
    matches!(
        kind,
        OperandKind::Immediate { .. } | OperandKind::Rotated { .. }
    )
}

fn check_asm_printer(model: &TargetModel, tools: &Tools) {
    let mut body = String::new();
    let mut expected_asm = vec![];

    // 1. An instruction with a non-zero immediate constant.
    let imm_case = model
        .syntax
        .forms
        .iter()
        .enumerate()
        .find_map(|(fi, form)| {
            for (oi, op) in form.operands.iter().enumerate() {
                if is_immediate(&op.operand.kind) {
                    for val in [42, 16, 4] {
                        if op.encode(val).is_ok()
                            && let Some(ops) =
                                default_operands_with(model, fi, Some((oi, val, val.to_string())))
                        {
                            return Some((fi, ops, val));
                        }
                    }
                }
            }
            None
        });
    let (imm_fi, imm_ops, imm_val) = imm_case.expect("target has an immediate instruction");
    writeln!(body, "    {}", format_mir(model, imm_fi, &imm_ops)).unwrap();

    // 2. Every relocation operator in the ABI, carried via MIR target-flags.
    let mut seen_ops = HashSet::new();
    for (rel_idx, rel) in model.abi.elf.relocations.iter().enumerate() {
        let Some(op_str) = rel.operator.as_deref() else {
            continue;
        };
        // An operand such as RISC-V's `%pcrel_lo` names the instruction with the
        // high part, not the symbol.
        if seen_ops.contains(op_str) || rel.formula == Formula::SameAsHighPart {
            continue;
        }
        let found = model
            .instructions
            .iter()
            .enumerate()
            .find_map(|(fi, facts)| {
                let defaults = default_operands(model, fi)?;
                let oi = facts
                    .operands
                    .iter()
                    .position(|o| o.relocations.contains(&rel_idx))?;
                Some((fi, oi, defaults))
            });
        let Some((fi, oi, mut ops)) = found else {
            continue;
        };
        let flag = names::target_flag_name(op_str);
        ops[oi] = format!("target-flags({flag}) @sym");
        writeln!(body, "    {}", format_mir(model, fi, &ops)).unwrap();
        expected_asm.push(op_str.to_owned());
        seen_ops.insert(op_str);
    }

    // 3. GlobalAddress (+ offset), ExternalSymbol, BlockAddress, CPI, JTI.
    let sym_case = find_symbol_form(model).expect("target has a relocatable instruction operand");
    let (sym_fi, sym_oi, sym_defaults, sym_flag) = sym_case;
    let with_flag = |expr: &str| match &sym_flag {
        Some(flag) => format!("target-flags({flag}) {expr}"),
        None => expr.to_owned(),
    };
    let mut sym_operands = vec![
        with_flag("@sym"),
        with_flag("&ext_sym"),
        with_flag("blockaddress(@asm_test, %ir-block.target)"),
        with_flag("%const.0"),
        with_flag("%jump-table.0"),
    ];
    if model.abi.elf.addends == AddendStorage::Record {
        sym_operands.push(with_flag("@sym + 4"));
    }
    for operand in sym_operands {
        let mut ops = sym_defaults.clone();
        ops[sym_oi] = operand;
        writeln!(body, "    {}", format_mir(model, sym_fi, &ops)).unwrap();
    }

    // 4. MachineBasicBlock operand via the jump idiom. LLVM takes RV32IM's
    // `jal zero` for a call and would leave out the label of a block that only
    // it reaches, so the block also has itself as a predecessor.
    let jump = format_idiom(model, &model.idioms.jump, Some("%bb.1"));
    writeln!(body, "    {jump}").unwrap();

    let nop = format_idiom(model, &model.idioms.nop, None);
    let mir = format!(
        "--- |\n  @sym = external global i32\n  define void @asm_test() {{\n  entry:\n    \
         br label %target\n  target:\n    unreachable\n  }}\n...\n---\n\
         name: asm_test\nconstants:\n  - id: 0\n    value: 'i32 305419896'\n    alignment: 4\n\
         jumpTable:\n  kind: block-address\n  entries:\n    - id: 0\n      blocks: [ '%bb.1' ]\n\
         body: |\n  bb.0.entry:\n    successors: %bb.1\n{body}\n  \
         bb.1.target (ir-block-address-taken %ir-block.target):\n    \
         successors: %bb.1\n    {nop}\n...\n"
    );
    let path = tools.write("asm-printer.mir", &mir);
    let pass = format!("-start-before={}-asm-printer", model.names.triple);

    let asm = tools.llc(&[&pass, "-filetype=asm", "-o", "-"], &path);
    asm.succeeded();
    let imm_text = imm_val.to_string();
    for needle in [imm_text.as_str(), "sym", "ext_sym", "CPI", "JTI"] {
        assert!(
            asm.output.contains(needle),
            "missing {needle:?} in asm:\n{}",
            asm.output
        );
    }
    assert!(
        asm.output.contains("305419896") || asm.output.contains("12345678"),
        "missing constant pool value in asm:\n{}",
        asm.output
    );
    if model.abi.elf.addends == AddendStorage::Record {
        assert!(
            asm.output.contains("sym+4") || asm.output.contains("sym + 4"),
            "missing offset in asm:\n{}",
            asm.output
        );
    }
    for op_str in &expected_asm {
        assert!(
            asm.output.contains(op_str),
            "missing operator {op_str:?} in asm:\n{}",
            asm.output
        );
    }

    let obj_path = tools.path("asm-printer.o");
    let obj = tools.llc(
        &[&pass, "-filetype=obj", "-o", obj_path.to_str().unwrap()],
        &path,
    );
    obj.succeeded();
    let elf = ElfFile::read(&obj_path);
    assert!(!elf.text.is_empty());
    assert!(elf.relocations > 0, "expected relocations in .text");

    // 5. A pseudo-instruction reaching AsmPrinter must report an error.
    let sp = mir_reg_of(model, model.abi.registers.stack_pointer);
    let pseudo_mir = format!(
        "---\nname: pseudo_err\nbody: |\n  bb.0:\n    \
         ADJCALLSTACKDOWN 0, 0, implicit-def {sp}, implicit {sp}\n...\n"
    );
    let pseudo_path = tools.write("pseudo-err.mir", &pseudo_mir);
    let run = tools.llc(&[&pass, "-filetype=asm", "-o", "-"], &pseudo_path);
    assert_error(&run, "pseudo-instruction reached");
}

/// Finds a form and operand that can hold a symbol relocation, preferring a
/// non-branch plain absolute relocation and falling back to an operator or
/// PC-relative one.
fn find_symbol_form(model: &TargetModel) -> Option<(usize, usize, Vec<String>, Option<String>)> {
    let mut best = None;
    let mut best_rank = (true, u8::MAX);
    for (fi, facts) in model.instructions.iter().enumerate() {
        let Some(defaults) = default_operands(model, fi) else {
            continue;
        };
        for (oi, op) in facts.operands.iter().enumerate() {
            for &rel_idx in &op.relocations {
                let rel = &model.abi.elf.relocations[rel_idx];
                if rel.formula == Formula::SameAsHighPart {
                    continue;
                }
                let kind_rank = match (rel.formula, rel.operator.is_none()) {
                    (Formula::Absolute, true) => 0,
                    (Formula::Absolute, false) => 1,
                    (Formula::PcRelative, true) => 2,
                    _ => 3,
                };
                let rank = (facts.transfer.is_some(), kind_rank);
                if rank < best_rank {
                    let flag = rel.operator.as_deref().map(names::target_flag_name);
                    best = Some((fi, oi, defaults.clone(), flag));
                    best_rank = rank;
                }
            }
        }
    }
    best
}
