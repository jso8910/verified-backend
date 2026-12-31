//! Tests that a compiler refuses what it does not support with a clear error, and
//! that all internal errors ask for a report in the same way.
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use model::TargetModel;
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::{
    codegen::{assert_clear_error, assert_internal_error},
    tools::{Run, Tools},
};

/// Where users report bugs. The build script gives it to LLVM.
const ADDRESS: &str = include_str!("../../../emit/bug-report-url.txt");
/// The error for a function that [`check_many_long_jumps`] describes.
pub const TOO_MANY_LONG_JUMPS: &str = "too many long jumps have the same target";
const DOCUMENT: &str = include_str!("../../../../docs/unsupported.md");

/// A feature that the compiler refuses.
struct Refused {
    code: &'static str,
    options: &'static [&'static str],
    message: &'static str,
    /// How docs/unsupported.md names it.
    documented: &'static str,
}

const fn refused(
    documented: &'static str,
    message: &'static str,
    options: &'static [&'static str],
    code: &'static str,
) -> Refused {
    Refused {
        code,
        options,
        message,
        documented,
    }
}

const CALL: &str = "int h(int);\nint f(int x) { return h(x) + 1; }\n";
const WIDE: &str = "of _BitInt with more than 64 bits is not supported yet, because the \
                    compiler cannot split it into smaller operations";
const WIDE_ROW: &str = "Division, remainder and conversion of `_BitInt` with more than 64 bits";

