//! Tests functions that call `setjmp` of a C library. Values that they still need
//! after `longjmp` must keep their places on the stack.
use std::fmt::Write;

use isa_abi::registers::{Preservation, ReturnAddress};
use model::TargetModel;

use crate::{
    codegen::{mir_reg_of, return_mir},
    run::{self, call, compile_file, link_functions},
    tools::Tools,
};

/// Writes a function in the generic instructions that LLVM has for every ISA.
#[derive(Default)]
struct Code {
    text: String,
    /// How many addresses it has calculated.
    addresses: usize,
}

impl Code {
    fn line(&mut self, line: &str) {
        writeln!(self.text, "    {line}").unwrap();
    }

    fn address(&mut self, base: &str, offset: i32) -> String {
        let n = self.addresses;
        self.addresses += 1;
        self.line(&format!("%d{n}:_(s32) = G_CONSTANT i32 {offset}"));
        self.line(&format!("%a{n}:_(p0) = G_PTR_ADD {base}, %d{n}(s32)"));
        format!("%a{n}(p0)")
    }

    fn load(&mut self, value: &str, ty: &str, base: &str, offset: i32) {
        let address = self.address(base, offset);
        self.line(&format!(
            "{value}:_({ty}) = G_LOAD {address} :: (load ({ty}))"
        ));
    }

    fn store(&mut self, value: &str, ty: &str, base: &str, offset: i32) {
        let address = self.address(base, offset);
        self.line(&format!(
            "G_STORE {value}({ty}), {address} :: (store ({ty}))"
        ));
    }
}

/// `setjmp` and `longjmp` as a C library has them, for any ABI. They keep the
/// registers that a call keeps, the stack pointer and the return address.
fn library(model: &TargetModel) -> String {
    let registers = &model.abi.registers;
    let name = |register| mir_reg_of(model, register);
    let sp = name(registers.stack_pointer);
    let [buffer, value] = [0, 1].map(|n| name(model.abi.call.arguments[n]));
    let result = name(model.abi.call.results[0]);
    let mut kept: Vec<_> = registers
        .with(Preservation::Callee)
        .map(|role| role.register)
        .filter(|register| register.width == 32 && *register != registers.stack_pointer)
        .collect();
    // A return address on the stack is where later calls put theirs.
    let on_stack = match registers.return_address {
        ReturnAddress::Register(register) => {
            kept.push(register);
            None
        }
        ReturnAddress::Stack { offset } => Some(offset),
    };
    let kept: Vec<_> = kept.into_iter().map(name).collect();

    let (mut setjmp, mut longjmp) = (Code::default(), Code::default());
    for (offset, register) in (0..).step_by(4).zip(&kept) {
        let value = format!("%{}", &register[1..]);
        setjmp.line(&format!("{value}:_(s32) = COPY {register}"));
        setjmp.store(&value, "s32", "%buffer", offset);
        longjmp.load(&value, "s32", "%buffer", offset);
        longjmp.line(&format!("{register} = COPY {value}(s32)"));
    }
    let end = 4 * kept.len() as i32;
    setjmp.line(&format!("%stack:_(p0) = COPY {sp}"));
    setjmp.store("%stack", "p0", "%buffer", end);
    longjmp.load("%stack", "p0", "%buffer", end);
    if let Some(offset) = on_stack {
        setjmp.load("%back", "s32", "%stack", offset);
        setjmp.store("%back", "s32", "%buffer", end + 4);
        longjmp.load("%back", "s32", "%buffer", end + 4);
        // The stack pointer goes back over an aligned address, as after a return and
        // another call. The return address must not be below it.
        let pushed = registers.return_address.pushed_bytes();
        let aligned = longjmp.address("%stack", pushed as i32);
        longjmp.line(&format!("{sp} = COPY {aligned}"));
    }
    longjmp.line(&format!("{sp} = COPY %stack(p0)"));
    if let Some(offset) = on_stack {
        longjmp.store("%back", "s32", "%stack", offset);
    }
    setjmp.line("%value:_(s32) = G_CONSTANT i32 0");

    // Without `naked`, LLVM would save and restore the registers that they write.
    let mut text = "--- |\n  define void @setjmp() naked { unreachable }\n  \
                    define void @longjmp() naked { unreachable }\n"
        .to_owned();
    let live = [&kept[..], &[buffer.clone(), value.clone()]].concat();
    let back = return_mir(model);
    let comma = if back.contains(' ') { "," } else { "" };
    // LLVM removes what writes a register that nothing reads.
    let reads: Vec<_> = kept.iter().chain([&result]).collect();
    let reads: Vec<_> = reads.iter().map(|r| format!("implicit {r}")).collect();
    let reads = reads.join(", ");
    for (function, code) in [("setjmp", &mut setjmp), ("longjmp", &mut longjmp)] {
        code.line(&format!("{result} = COPY %value(s32)"));
        code.line(&format!("{back}{comma} {reads}"));
        let value = match function {
            "longjmp" => format!("    %value:_(s32) = COPY {value}\n"),
            _ => String::new(),
        };
        write!(
            text,
            "...\n---\nname: {function}\ntracksRegLiveness: true\nbody: |\n  bb.0:\n    \
             liveins: {}\n    %buffer:_(p0) = COPY {buffer}\n{value}{}",
            live.join(", "),
            code.text
        )
        .unwrap();
    }
    text + "...\n"
}

