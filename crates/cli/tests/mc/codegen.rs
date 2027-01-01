//! Tests the GlobalISel target scaffolding through `llc`.
use std::{
    collections::{BTreeSet, HashSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    slice,
};

use emit::{names, operands::layout};
use isa_abi::{
    elf::{AddendStorage, Formula},
    registers::{Preservation, RegisterRole, ReturnAddress},
};
use isa_spec::{
    isa_specification::ArchitecturalRegister, machine::Endianness, syntax::OperandKind,
};
use model::{IdiomOperand, TargetModel, Write};
use rules::idiom::address_registers;

use crate::tools::{ElfFile, Run, Tools, decode};

pub fn check(model: &TargetModel, machine_number: u16, tools: &Tools) {
    check_unreachable(model, machine_number, tools);
    check_verified(tools);
    check_regbankselect(tools);
    check_moves(model, machine_number, tools);
    check_registers(model, tools);
    check_asm_printer(model, tools);
    check_idioms(model, tools);
    println!("codegen scaffolding checked");
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/codegen")
        .join(name)
}

/// MIR physical register spelling for `role`, e.g. `$r_sp`.
fn mir_reg(role: &RegisterRole) -> String {
    format!("${}", names::register(role).to_ascii_lowercase())
}

pub fn mir_reg_of(model: &TargetModel, register: ArchitecturalRegister) -> String {
    let role = model
        .abi
        .registers
        .get(register)
        .expect("register has an ABI role");
    mir_reg(role)
}

/// The same as [`assert_error`], and checks that LLVM does not call it a crash.
pub fn assert_clear_error(run: &Run, expected: &str) {
    assert_error(run, expected);
    let is_crash = run.errors.contains("submit a bug report");
    assert!(!is_crash, "{}", run.errors);
}

/// Checks that the compiler stopped at a mistake of its own. It can end with a
/// signal then.
pub fn assert_internal_error(run: Result<Run, String>, expected: &str) {
    let errors = match run {
        Ok(run) if run.success => panic!("no error {expected:?}"),
        Ok(run) => run.errors,
        Err(errors) => errors,
    };
    assert!(errors.contains(expected), "no {expected:?} in {errors}");
}

/// Checks that the tool failed with the message `expected`.
pub fn assert_error(run: &Run, expected: &str) {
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

/// Checks that operations without rules, which LLVM cannot write with others, are
/// clear errors.
fn check_operations(compile: &impl Fn(&[&str], &Path) -> Run, tools: &Tools) {
    let trap = "void f(int x) {\n  if (x)\n    __builtin_trap();\n}\n";
    let trap = tools.write("trap.c", trap);
    // Only debug information says in which line it is. That about lines is enough.
    for (options, place) in [
        ([].as_slice(), "trap.c:1:6: "),
        (&["-gline-tables-only"], "trap.c:3:5: "),
    ] {
        let run = compile(options, &trap);
        assert_clear_error(&run, "__builtin_trap is not supported");
        assert!(run.errors.contains(place), "{}", run.errors);
    }
    let sanitizer = ["-fsanitize=signed-integer-overflow", "-fsanitize-trap=all"];
    let long = "unsigned long long f(void)";
    let fence = "a fence such as __atomic_thread_fence is not supported";
    for (code, options, message) in [
        (
            "int f(int x) { return x + 1; }".to_owned(),
            sanitizer.as_slice(),
            "a trap of a sanitizer is not supported",
        ),
        (
            "void f(void) { __atomic_thread_fence(5); }".to_owned(),
            &[],
            fence,
        ),
        (
            "void f(void) { __atomic_signal_fence(5); }".to_owned(),
            &[],
            fence,
        ),
        (
            "void f(void) { __sync_synchronize(); }".to_owned(),
            &[],
            fence,
        ),
        (
            format!("{long} {{ return __builtin_readcyclecounter(); }}"),
            &[],
            "__builtin_readcyclecounter is not supported",
        ),
        (
            format!("{long} {{ return __builtin_readsteadycounter(); }}"),
            &[],
            "__builtin_readsteadycounter is not supported",
        ),
        (
            "int f(void) { return __builtin_flt_rounds(); }".to_owned(),
            &[],
            "__builtin_flt_rounds is not supported",
        ),
    ] {
        let file = tools.write("operation.c", &code);
        assert_clear_error(&compile(options, &file), message);
    }

    // In LLVM IR, because `long double` has 128 bits only on some targets.
    let two = |operation: &str| format!("%r = {operation} fp128 %a, %b\n  store fp128 %r, ptr %p");
    let call = |name: &str, arguments: &str| {
        format!("%r = call fp128 @llvm.{name}.f128({arguments})\n  store fp128 %r, ptr %p")
    };
    let one = |name: &str| call(name, "fp128 %a");
    let both = |name: &str| call(name, "fp128 %a, fp128 %b");
    let mut operations = vec![
        two("fadd"),
        two("fsub"),
        two("fmul"),
        two("fdiv"),
        two("frem"),
        call("fma", "fp128 %a, fp128 %b, fp128 %a"),
        one("sqrt"),
        both("maxnum"),
        both("minnum"),
        both("maximumnum"),
        both("minimumnum"),
        one("ceil"),
        one("floor"),
        one("rint"),
        one("nearbyint"),
        one("trunc"),
        both("pow"),
        one("round"),
        one("roundeven"),
        "%r = fneg fp128 %a\n  store fp128 %r, ptr %p".to_owned(),
        one("fabs"),
        "%c = fcmp olt fp128 %a, %b\n  store i1 %c, ptr %p".to_owned(),
    ];
    for (instruction, other) in [("fptrunc", "double"), ("fptosi", "i32"), ("fptoui", "i64")] {
        let code = format!("%r = {instruction} fp128 %a to {other}\n  store {other} %r, ptr %p");
        operations.push(code);
    }
    for (instruction, other) in [("fpext", "float"), ("sitofp", "i32"), ("uitofp", "i64")] {
        let code = format!(
            "%x = load {other}, ptr %q\n  \
             %r = {instruction} {other} %x to fp128\n  store fp128 %r, ptr %p"
        );
        operations.push(code);
    }
    let write = |operation: &str| {
        let code = format!(
            "define void @f(ptr %p, ptr %q) {{\n  %a = load fp128, ptr %p\n  \
             %b = load fp128, ptr %q\n  {operation}\n  ret void\n}}\n"
        );
        tools.write("long-double.ll", &code)
    };
    for operation in operations {
        // The error has LLVM's name of the operation.
        let name = match operation.split_once('@') {
            Some((_, call)) => call.split(".f128").next(),
            None => {
                let last = operation.lines().rev().nth(1).unwrap_or(&operation);
                last.trim_start().split(' ').nth(2)
            }
        };
        let what = "a calculation with 128-bit floating point is not supported";
        let message = format!("in function 'f': {what} ({})", name.unwrap());
        assert_clear_error(&compile(&[], &write(&operation)), &message);
    }
    // A later pass finds this one.
    let constant = write("store fp128 0xL00000000000000003FFF000000000000, ptr %p");
    let run = compile(&[], &constant);
    assert_clear_error(&run, "in function 'f': this operation is not supported: ");
    assert_clear_error(&run, "G_FCONSTANT");
}

/// A loop over two arrays counts two addresses at most, and has no counter of its own.
/// Without the answers about the processor and LoopTermFold, it would have one.
pub fn check_loop(tools: &Tools) {
    let source = "int dot(const int *a, const int *b, int n) {\n\
                  int s = 0;\n\
                  for (int i = 0; i < n; i++) s += a[i] * b[i];\n\
                  return s;\n\
                  }\n";
    let ir = tools.path("loop.ll");
    let options = ["-O2", "-S", "-emit-llvm", "-o", ir.to_str().unwrap()];
    tools
        .clang(&options, &tools.write("loop.c", source))
        .succeeded();
    let run = tools.llc(&["-O2", "-stop-after=codegenprepare", "-o", "-"], &ir);
    run.succeeded();
    // The sum, and what else changes in each round.
    let lines: Vec<_> = run.output.lines().map(str::trim).collect();
    let text = lines.join("\n");
    let blocks: Vec<_> = text.split("\n\n").collect();
    let is_loop = |block: &&&str| block.contains("load i32") && block.contains(" = phi ");
    let found: Vec<_> = blocks.iter().filter(is_loop).collect();
    let [block] = found[..] else {
        panic!("not one loop: {}", run.output);
    };
    let count = block.matches(" = phi ").count();
    assert!((2..=3).contains(&count), "{block}");
}

/// LLVM relies on it that a register alone is a legal address, also for a type with parts
/// that no offset reaches. Otherwise these programs stop CodeGenPrepare and
/// LoopStrengthReduce.
pub fn check_plain_addresses(tools: &Tools) {
    let choice = "define void @choice(i1 %c, ptr %p, ptr %q, ptr %to) {
  %from = select i1 %c, ptr %p, ptr %q
  %value = load TYPE, ptr %from, align 4
  store TYPE %value, ptr %to, align 4
  ret void
}
";
    let copies = "define void @copies(ptr %p, ptr %q, i32 %n) {
entry:
  br label %loop
loop:
  %i = phi i32 [0, %entry], [%next, %loop]
  %from = getelementptr TYPE, ptr %p, i32 %i
  %to = getelementptr TYPE, ptr %q, i32 %i
  %value = load TYPE, ptr %from, align 4
  store TYPE %value, ptr %to, align 4
  %next = add nuw nsw i32 %i, 1
  %is_last = icmp eq i32 %next, %n
  br i1 %is_last, label %end, label %loop
end:
  ret void
}
";
    let architecture = tools.triple().split('-').next().unwrap();
    let no_offsets = format!("-{architecture}-test-no-offsets");
    for (name, source) in [("choice", choice), ("copies", copies)] {
        // The last words of the vector are 4092 bytes away.
        for (kind, r#type) in [("vector", "<1024 x i32>"), ("long", "i64")] {
            let source = source.replace("TYPE", r#type);
            let file = tools.write(&format!("{name}-{kind}.ll"), &source);
            tools.llc(&["-O2", "-o", "-"], &file).succeeded();
            let options = ["-O2", "-o", "-", no_offsets.as_str()];
            tools.llc(&options, &file).succeeded();
        }
    }
}

/// Checks that nothing unsupported is ignored without a message.
pub fn check_unsupported(model: &TargetModel, tools: &Tools) {
    let variable = tools.write(
        "thread-local.c",
        "_Thread_local int x;\nint f(void) { return x; }",
    );
    let compile = |arguments: &[&str], file: &Path| {
        let output = tools.path("unsupported.o");
        let fixed = ["-O1", "-c", "-o", output.to_str().unwrap()];
        tools.clang(&[&fixed, arguments].concat(), file)
    };
    let message = "thread-local storage is not supported for the current target";
    assert_error(&compile(&[], &variable), message);
    // Other front ends do not ask Clang.
    let variable = tools.write("thread-local.ll", "@x = thread_local global i32 0\n");
    let message = "thread-local variables are not supported: x";
    assert_error(&tools.llc(&["-o", "-"], &variable), message);
    // Another file defines this one.
    let used = "@x = external thread_local global i32\n@p = global ptr @x\n";
    let used = tools.write("used-thread-local.ll", used);
    assert_error(&tools.llc(&["-o", "-"], &used), message);

    // An intrinsic function that only some targets have.
    let pointer = "define ptr @f() {\n%p = call ptr @llvm.thread.pointer.p0()\nret ptr %p\n}\n";
    let run = tools.llc(&["-o", "-"], &tools.write("intrinsic.ll", pointer));
    assert_clear_error(&run, "in function 'f': this operation is not supported: ");
    assert_clear_error(&run, "@llvm.thread.pointer");

    // Some sanitizers only declare one, and nothing uses it.
    let unused = "int f(int x) { return x; }";
    let unused = tools.write("unused-thread-local.c", unused);
    compile(&["-O0", "-fsanitize-coverage=trace-pc"], &unused).succeeded();

    check_operations(&compile, tools);

    let stack = model.abi.stack_alignment;
    for alignment in [2 * stack, 32] {
        let aligned =
            format!("void g(void *);\nvoid f(void) {{ _Alignas({alignment}) char x[32]; g(x); }}");
        let message = "in function 'f': a stack object needs more alignment than the stack has";
        assert_clear_error(&compile(&[], &tools.write("aligned.c", &aligned)), message);
    }
    // LLVM may choose the alignment of these, so it must choose one that the
    // stack has. Without `align`, it takes the alignment that it prefers.
    let types = "i1 | i8 | i16 | i24 | i32 | i48 | i64 | i96 | i128 | i256 | half | float \
                 | double | ptr | [3 x i8] | { i8 } | { i16, i16 } | { i64, i8 } \
                 | [2 x { double }] | <2 x i8> | <4 x i32> | <5 x i64> | <8 x double> \
                 | <4 x ptr> | { i8, <4 x i32> }";
    // C has this type only if `long double` is that large.
    let long_double = (model.abi.data.long_double.size == 16).then_some("fp128");
    for ty in types.split(" | ").chain(long_double) {
        let ir = format!(
            "declare void @g(ptr)\ndefine void @f() {{\n\
             %x = alloca {ty}\ncall void @g(ptr %x)\nret void\n}}\n"
        );
        let run = tools.llc(&["-o", "-"], &tools.write("local.ll", &ir));
        assert!(run.success, "{ty}: {}", run.errors);
    }

    let two = "typedef int two __attribute__((vector_size(8)));";
    // Larger ones can be passed in memory, which works.
    let call = "in function 'f': passing vectors to functions is not supported yet";
    let result = "two g(void);\nvoid f(two *a) { *a = g(); }";
    for (name, function, messages) in [
        (
            "sum",
            "void f(two *a, two *b) { *a = *a + *b; }",
            [
                " = G_ADD ",
                "in function 'f': this operation is not supported: ",
            ],
        ),
        ("argument", "void f(two a) {}", [call; 2]),
        ("result", "two f(two *a) { return *a; }", [call; 2]),
        ("call", "void g(two);\nvoid f(two *a) { g(*a); }", [call; 2]),
        ("call-result", result, [call; 2]),
    ] {
        let source = tools.write(&format!("vector-{name}.c"), &format!("{two}\n{function}"));
        let run = compile(&[], &source);
        for message in messages {
            assert_clear_error(&run, message);
        }
    }

    // Several elements share a byte. Clang and LLVM disagree about the size of 9.
    for count in [2, 8, 9] {
        let ty = format!("_Bool bits __attribute__((ext_vector_type({count})))");
        for code in [
            format!("typedef {ty};"),
            format!("extern {ty};"),
            format!("typedef {ty}; bits x[2] = {{{{1}}, {{1}}}};"),
            format!("typedef {ty}; struct s {{ char c; bits x; }} y;"),
            format!("typedef {ty}; int size = sizeof(bits);"),
            format!("typedef {ty}; void f(bits *a, bits *b) {{ *a = *b; }}"),
            format!("typedef {ty}; _Bool f(bits *a, int i) {{ return (*a)[i]; }}"),
        ] {
            let source = tools.write("vector-bits.c", &code);
            for level in ["-O0", "-O2"] {
                let run = compile(&[level], &source);
                assert_error(&run, "error: vectors of _Bool are not supported");
                assert!(
                    !run.errors.contains("PLEASE submit"),
                    "{code}: {}",
                    run.errors
                );
            }
        }
    }
    // Other front ends do not ask Clang.
    let elements = "define i1 @f(ptr %p, i32 %i) {\n%v = load <8 x i1>, ptr %p\n\
                    %e = extractelement <8 x i1> %v, i32 %i\nret i1 %e\n}\n";
    let run = tools.llc(&["-o", "-"], &tools.write("vector-bits.ll", elements));
    assert_clear_error(&run, "this operation is not supported: ");

    let plain = tools.write("plain.c", "extern int x;\nint f(void) { return x; }");
    compile(&[], &plain).succeeded();
    for option in ["-fPIC", "-fPIE"] {
        let message = "position-independent code is not supported";
        assert_clear_error(&compile(&[option], &plain), message);
    }
    // Build systems that pass both must still work, and other warnings are errors.
    let message = "warning: debug information is not supported, and left out";
    for options in [&["-g"][..], &["-g", "-Werror"], &["-Werror", "-ggdb3"]] {
        let run = compile(options, &plain);
        let count = run
            .errors
            .matches("debug information is not supported")
            .count();
        let is_warning = run.success && run.errors.contains(message) && count == 1;
        assert!(is_warning, "{options:?}: {}", run.errors);
    }
    let run = compile(&["-g", "-w"], &plain);
    assert!(run.success && run.errors.is_empty(), "{}", run.errors);
    let unused = tools.write("unused-variable.c", "int f(void) { int x; return 1; }");
    let run = compile(&["-g", "-Werror", "-Wall"], &unused);
    assert_clear_error(&run, "unused variable 'x'");
    // Clang does not warn for LLVM IR, so the backend does.
    let ir = tools.path("plain.ll");
    let made = tools.clang(
        &["-g", "-S", "-emit-llvm", "-o", ir.to_str().unwrap()],
        &plain,
    );
    assert!(made.success, "{}", made.errors);
    let text = fs::read_to_string(&ir)
        .unwrap()
        .replace("!vb.clang.warns = !{}\n", "");
    let run = tools.llc(&["-o", "-"], &tools.write("other-front-end.ll", &text));
    assert!(
        run.success && run.errors.contains(message),
        "{}",
        run.errors
    );
    // Removing the lines of the instructions leaves that of the function.
    compile(&["-g", "-fstack-usage"], &plain);
    let usage = fs::read_to_string(tools.path("unsupported.su")).unwrap();
    assert!(usage.contains("plain.c:2:f\t"), "{usage}");
    // It also leaves the line that Clang writes at such a call.
    let call = "__attribute__((warning(\"x\"))) void f(void);\nvoid g(void) {\n  f();\n}\n";
    let call = tools.write("call-with-warning.c", call);
    let run = compile(&["-g"], &call);
    let message = "warning: call to 'f' declared with 'warning' attribute";
    let complaints = run.complaints(&call);
    assert!(
        matches!(*complaints, [(3, warning)] if warning.starts_with(message)),
        "{}",
        run.errors
    );
}

/// Checks that LLVM's combining rules run before and after the legalizer, and
/// that they never make a load of a big-endian value smaller. The smaller load
/// would need another address.
pub fn check_combining(model: &TargetModel, tools: &Tools) {
    let input = fixture("combining.ll");
    let stage = |name: &str| {
        let stop = format!("-stop-after={}-{name}-combiner", model.names.triple);
        let run = tools.llc(&["-O2", &stop, "-o", "-"], &input);
        run.succeeded();
        run.output
    };
    let before = stage("PreLegalizer");
    assert!(
        before.contains("G_SHL") && !before.contains("G_MUL"),
        "{before}"
    );
    assert!(before.contains("G_SEXTLOAD"), "{before}");
    let little = model.machine.data_endianness == Endianness::Little;
    assert_eq!(before.contains("(load (s8)"), little, "{before}");
    let after = stage("PostLegalizer");
    // The negation of a carry, which only the legalizer makes a comparison.
    assert!(!after.contains("G_XOR"), "{after}");
}

/// Renders one `MachineInstr` in MIR syntax from `model`'s operand layout.
pub fn format_mir(model: &TargetModel, form_idx: usize, operands: &[String]) -> String {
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
pub fn default_operands(model: &TargetModel, form_idx: usize) -> Option<Vec<String>> {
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
        let elf = ElfFile::read(&obj_path).unwrap();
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

/// LLVM moves a calculation before a check, unless the manual leaves some of its
/// cases undefined. This tries every form that calculates one register from two,
/// also those that no rule uses. One of the two may be the result's register.
///
/// If an instruction writes another register too, such as flags, MachineCSE never
/// moves it, and MachineLICM only if that is marked as dead, as it is in a rule.
fn check_moves(model: &TargetModel, machine_number: u16, tools: &Tools) {
    let files = emit::emit(model, machine_number, None, "").unwrap();
    let description = &files["Target.td"];
    let source = fs::read_to_string(fixture("checks.mir")).unwrap();
    let mut kept = 0;
    let mut moved = 0;
    let mut marked = 0;
    let mut not_tried = vec![];
    for (index, form) in model.syntax.forms.iter().enumerate() {
        let facts = &model.instructions[index];
        let layout = layout(model, index);
        let mut operands = facts.operands.iter();
        // Other passes may handle these in another way.
        let is_calculation = operands.all(|operand| operand.registers.len() > 1)
            && layout.results == 1
            && layout.operands.len() == 3
            && facts.memory.is_empty()
            && facts.transfer.is_none()
            && !facts.reads_pc;
        if !is_calculation {
            continue;
        }
        let opcode = names::opcode(form.form);
        let mut implicit = facts.implicit.iter();
        let writes = implicit.any(|(_, access)| access.write != Write::Never);
        // An implicit register that is only read has no value in the test's code.
        if form.form.side_effects.is_some() || !writes && !facts.implicit.is_empty() {
            not_tried.push(opcode);
            continue;
        }
        let input = |operand| match layout.positions(operand).1 {
            Some(position) => format!("%{}", position - layout.results),
            None => String::new(),
        };
        let operands: Vec<_> = (0..facts.operands.len()).map(input).collect();
        let line = format_mir(model, index, &operands);
        let (_, instruction) = line.split_once(" = ").expect("it has a result");
        // The register classes of the result and of both inputs.
        let mut definitions = description.lines();
        let definition = definitions.find(|line| line.contains(&format!("def {opcode} : ")));
        let words = definition.expect("it is defined").split([' ', '(']);
        let classes = words.filter_map(|word| Some(word.split_once(":$")?.0.to_lowercase()));
        let [result, first, second] = &classes.collect::<Vec<_>>()[..] else {
            panic!("{opcode} does not have three operands");
        };
        let mut implicit = facts.implicit.iter();
        let reads = implicit.any(|(_, access)| access.needs_old_value());
        let is_defined = facts.undefined.is_empty();
        let dead = instruction.replace("implicit-def ", "implicit-def dead ");
        for (pass, instruction, moves) in [
            ("machine-cse", instruction, is_defined && !writes),
            ("machine-cse", &dead, is_defined && !writes),
            ("early-machinelicm", instruction, is_defined && !writes),
            ("early-machinelicm", &dead, is_defined && !reads),
        ] {
            let mir = source
                .replace("RESULT", result)
                .replace("FIRST", first)
                .replace("SECOND", second)
                .replace("INSTRUCTION", instruction);
            let path = tools.write("checks.mir", &mir);
            let run = tools.llc(&[&format!("-run-pass={pass}"), "-o", "-"], &path);
            run.succeeded();
            let count = run.output.matches(&format!("{opcode} %0")).count();
            assert_eq!(count, 2 - usize::from(moves), "{pass}:\n{}", run.output);
        }
        kept += usize::from(!is_defined);
        moved += usize::from(is_defined && !reads);
        marked += usize::from(is_defined && !reads && writes);
    }
    assert!(
        moved > 0,
        "the test shows nothing if nothing moves: {kept} have undefined cases, \
         not tried: {not_tried:?}"
    );
    println!(
        "{moved} calculations move before a check, {kept} with undefined cases do not. \
         {marked} of those that move write another register, which must be marked as dead"
    );
}

/// Checks that LLVM's verifier accepts the code of these files after each pass.
fn check_verified(tools: &Tools) {
    for input in ["unused.ll", "jumps.ll"] {
        for level in ["-O0", "-O2"] {
            let arguments = [level, "-verify-machineinstrs", "-o", "-"];
            tools.llc(&arguments, &fixture(input)).succeeded();
        }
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
    // LLVM follows every flag, even if the ABI reserves it.
    let is_reserved = |role: &RegisterRole| {
        role.preservation == Preservation::Reserved && role.register.width != 1
    };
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

    // Only a register that the callee preserves has to be saved, besides the
    // return address.
    for (preservation, saved) in [(Preservation::Caller, false), (Preservation::Callee, true)] {
        let role = usable()
            .filter(|role| model.is_allocatable(role.register))
            .filter(|role| registers.return_address != ReturnAddress::Register(role.register))
            .find(|role| role.preservation == preservation);
        let register = mir_reg(role.expect("the ABI has such a register"));
        let mir = format!(
            "---\nname: clobber\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
             dead {register} = IMPLICIT_DEF\n...\n"
        );
        let path = tools.write("clobber.mir", &mir);
        let arguments = ["-run-pass=prolog-epilog", "-frame-pointer=none", "-o", "-"];
        let run = tools.llc(&arguments, &path);
        run.succeeded();
        assert_eq!(run.output.contains("callee-saved-register: '$"), saved);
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

    // 4. MachineBasicBlock operand via the JUMP pseudo-instruction.
    writeln!(body, "    JUMP %bb.1").unwrap();

    let nop = format_idiom(model, &model.idioms.nop, None);
    let mir = format!(
        "--- |\n  @sym = external global i32\n  define void @asm_test() {{\n  entry:\n    \
         br label %target\n  target:\n    unreachable\n  }}\n...\n---\n\
         name: asm_test\nconstants:\n  - id: 0\n    value: 'i32 305419896'\n    alignment: 4\n\
         jumpTable:\n  kind: block-address\n  entries:\n    - id: 0\n      blocks: [ '%bb.1' ]\n\
         body: |\n  bb.0.entry:\n    successors: %bb.1\n{body}\n  \
         bb.1.target (ir-block-address-taken %ir-block.target):\n    {nop}\n...\n"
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
    let elf = ElfFile::read(&obj_path).unwrap();
    assert!(!elf.text.is_empty());
    assert!(elf.relocations > 0, "expected relocations in .text");

    // 5. Registers that must differ. The assembly parser finds them before the
    // encoder, so only machine code text can test it.
    for (index, form) in model.syntax.forms.iter().enumerate() {
        let (Some([a, b]), Some(mut operands)) =
            (form.distinct.first(), default_operands(model, index))
        else {
            continue;
        };
        operands[*b] = operands[*a].clone();
        let line = format_mir(model, index, &operands);
        let mir = format!("---\nname: equal\nbody: |\n  bb.0:\n    {line}\n...\n");
        let path = tools.write("equal-registers.mir", &mir);
        let output = tools.path("equal-registers.o");
        let output = ["-filetype=obj", "-o", output.to_str().unwrap()];
        let run = tools.llc(&[&[&*pass], &output[..]].concat(), &path);
        let [a, b] = [a, b].map(|operand| &form.operands[*operand].operand.name);
        assert_error(&run, &format!("{a} and {b} must be different registers"));
        println!("equal registers are not encoded: {line}");
        break;
    }

    // 6. A pseudo-instruction reaching AsmPrinter must report an error.
    let sp = mir_reg_of(model, model.abi.registers.stack_pointer);
    let pseudo_mir = format!(
        "---\nname: pseudo_err\nbody: |\n  bb.0:\n    \
         ADJCALLSTACKDOWN 0, 0, implicit-def {sp}, implicit {sp}\n...\n"
    );
    let pseudo_path = tools.write("pseudo-err.mir", &pseudo_mir);
    let run = tools.try_llc(&[&pass, "-filetype=asm", "-o", "-"], &pseudo_path);
    let problem = "internal check failed in function 'pseudo_err': pseudo-instruction reached";
    assert_internal_error(run, problem);
    check_buffered_errors(model, &pseudo_path, tools);
}

/// The option that makes printing faster must not lose or change any text: not if
/// the compiler succeeds, stops with an error, or crashes.
fn check_buffered_errors(model: &TargetModel, crashing: &Path, tools: &Tools) {
    let code = tools.write("buffered.c", "unsigned f(unsigned x) { return x + 1; }\n");
    let [after, before, buffer] = tools.print_stages();
    let architecture = &model.names.triple;
    let start = format!("-start-before={architecture}-asm-printer");
    let no_file = format!("-{architecture}-test-used-rules=/nonexistent/file");
    let print = ["-mllvm", &after, "-mllvm", &before];
    let clang = |options: &[&str]| {
        let fixed = ["-fno-crash-diagnostics", "-c", "-o", "/dev/null"];
        tools.try_clang(&[&fixed, &print[..], options].concat(), &code)
    };
    // The stack and the arguments differ in each run.
    let text = |run: Result<Run, String>| {
        let errors = run.map_or_else(|error| error, |run| run.errors);
        // `try_run` puts this before the first line, which can be another one.
        let errors = match errors.split_once(" (SIGABRT): ") {
            Some((_, errors)) => errors,
            None => &errors,
        };
        let is_same = |line: &&str| {
            !line.starts_with(|c: char| c.is_ascii_digit()) && !line.contains("0x0000")
        };
        let mut lines: Vec<_> = errors.lines().filter(is_same).map(String::from).collect();
        lines.sort();
        lines
    };
    let works = [clang(&[]), clang(&["-mllvm", &buffer])].map(|run| run.unwrap().errors);
    assert!(works[0].contains("IR Dump After"), "{}", works[0]);
    assert_eq!(works[0], works[1]);

    let fails = ["-mllvm", &no_file];
    let fails = [
        clang(&fails),
        clang(&[&fails[..], &["-mllvm", &buffer]].concat()),
    ]
    .map(text);
    let is_error = |line: &String| line.contains("cannot write /nonexistent/file");
    assert!(fails[0].iter().any(is_error), "{:?}", fails[0]);
    assert_eq!(fails[0], fails[1]);

    let llc = |options: &[&str]| {
        let fixed = [&start, &before, "-o", "-"];
        tools.try_llc(&[&fixed, options].concat(), crashing)
    };
    let crashes = [llc(&[]), llc(&[&buffer])].map(text);
    for expected in ["IR Dump Before", "PLEASE submit a bug report"] {
        let has_text = crashes[0].iter().any(|line| line.contains(expected));
        assert!(has_text, "no {expected:?} in {:?}", crashes[0]);
    }
    assert_eq!(crashes[0], crashes[1]);
}

/// Checks which instructions LLVM writes for calls, returns and jumps, with the
/// ISA's own table of encodings.
fn check_idioms(model: &TargetModel, tools: &Tools) {
    /// The number of the block after all others.
    const LAST: usize = 100;
    let idioms = &model.idioms;
    // Both a jump and a call can name it.
    let named = |steps: &[model::Idiom]| address_registers(model, steps).unwrap();
    let mut registers = named(slice::from_ref(&idioms.jump_register));
    if let Some(steps) = &idioms.call_register {
        let called = named(steps);
        registers.retain(|register| called.contains(register));
    }
    let argument = registers[0];
    let register = mir_reg_of(model, argument);
    let is_plain = |form: usize| {
        let facts = &model.instructions[form];
        form != idioms.nop.form && facts.memory.is_empty() && facts.transfer.is_none()
    };
    let mut plain = (0..model.instructions.len()).filter(|form| is_plain(*form));
    let (filler, operands) = plain
        .find_map(|form| Some((form, default_operands(model, form)?)))
        .expect("has another instruction");
    let filler_text = format_mir(model, filler, &operands);

    let mut code = vec![
        ("CALL &sym".to_string(), &idioms.call[..], 0),
        (return_mir(model), slice::from_ref(&idioms.ret), 0),
        (format!("JUMP %bb.{LAST}"), slice::from_ref(&idioms.jump), 0),
        (
            format!("JUMP_REGISTER {register}"),
            slice::from_ref(&idioms.jump_register),
            0,
        ),
    ];
    if let Some(steps) = &idioms.call_register {
        code.push((format!("CALL_REGISTER {register}"), steps, 0));
    }
    if model.machine.delay_slots > 0 {
        let filled = format!("JUMP %bb.{LAST} {{\n      {filler_text}\n    }}");
        code.push((filled, slice::from_ref(&idioms.jump), 1));
    }
    // Each in a block of its own, where a jump must be last.
    let mut body = String::new();
    for (block, (text, ..)) in code.iter().enumerate() {
        let successors = if text.starts_with("RETURN") {
            String::new()
        } else {
            let next = if block + 1 < code.len() {
                block + 1
            } else {
                LAST
            };
            let next = if text.starts_with("JUMP") { LAST } else { next };
            format!("successors: %bb.{next}\n    ")
        };
        write!(
            body,
            "  bb.{block}:\n    {successors}liveins: {register}\n    {text}\n\n"
        )
        .unwrap();
    }
    let mir = format!("---\nname: idioms\nbody: |\n{body}  bb.{LAST}:\n    {filler_text}\n...\n");
    let path = tools.write("idioms.mir", &mir);
    let object = tools.path("idioms.o");
    let pass = format!("-start-before={}-asm-printer", model.names.triple);
    let output = ["-filetype=obj", "-o", object.to_str().unwrap()];
    tools
        .llc(&[&[&*pass], &output[..]].concat(), &path)
        .succeeded();

    let text = ElfFile::read(&object).unwrap().text;
    let mut rest = &text[..];
    let mut found = vec![];
    while !rest.is_empty() {
        let (instruction, size) = decode(model, rest).expect("is an instruction");
        rest = &rest[size..];
        found.push(instruction);
    }
    // The operands are `None` where other tests check them, as for labels.
    let expect = |idiom: &model::Idiom| {
        let facts = model.instructions[idiom.form].operands.iter();
        let operands = facts
            .zip(&idiom.operands)
            .map(|(facts, operand)| match operand {
                IdiomOperand::Value(value) => Some(*value),
                IdiomOperand::Argument => {
                    let mut registers = facts.registers.iter();
                    let named = registers.find(|(_, register)| *register == argument);
                    named.map(|(value, _)| *value)
                }
            });
        (idiom.form, operands.collect::<Vec<_>>())
    };
    let any_operands = vec![None; operands.len()];
    let mut expected = vec![];
    for (_, steps, filled) in code {
        expected.extend(steps.iter().map(expect));
        let last = steps.last().expect("has instructions");
        for slot in 0..model.instructions[last.form].delay_slots {
            expected.push(match slot < filled {
                true => (filler, any_operands.clone()),
                false => expect(&idioms.nop),
            });
        }
    }
    expected.push((filler, any_operands));
    assert_eq!(found.len(), expected.len(), "{mir}\n{found:?}");
    for (found, (form, operands)) in found.iter().zip(expected) {
        let pairs = found.operands.iter().zip(operands);
        let same = pairs.into_iter().all(|(a, b)| b.is_none_or(|b| *a == b));
        assert!(
            found.form == form && same,
            "{mir}\n{found:?}, not form {form}"
        );
    }
}

/// A return in LLVM's machine code text.
pub fn return_mir(model: &TargetModel) -> String {
    match model.abi.registers.return_address {
        ReturnAddress::Register(_) => "RETURN".into(),
        ReturnAddress::Stack { .. } => {
            let sp = mir_reg_of(model, model.abi.registers.stack_pointer);
            format!("RETURN implicit-def {sp}, implicit {sp}")
        }
    }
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