const REFUSED: &[Refused] = &[
    refused(
        "`__builtin_trap`",
        "__builtin_trap is not supported",
        &[],
        "void f(void) { __builtin_trap(); }",
    ),
    refused(
        "Inline assembly",
        "inline assembly is not supported",
        &[],
        "void f(void) { __asm__(\"nop\"); }",
    ),
    refused(
        "Inline assembly",
        "inline assembly is not supported",
        &[],
        "void f(void) { __asm__ volatile(\"\" ::: \"memory\"); }",
    ),
    refused(
        "`__builtin_return_address`",
        "__builtin_return_address is not supported",
        &[],
        "void *f(void) { return __builtin_return_address(0); }",
    ),
    refused(
        "`__builtin_frame_address`",
        "__builtin_frame_address is not supported",
        &[],
        "void *f(void) { return __builtin_frame_address(0); }",
    ),
    // Without the error, the pointer would be the first argument of `h`.
    refused(
        "`__builtin_call_with_static_chain`",
        "in function 'f': an argument or result with the attribute nest is not supported \
         (__builtin_call_with_static_chain)",
        &[],
        "int h(int);\nint f(int x, void *c) { return __builtin_call_with_static_chain(h(x), c); }",
    ),
    refused(
        "`__builtin_stack_address`",
        "__builtin_stack_address is not supported",
        &[],
        "void *f(void) { return __builtin_stack_address(); }",
    ),
    refused(
        "`__builtin_elementwise_clmul`",
        "__builtin_elementwise_clmul is not supported",
        &[],
        "unsigned f(unsigned x, unsigned y) { return __builtin_elementwise_clmul(x, y); }",
    ),
    refused(
        "`__builtin_elementwise_pext`",
        "__builtin_elementwise_pext is not supported",
        &[],
        "unsigned f(unsigned x, unsigned y) { return __builtin_elementwise_pext(x, y); }",
    ),
    refused(
        "`__builtin_elementwise_pdep`",
        "__builtin_elementwise_pdep is not supported",
        &[],
        "unsigned long long f(unsigned long long x) { return __builtin_elementwise_pdep(x, x); }",
    ),
    refused(
        "`__builtin___clear_cache`",
        "__builtin___clear_cache is not supported",
        &[],
        "void f(char *a, char *b) { __builtin___clear_cache(a, b); }",
    ),
    refused(
        "`__builtin_eh_return`",
        "__builtin_eh_return is not supported, because the tables for unwinding the stack are missing",
        &[],
        "void f(int x, void *p) { __builtin_eh_return(x, p); }",
    ),
    refused(
        "`__builtin_unwind_init`",
        "__builtin_unwind_init is not supported, because the tables for unwinding the stack are missing",
        &[],
        "void h(void);\nvoid f(void) { __builtin_unwind_init(); h(); }",
    ),
    refused(
        "`-fstack-protector`",
        "-fstack-protector is not supported",
        &["-fstack-protector-all"],
        CALL,
    ),
    refused(
        "`-fstack-protector`",
        "-fstack-protector is not supported",
        &["-fstack-protector"],
        "void h(char *);\nvoid f(void) { char a[99]; h(a); }",
    ),
    refused(
        "`musttail`",
        "musttail calls are not supported",
        &[],
        "int h(int);\nint f(int x) { __attribute__((musttail)) return h(x); }",
    ),
    refused(
        "`__fp16`",
        "__fp16 is not supported",
        &[],
        "float f(__fp16 *p) { return *p; }",
    ),
    refused(
        "`__fp16`",
        "__fp16 is not supported",
        &[],
        "void f(__fp16 *p, float x) { *p = x; }",
    ),
    refused(
        "`__fp16`",
        "__fp16 is not supported",
        &[],
        "void f(__fp16 *p, double x) { *p = x; }",
    ),
    refused(
        "`__fp16`",
        "__fp16 is not supported",
        &[],
        "void f(__fp16 *p) { *p = 1.5; }",
    ),
    refused(
        WIDE_ROW,
        "division",
        &[],
        "void f(_BitInt(65) *p) { p[0] /= p[1]; }",
    ),
    refused(
        WIDE_ROW,
        "division",
        &[],
        "void f(unsigned _BitInt(128) *p) { p[0] /= p[1]; }",
    ),
    refused(
        WIDE_ROW,
        "division",
        &[],
        "void f(_BitInt(128) *p) { p[0] %= p[1]; }",
    ),
    refused(
        WIDE_ROW,
        "division",
        &[],
        "void f(unsigned _BitInt(100) *p) { p[0] %= p[1]; }",
    ),
    refused(
        WIDE_ROW,
        "conversion",
        &[],
        "void f(_BitInt(100) *p, double x) { *p = x; }",
    ),
    refused(
        WIDE_ROW,
        "conversion",
        &[],
        "void f(unsigned _BitInt(100) *p, float x) { *p = x; }",
    ),
    refused(
        WIDE_ROW,
        "conversion",
        &[],
        "double f(_BitInt(100) *p) { return *p; }",
    ),
    refused(
        WIDE_ROW,
        "conversion",
        &[],
        "float f(unsigned _BitInt(100) *p) { return *p; }",
    ),
    refused(
        "Position-independent code",
        "position-independent code is not supported",
        &["-fPIC"],
        CALL,
    ),
    refused(
        "Position-independent code",
        "position-independent code is not supported",
        &["-fPIE"],
        CALL,
    ),
    refused(
        "Thread-local variables",
        "thread-local storage is not supported",
        &[],
        "_Thread_local int x;",
    ),
    refused(
        "`__builtin_dwarf_cfa`",
        "__builtin_dwarf_cfa is not supported, because the tables for unwinding the stack are missing",
        &[],
        "void *f(void) { return __builtin_dwarf_cfa(); }",
    ),
    refused(
        "`_Unwind_`",
        "in function 'f': _Unwind_Backtrace is not supported, because the tables for unwinding the stack are missing",
        &[],
        "int _Unwind_Backtrace(void *, void *);\nint f(void) { return _Unwind_Backtrace(0, 0); }",
    ),
    refused(
        "`_Unwind_`",
        "in function 'f': _Unwind_Resume is not supported",
        &["-fexceptions"],
        "void _Unwind_Resume(void *);\nvoid *f(void) { return (void *)_Unwind_Resume; }",
    ),
    refused(
        "`_Unwind_`",
        "in p: _Unwind_Resume is not supported",
        &[],
        "void _Unwind_Resume(void *);\nvoid (*p[2])(void *) = {0, _Unwind_Resume};",
    ),
    refused(
        "Inline assembly",
        "inline assembly is not supported",
        &[],
        "int f(int *p) { int i; asm goto(\"\" : \"=r\"(i) ::: other); return p[i]; other: return i + 1; }",
    ),
    refused(
        "`-fdenormal-fp-math`",
        "because they are always kept",
        &["-fdenormal-fp-math=positive-zero"],
        "float f(float x) { return x * 2; }",
    ),
    refused(
        "`-fdenormal-fp-math`",
        "because they are always kept",
        &["-fdenormal-fp-math=preserve-sign"],
        "double f(double x) { return x * 2; }",
    ),
    // These had no effect, and no message, before.
    refused(
        "`zero_call_used_regs`",
        "the attribute zero_call_used_regs is not supported",
        &[],
        "__attribute__((zero_call_used_regs(\"all\"))) int f(void) { return 1; }",
    ),
    refused(
        "`-mspeculative-load-hardening`",
        "speculative load hardening is not supported",
        &["-mspeculative-load-hardening"],
        CALL,
    ),
    refused(
        "`-mspeculative-load-hardening`",
        "speculative load hardening is not supported",
        &[],
        "__attribute__((speculative_load_hardening)) int f(int *p) { return *p; }",
    ),
    refused(
        "`-fsplit-stack`",
        "-fsplit-stack is not supported",
        &["-fsplit-stack"],
        CALL,
    ),
    refused(
        "`-fsanitize=safe-stack`",
        "-fsanitize=safe-stack is not supported",
        &["-fsanitize=safe-stack"],
        CALL,
    ),
    refused(
        "`-mregparm`",
        "-mregparm is not supported",
        &["-mregparm=3"],
        CALL,
    ),
    refused(
        "`-fmemory-profile`",
        "-fmemory-profile is not supported",
        &["-fmemory-profile"],
        CALL,
    ),
    refused(
        "`-mstack-alignment`",
        "-mstack-alignment is not supported",
        &["-mstack-alignment=16"],
        CALL,
    ),
    refused(
        "`-mstackrealign`",
        "-mstackrealign is not supported",
        &["-mstackrealign"],
        CALL,
    ),
    refused(
        "`target(\"...\")`",
        "the attribute target is not supported",
        &[],
        "__attribute__((target(\"foo\"))) int f(void) { return 1; }",
    ),
    refused(
        "`-fms-hotpatch`",
        "-fms-hotpatch is not supported",
        &["-fms-hotpatch"],
        CALL,
    ),
    // Clang refuses it, but only with this option.
    refused(
        "`interrupt`",
        "unknown attribute 'interrupt' ignored",
        &["-Werror=unknown-attributes"],
        "__attribute__((interrupt)) void f(void) {}",
    ),
];