/// How many values a function needs after the second return of `setjmp`. As many
/// others are spilled in between, and must not get the same places.
const VALUES: usize = 24;

/// Returns `VALUES` if all of them are right. `before` comes before them. C libraries
/// declare `setjmp` without an attribute, because Clang knows the name.
fn values(before: &str) -> String {
    let each = |code: &dyn Fn(usize) -> String| (0..VALUES).map(code).collect::<String>();
    format!(
        "typedef int jmp_buf[40];\n\
         int setjmp(jmp_buf);\n\
         __attribute__((noreturn)) void longjmp(jmp_buf, int);\n\
         jmp_buf buffer;\nvolatile int v = 5;\n\
         __attribute__((noinline)) void clobber(void) {{ v; }}\n\
         int f(void) {{\n{before}{}\
         if (setjmp(buffer) == 0) {{\n{}clobber();\n{}longjmp(buffer, 1);\n}}\n\
         return 0{};\n}}\n",
        each(&|n| format!("int a{n} = v;\n")),
        each(&|n| format!("int b{n} = v + 1;\n")),
        each(&|n| format!("v = b{n};\n")),
        each(&|n| format!(" + (a{n} == 5)")),
    )
}

/// From LLVM's issue 235647. Only the first object is in use after `longjmp`. It
/// needs LLVM IR, because in C its lifetime would have ended.
const LIFETIMES: &str = "\
@saved = internal global ptr null
declare i32 @setjmp(ptr) returns_twice
declare void @longjmp(ptr, i32) noreturn
declare void @llvm.lifetime.start.p0(ptr)

define internal void @escape_and_jump(ptr %object, ptr %buffer) noinline {
  store ptr %object, ptr @saved
  store i32 7, ptr %object
  call void @longjmp(ptr %buffer, i32 1)
  unreachable
}

define i32 @f() {
  %object = alloca i32
  %buffer = alloca [200 x i8], align 4
  %other = alloca i32
  %result = call i32 @setjmp(ptr %buffer)
  %is_first = icmp eq i32 %result, 0
  br i1 %is_first, label %first, label %second

first:
  call void @llvm.lifetime.start.p0(ptr %object)
  call void @escape_and_jump(ptr %object, ptr %buffer)
  unreachable

second:
  call void @llvm.lifetime.start.p0(ptr %other)
  store i32 9, ptr %other
  %place = load ptr, ptr @saved
  %value = load i32, ptr %place
  ret i32 %value
}
";

/// Checks that values keep their places. LLVM knows such a function by the
/// attribute `returns_twice`, and not by its name.
pub fn check(model: &TargetModel, tools: &Tools) {
    let object = tools.path("setjmp-library.o");
    let arguments = [
        "-start-after=irtranslator",
        "-verify-machineinstrs",
        "-filetype=obj",
        "-o",
        object.to_str().unwrap(),
    ];
    let file = tools.write("setjmp-library.mir", &library(model));
    tools.llc(&arguments, &file).succeeded();
    let library = [object];

    let mut wrong = vec![];
    for level in ["-O0", "-O1", "-O2", "-O3", "-Os"] {
        // The call is in the first block of the function, or in a later one.
        for (kind, before) in [("first", ""), ("later", "if (v != 5) return 1;\n")] {
            let name = format!("setjmp-{kind}{level}");
            let file = tools.write(&format!("{name}.c"), &values(before));
            let object = compile_file(tools, "", &file, &[level]).unwrap();
            let program = link_functions(tools, &name, &[object], &library);
            let right = call(&program, &mut program.caller(), "f", &[])[0];
            if right != VALUES as u32 {
                wrong.push(format!("{name}: only {right} of {VALUES} values are right"));
            }
        }
    }
    let only_call = LIFETIMES
        .replace(
            "declare i32 @setjmp(ptr) returns_twice",
            "declare i32 @setjmp(ptr)",
        )
        .replace("@setjmp(ptr %buffer)", "@setjmp(ptr %buffer) returns_twice");
    assert_ne!(only_call, LIFETIMES);
    for level in ["-O0", "-O1", "-O2", "-O3"] {
        for (kind, source) in [("declaration", LIFETIMES), ("call", &only_call)] {
            let name = format!("setjmp-lifetimes-{kind}{level}.ll");
            let program = run::compile(model, tools, &name, source, &[level], &library);
            let result = call(&program, &mut program.caller(), "f", &[])[0];
            if result != 7 {
                wrong.push(format!("{name}: {result} instead of 7"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