/// Compiles with a result of an earlier run in place, and returns whether any
/// output is there afterwards.
fn compile(tools: &Tools, options: &[&str], file: &Path) -> (Run, bool) {
    // Other tests run at the same time, also with a `refused.s` that becomes `refused.o`, so
    // the result has the whole name of its file.
    let mut output = file.to_path_buf().into_os_string();
    output.push(".o");
    let output = PathBuf::from(output);
    fs::write(&output, "an older result").unwrap();
    let fixed = [
        "-c",
        "-fno-crash-diagnostics",
        "-o",
        output.to_str().unwrap(),
    ];
    let run = tools.clang(&[&fixed, options].concat(), file);
    (run, output.exists())
}

pub fn check(model: &TargetModel, tools: &Tools) {
    for case in REFUSED {
        let file = tools.write("refused.c", case.code);
        for level in ["-O0", "-O2"] {
            let options = [&[level], case.options].concat();
            let (run, has_output) = compile(tools, &options, &file);
            assert_clear_error(&run, case.message);
            assert!(!run.errors.contains(ADDRESS.trim()), "{}", run.errors);
            assert!(!has_output, "{} leaves an output file", case.message);
            if case.documented == WIDE_ROW {
                assert_clear_error(&run, WIDE);
                assert_clear_error(&run, "in function 'f': ");
            }
        }
        let row = format!("{} |", case.documented);
        let is_listed = DOCUMENT
            .lines()
            .any(|line| line.starts_with('|') && line.contains(row.trim_end_matches(" |")));
        assert!(
            is_listed,
            "docs/unsupported.md does not list {}",
            case.documented
        );
    }
    check_lines(tools);
    check_warnings(tools);
    check_ignored(tools);
    check_library(tools);
    check_internal(model, tools);
    check_crashes(tools);
}

/// Checks that errors name the line if there is debug information. The compiler
/// drops the lines before it chooses instructions, so these are found before that.
fn check_lines(tools: &Tools) {
    for statement in [
        "__builtin_trap();",
        "__atomic_thread_fence(5);",
        "*q = *q / 3;",
        "*q = x;",
        "h[4] = 1.5;",
        "*p = __builtin_stack_address();",
        "x = __builtin_elementwise_clmul(*(unsigned *)q, 5u);",
        "x = __builtin_call_with_static_chain(k(x), p);",
        "x = *h;",
        "*p = __builtin_return_address(0);",
        "__asm__(\"nop\");",
        "*v = g(*v);",
        "*p = &&other; if (x == 7) goto *(p[1]); other: __builtin_trap();",
    ] {
        let code = format!(
            "typedef int two __attribute__((vector_size(8)));\ntwo g(two); float k(float);\n\
             void f(float x, void **p, _BitInt(100) *q, __fp16 *h, two *v) {{\n\
             *p = 0;\n{statement}\n*(volatile float *)h = x;\n}}\n"
        );
        let file = tools.write("lines.c", &code);
        for level in ["-O0", "-O2"] {
            let (run, has_output) = compile(tools, &[level, "-gline-tables-only"], &file);
            assert_clear_error(&run, "lines.c:5:");
            assert_clear_error(&run, "in function 'f': ");
            assert!(!has_output);
        }
    }
}

/// Checks the features that are only a warning.
fn check_warnings(tools: &Tools) {
    let two = "int h(int);\nint f(int x) { return h(x); }\nint g(int x) { return h(x) + 2; }\n";
    let file = tools.write("unwinding.c", two);
    let text = "unwind tables are not supported, and none are made";
    for option in [
        "-funwind-tables",
        "-fasynchronous-unwind-tables",
        "-fexceptions",
    ] {
        let (run, has_output) = compile(tools, &["-O1", option], &file);
        assert!(run.success, "{}", run.errors);
        assert!(has_output);
        assert_eq!(
            run.errors.matches(text).count(),
            1,
            "{option}: {}",
            run.errors
        );
        assert!(DOCUMENT.contains(&format!("`{option}`")), "{option}");
    }
    let (run, _) = compile(tools, &["-O1"], &file);
    run.succeeded();
    assert_eq!(run.errors, "");

    // LLVM's own calls for `cleanup` do not count, and neither do these options.
    let cleanup = "int h(int);\nvoid k(int *);\n\
                   int f(int x) { __attribute__((cleanup(k))) int y; return h(x); }\n";
    let file = tools.write("cleanup.c", cleanup);
    for option in ["-fexceptions", "-ffast-math", "-fdenormal-fp-math=ieee"] {
        for level in ["-O0", "-O2"] {
            let (run, _) = compile(tools, &[level, option], &file);
            assert!(run.success, "{}", run.errors);
        }
    }

    // These can change results, so the user must hear about them.
    let divide = "float f(float a, float b) { return a / b; }\n";
    for (option, pragma, group) in [
        ("-frounding-math", "", "unsupported-floating-point-opt"),
        (
            "-ffp-exception-behavior=strict",
            "",
            "unsupported-floating-point-opt",
        ),
        ("-ffp-model=strict", "", "unsupported-floating-point-opt"),
        ("", "STDC FENV_ACCESS", "ignored-pragmas"),
        ("", "STDC FENV_ROUND", "ignored-pragmas"),
        ("", "float_control", "ignored-pragmas"),
    ] {
        let line = match pragma {
            "" => String::new(),
            "STDC FENV_ACCESS" => format!("#pragma {pragma} ON\n"),
            "STDC FENV_ROUND" => format!("#pragma {pragma} FE_UPWARD\n"),
            _ => format!("#pragma {pragma}(except, on)\n"),
        };
        let file = tools.write("rounding.c", &(line + divide));
        let options: Vec<_> = ["-O1", option]
            .into_iter()
            .filter(|o| !o.is_empty())
            .collect();
        let (run, _) = compile(tools, &options, &file);
        let warning = format!("[-W{group}]");
        assert!(
            run.success && run.errors.contains(&warning),
            "{option}{pragma}: {}",
            run.errors
        );
        let error = format!("-Werror={group}");
        let (run, has_output) = compile(tools, &[&options[..], &[&error]].concat(), &file);
        assert!(!run.success && !has_output, "{option}{pragma}");
        for name in [option, pragma, &error] {
            assert!(DOCUMENT.contains(name), "{name}");
        }
    }

    // The assembler reads this, not the compiler.
    let file = tools.write("outside.c", "__asm__(\".globl name\");\n");
    let (run, _) = compile(tools, &["-O1"], &file);
    assert!(run.success && run.errors.is_empty(), "{}", run.errors);
    let file = tools.write("outside.c", "__asm__(\"unknown\");\n");
    let (run, has_output) = compile(tools, &["-O1"], &file);
    assert_clear_error(&run, "unknown instruction");
    assert!(!has_output);

    let interrupt = "__attribute__((interrupt)) void f(void) {}";
    let (run, _) = compile(tools, &["-O1"], &tools.write("interrupt.c", interrupt));
    assert!(run.success, "{}", run.errors);
    assert!(run.errors.contains("unknown attribute 'interrupt' ignored"));
}

/// Checks that what docs/unsupported.md calls ignored still changes nothing, and
/// which of these Clang warns about. If a new version of LLVM differs, the reason
/// in the document must be checked again.
fn check_ignored(tools: &Tools) {
    let code = "void g(char *);\nextern int w[64];\nextern volatile float v;\n\
                float f(float x, int n) {\n  char a[9999];\n  g(a);\n\
                #ifdef HINT\n#define P(x) _Pragma(#x)\n#define Q(x) P(x)\n\
                #define LOOP Q(HINT)\n#else\n#define LOOP\n#endif\n\
                LOOP\n  for (int i = 0; i < 64; i++)\n    w[i] *= n + a[i];\n\
                v = x * 0x1p-140f;\n  return 1 / x;\n}\n\
                float sum(const float *x, int n) {\n  float s = 0;\n\
                LOOP\n  for (int i = 0; i < n; i++)\n    s += x[i];\n  return s;\n}\n";
    let file = tools.write("ignored.c", code);
    let unused = "argument unused during compilation";
    for level in ["-O0", "-O2"] {
        let fixed = [level, "-S", "-o", "-"];
        let plain = tools.clang(&fixed, &file);
        plain.succeeded();
        for (option, warning) in [
            ("-pg", ""),
            ("-fstack-check", ""),
            ("-fstack-clash-protection", unused),
            ("-mno-red-zone", unused),
            ("-mstack-probe-size=64", ""),
            ("-mstack-arg-probe", ""),
            ("-mno-stack-arg-probe", ""),
            ("-mrecip=all", ""),
            ("-mrelax-all", ""),
            ("-fforce-dwarf-frame", ""),
        ] {
            let run = tools.clang(&[&fixed[..], &[option]].concat(), &file);
            assert_eq!(run.output, plain.output, "{option} changes the code");
            let is_expected = match warning {
                "" => run.errors.is_empty(),
                text => run.errors.contains(text),
            };
            assert!(run.success && is_expected, "{option}: {}", run.errors);
            let name = option.split('=').next().unwrap();
            assert!(DOCUMENT.contains(&format!("`{name}`")), "{option}");
        }
        // The loop is as without the hint. If Clang optimizes, it says so, but not for
        // the number of interleaved rounds alone.
        for hint in [
            "clang loop vectorize(enable)",
            "clang loop vectorize_width(4)",
            "clang loop interleave_count(2)",
            "clang loop vectorize(enable) interleave_count(2)",
            "clang loop vectorize_width(4) interleave_count(4)",
            "omp simd",
            "omp simd simdlen(4)",
        ] {
            let define = format!("-DHINT={hint}");
            let run = tools.clang(&[&fixed[..], &["-fopenmp-simd", &define]].concat(), &file);
            assert!(run.success, "{hint}: {}", run.errors);
            // For OpenMP, Clang counts the rounds in another way.
            let is_same = run.output == plain.output || hint.starts_with("omp ");
            assert!(is_same, "{hint} changes the code");
            let says_so = run.errors.contains("warning: loop not vectorized");
            let is_expected = level == "-O2" && hint != "clang loop interleave_count(2)";
            assert_eq!(says_so, is_expected, "{hint}: {}", run.errors);
        }
        // Another hint at the same loop keeps its effect.
        let assembly = |hint: &str| {
            let define = format!("-DHINT=clang loop {hint}");
            let run = tools.clang(&[&fixed[..], &[&define]].concat(), &file);
            assert!(run.success, "{hint}: {}", run.errors);
            run.output
        };
        let unrolled = assembly("unroll_count(4)");
        assert_eq!(unrolled != plain.output, level == "-O2");
        for hint in [
            "vectorize_width(4)",
            "vectorize(enable)",
            "interleave_count(2)",
        ] {
            let both = assembly(&format!("{hint} unroll_count(4)"));
            assert_eq!(both, unrolled, "{hint}");
        }
    }
    // Hints that LLVM hands on: at a loop that has two entries until its function is
    // inlined, and at one that LLVM splits. The third hint would only change how a
    // sum is rounded, without any error.
    let code = "#define P(x) _Pragma(#x)\n#define LOOP(x) P(clang loop x)\n\
                static float two(const float *x, int n, int c) {\n\
                int i = 0;\n  float s = 0;\n  if (c)\n    goto in;\n\
                LOOP(OTHER HINT)\n  for (; i < n; i++) {\n  in:\n    s += x[i];\n  }\n\
                return s;\n}\n\
                float one(const float *x, int n) { return two(x, n, 0); }\n\
                void split(int *restrict a, int *restrict b, int *restrict c,\n\
                int *restrict d, int n) {\n\
                LOOP(distribute(enable) HINT)\n  for (int i = 0; i < n; i++) {\n\
                a[i + 1] = a[i] + b[i];\n    c[i] = d[i] * b[i];\n  }\n}\n\
                float sum(int *restrict a, int *restrict b, float *restrict x, int n) {\n\
                float s = 0;\n  LOOP(distribute(enable) HINT)\n\
                for (int i = 0; i < n; i++) {\n    a[i + 1] = a[i] + b[i];\n\
                s += x[i];\n  }\n  return s;\n}\n";
    let handed_on = tools.write("handed-on.c", code);
    for level in ["-O1", "-O2", "-Os"] {
        let assembly = |hint: &str| {
            // Without unrolling, the plain program has a hint at each loop too.
            let hint = format!("-DHINT={hint}");
            let options = [level, "-DOTHER=unroll(disable)", &hint, "-S", "-o", "-"];
            let run = tools.clang(&options, &handed_on);
            assert!(run.success, "{level} {hint}: {}", run.errors);
            run
        };
        let plain = assembly("").output;
        for hint in [
            "vectorize_width(4)",
            "vectorize(assume_safety)",
            "vectorize(enable) vectorize_width(1) interleave_count(4)",
        ] {
            let run = assembly(hint);
            assert_eq!(run.output, plain, "{level} {hint} changes the code");
            let says_so = run.errors.contains("warning: loop not vectorized");
            assert!(says_so, "{hint}: {}", run.errors);
        }
    }
    // LLVM counts the instructions by their names for this.
    let record = format!(
        "-foptimization-record-file={}",
        tools.path("record.yaml").display()
    );
    let options = [
        "-O2",
        "-fsave-optimization-record",
        &record,
        "-S",
        "-o",
        "-",
    ];
    let run = tools.clang(&options, &file);
    assert!(run.success, "{}", run.errors);
    for attribute in ["fastcall", "preserve_most", "regcall"] {
        let code = format!("__attribute__(({attribute})) int f(int x) {{ return x; }}");
        let run = tools.clang(&["-S", "-o", "-"], &tools.write("convention.c", &code));
        let message = format!("'{attribute}' calling convention is not supported for this target");
        assert!(
            run.success && run.errors.contains(&message),
            "{}",
            run.errors
        );
    }
}

/// Checks that operations that are the same as a function of the C library call it.
fn check_library(tools: &Tools) {
    let one = "sin cos tan asin acos atan sinh cosh tanh exp exp2 exp10 log log2 log10";
    let mut calls: Vec<(String, String)> = vec![];
    for (ty, suffix) in [("float", "f"), ("double", "")] {
        let mut add = |function: String, result: &str, builtin: &str, arguments: &str| {
            let code = format!(
                "{result} f({ty} x, {ty} y, int n, int *p, {ty} *q) {{ return {builtin}({arguments}); }}"
            );
            calls.push((function, code));
        };
        for name in one.split(' ') {
            let name = format!("{name}{suffix}");
            add(name.clone(), ty, &format!("__builtin_{name}"), "x");
        }
        for (function, result, builtin, arguments) in [
            ("atan2", ty, "atan2", "x, y"),
            ("ldexp", ty, "ldexp", "x, n"),
            ("frexp", ty, "frexp", "x, p"),
            ("modf", ty, "modf", "x, q"),
            ("lround", "long", "lround", "x"),
            ("llround", "long long", "llround", "x"),
            ("lrint", "long", "lrint", "x"),
            ("llrint", "long long", "llrint", "x"),
            ("canonicalize", ty, "canonicalize", "x"),
        ] {
            let builtin = format!("__builtin_{builtin}{suffix}");
            add(format!("{function}{suffix}"), result, &builtin, arguments);
        }
        for (function, builtin) in [("fminimum", "minimum"), ("fmaximum", "maximum")] {
            let builtin = format!("__builtin_elementwise_{builtin}");
            add(format!("{function}{suffix}"), ty, &builtin, "x, y");
        }
        let power = ["__powisf2", "__powidf2"][usize::from(suffix.is_empty())];
        add(power.into(), ty, &format!("__builtin_powi{suffix}"), "x, n");
    }
    for (function, code) in calls {
        let file = tools.write("library-call.c", &code);
        for options in [["-O0", "-fno-math-errno"], ["-O2", "-ffast-math"]] {
            // With fast math, these can be the same as the simpler comparisons.
            let is_exact = function.contains("imum") || function.contains("canonicalize");
            if is_exact && options[1] == "-ffast-math" {
                continue;
            }
            let run = tools.clang(&[&options[..], &["-S", "-o", "-"]].concat(), &file);
            run.succeeded();
            let names = |line: &str| {
                let mut words = line.split(|c: char| !c.is_alphanumeric() && c != '_');
                words.any(|word| word == function)
            };
            assert!(
                run.output.lines().any(names),
                "{code}: no {function} in {}",
                run.output
            );
        }
    }
}

/// Checks the text of internal errors, and that they leave no output.
fn check_internal(model: &TargetModel, tools: &Tools) {
    let target = &model.names.triple;
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!(
        "internal check failed in function 'f': pseudo-instruction reached {}AsmPrinter: \
         PATCHABLE_FUNCTION_ENTER.\nThis is a bug in the compiler backend, not in your program. No output \
         was written.\nPlease report it at {}, with this message, the command line, and if \
         possible a small program that shows it.\nTarget: {target}, verified-backend {version}, \
         LLVM 23.1.7\n",
        model.names.id,
        ADDRESS.trim(),
    );
    // LLVM has an instruction for this that no target must know.
    let code = "define void @f() \"patchable-function-entry\"=\"3\" {\n  ret void\n}\n";
    let file = tools.write("internal.ll", code);
    let (run, has_output) = compile(tools, &["-O1"], &file);
    assert!(!run.success && !has_output);
    let output = tools.path("internal.o");
    fs::write(&output, "an older result").unwrap();
    let arguments = ["-filetype=obj", "-o", output.to_str().unwrap()];
    let other = tools.try_llc(&arguments, &file);
    // LLVM opens the file before it compiles, so the older result is gone too.
    assert!(!output.exists());
    for run in [Ok(run), other] {
        assert_internal_error(run, &expected);
    }
}

/// Checks that LLVM's own message for a crash names our address, and not LLVM's.
fn check_crashes(tools: &Tools) {
    let request = format!("PLEASE submit a bug report to {}", ADDRESS.trim());
    let file = tools.write("crash.c", "#pragma clang __debug crash\n");
    let run = tools.try_clang(&["-fno-crash-diagnostics", "-c", "-o", "/dev/null"], &file);
    assert_internal_error(run, &request);

    // llc waits for its input, and the signal is what a wrong access causes.
    let mut llc = Command::new(tools.program("llc"))
        .args(["-o", "-", "-"])
        .env("LLVM_DISABLE_SYMBOLIZATION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = llc.stdin.take().unwrap();
    // More than a pipe holds, so that llc has begun to read when this returns.
    input.write_all(&vec![b'\n'; 1 << 20]).unwrap();
    let kill = Command::new("kill")
        .args(["-SEGV", &llc.id().to_string()])
        .status();
    assert!(kill.unwrap().success());
    let mut errors = String::new();
    llc.stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .unwrap();
    assert!(!llc.wait().unwrap().success());
    assert!(errors.contains(&request), "{errors}");
}

/// Checks a function whose long jumps to one target need more code to restore
/// registers than a jump reaches. Without the error, LLVM never ends. Only
/// toyshort's jumps are short enough for a program of a normal size.
pub fn check_many_long_jumps(isa: &str, tools: &Tools) {
    for (count, is_refused) in [(200, false), (1000, isa == "toyshort")] {
        // With the loop, all registers are in use at the jumps.
        let mut code = "unsigned f(volatile unsigned *p, unsigned limit) {\n\
                        unsigned i = 0;\ntop:\nif (i >= limit) goto done;\n"
            .to_owned();
        for number in 0..count {
            writeln!(
                code,
                "*p = *p + {}; if (*p == {}) goto done;",
                number % 50,
                number % 60
            )
            .unwrap();
        }
        code += "i++; goto top;\ndone:\nreturn *p;\n}\n";
        let file = tools.write("many-long-jumps.c", &code);
        for level in ["-O0", "-O2"] {
            let (run, has_output) = compile(tools, &[level], &file);
            assert_eq!(run.success, !is_refused, "{count} {level}: {}", run.errors);
            assert_eq!(run.success, has_output);
            if is_refused {
                assert_clear_error(&run, &format!("in function 'f': {TOO_MANY_LONG_JUMPS}"));
                // Once, although many jumps are too long.
                assert_eq!(run.errors.matches(TOO_MANY_LONG_JUMPS).count(), 1);
            }
        }
    }
}

/// Checks calls with so many arguments on the stack that the compiler can no
/// longer save registers beyond them. How many work depends on the registers that
/// it chooses, so a larger number can work again.
pub fn check_many_arguments(isa: &str, tools: &Tools) {
    const VALUES: usize = 24;
    let compile = |seed: u64, count: usize| {
        let mut rng = StdRng::seed_from_u64(seed);
        let list = |item: &dyn Fn(usize) -> String, count| {
            (0..count).map(item).collect::<Vec<_>>().join(",")
        };
        let name = |n: usize| format!("x{}", n % VALUES);
        // More values are in use at the same time than there are registers.
        let mut code = format!(
            "void many({});\nextern volatile int v;\nint f(int n) {{\nint {};\nfor (; n; n--) {{\n",
            list(&|_| "int".into(), count),
            list(&|n| format!("x{n} = v"), VALUES),
        );
        for _ in 0..90 {
            let [to, a, b] = [(); 3].map(|()| rng.random_range(0..VALUES));
            let operator = ["+", "-", "^"][rng.random_range(0..3)];
            writeln!(code, "x{to} {operator}= x{a} * x{b};").unwrap();
        }
        let sum = list(&name, VALUES).replace(',', " + ");
        write!(
            code,
            "}}\nmany({});\nreturn {sum};\n}}\n",
            list(&name, count)
        )
        .unwrap();
        let file = tools.write("many-arguments.c", &code);
        let (run, has_output) = self::compile(tools, &["-O2"], &file);
        if !run.success {
            let message = "in function 'f': a call has too many arguments on the stack";
            assert_clear_error(&run, message);
        }
        assert_eq!(run.success, has_output);
        run.success
    };
    let mut limits = vec![];
    for seed in 0..4 {
        let mut works = 30;
        assert!(compile(seed, works));
        for count in [150, 300, 520, 600, 1100, 2200, 9000] {
            if compile(seed, count) {
                works = count;
                continue;
            }
            let mut fails = count;
            while fails - works > 1 {
                let middle = usize::midpoint(works, fails);
                match compile(seed, middle) {
                    true => works = middle,
                    false => fails = middle,
                }
            }
            limits.push(works);
            break;
        }
    }
    println!("the largest numbers of arguments that work before one that does not: {limits:?}");
    // Their loads and stores reach only the nearest part of the stack.
    let must_fail = ["rv32im", "toyshort"].contains(&isa);
    assert!(!must_fail || !limits.is_empty());
}
