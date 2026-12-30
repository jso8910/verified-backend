//! Compares the LLVM IR that Clang writes for random calls with the ABI.
//!
//! Clang decides what goes by pointer, and the backend places the words of what
//! is left. So the arguments in the IR, placed without any rule about pointers,
//! must be where [`Abi::assign`] puts those of the C call.
use std::fmt::Write;

use isa_abi::{
    Abi,
    call::{Kind, Location, Passing, Value},
    data::Layout,
};
use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::tools::Tools;

const CALLS: usize = 2000;
/// The largest structure in bytes that Clang passes as an array of its words.
const MAX_ARRAY: u32 = 64;

struct CType {
    name: String,
    value: Value,
    /// How a narrow integer is widened.
    extension: Option<&'static str>,
}

impl CType {
    fn scalar(name: &str, layout: Layout, extension: Option<&'static str>) -> Self {
        Self {
            name: name.into(),
            value: Value::scalar(layout),
            extension,
        }
    }
}

pub fn check(abi: &Abi, tools: &Tools) {
    let (types, mut source) = types(abi);
    let mut rng = StdRng::seed_from_u64(9);
    let mut pick = |types: &[CType]| rng.random_range(0..types.len());
    // Those that `...` does not promote.
    let promoted = |ty: &CType| {
        ty.value.kind == Kind::Aggregate || ty.value.layout.size >= 4 && ty.name != "float"
    };
    let mut calls = vec![];
    for call in 0..CALLS {
        // The first type is void.
        let result = pick(&types);
        let named: Vec<usize> = (0..1 + call % 7).map(|_| 1 + pick(&types[1..])).collect();
        let variadic = (0..call % 5).map(|_| 1 + pick(&types[1..]));
        let variadic: Vec<usize> = variadic.filter(|&ty| promoted(&types[ty])).collect();
        let names: Vec<_> = named.iter().map(|&ty| &*types[ty].name).collect();
        let dots = if variadic.is_empty() { "" } else { ", ..." };
        let values = named.iter().chain(&variadic);
        let values: Vec<_> = values
            .map(|&ty| format!("*({}*)p", types[ty].name))
            .collect();
        writeln!(
            source,
            "{} f{call}({}{dots});\nvoid g{call}(void *p) {{ f{call}({}); }}",
            types[result].name,
            names.join(", "),
            values.join(", "),
        )
        .unwrap();
        calls.push((result, named, variadic));
    }
    let path = tools.write("calls.c", &source);
    let run = tools.clang(&["-S", "-emit-llvm", "-o", "-"], &path);
    run.succeeded();
    let mut lines = run.output.lines();
    for (call, (result, named, variadic)) in calls.into_iter().enumerate() {
        let function = format!(" @f{call}(");
        let line = lines.find(|line| line.contains(" call ") && line.contains(&function));
        let line = line.expect("has the call");
        let (before, arguments) = line.split_once(&function).unwrap();
        let types = |list: &[usize]| list.iter().map(|&ty| &types[ty]).collect::<Vec<_>>();
        let ir = Ir {
            result: before.split_once(" call ").unwrap().1,
            arguments: split_arguments(arguments),
        };
        check_call(
            abi,
            types(&[result])[0],
            &types(&named),
            &types(&variadic),
            &ir,
        )
        .unwrap_or_else(|error| panic!("{error}\n{line}\n{result} {named:?} {variadic:?}"));
    }
    println!("{CALLS} calls compiled by Clang");
}

/// C types, and C source that defines them and checks their layout.
fn types(abi: &Abi) -> (Vec<CType>, String) {
    let data = &abi.data;
    let byte = Layout::natural(1);
    let mut types = vec![
        CType::scalar("void", Layout { size: 0, align: 1 }, None),
        CType::scalar("_Bool", byte, Some("zeroext")),
        CType::scalar(
            "char",
            byte,
            Some(if data.char_signed {
                "signext"
            } else {
                "zeroext"
            }),
        ),
        CType::scalar("signed char", byte, Some("signext")),
        CType::scalar("unsigned char", byte, Some("zeroext")),
        CType::scalar("short", data.short, Some("signext")),
        CType::scalar("unsigned short", data.short, Some("zeroext")),
        CType::scalar("int", data.int, None),
        CType::scalar("unsigned", data.int, None),
        CType::scalar("long", data.long, None),
        CType::scalar("long long", data.long_long, None),
        CType::scalar("char *", data.pointer, None),
        CType::scalar("float", data.float, None),
        CType::scalar("double", data.double, None),
        CType::scalar("long double", data.long_double, None),
        CType::scalar(
            "__WCHAR_TYPE__",
            data.wchar,
            narrow_extension(data.wchar, data.wchar_signed),
        ),
        CType::scalar("__SIZE_TYPE__", data.pointer, None),
    ];
    let mut source = format!(
        "_Static_assert(((char)-1 < 0) == {}, \"\");\n\
         _Static_assert((((__WCHAR_TYPE__)-1) < 0) == {}, \"\");\n\
         _Static_assert(__BIGGEST_ALIGNMENT__ == {}, \"\");\n",
        i32::from(data.char_signed),
        i32::from(data.wchar_signed),
        data.max_align,
    );
    for align in [1, 2, 4, 8, 16] {
        // Small ones, those around the limit for arrays, and a large one.
        let sizes = (0..=40).chain(56..=80).chain([4096]);
        for size in sizes.filter(|size| size % align == 0) {
            let name = format!("struct s{size}_{align}");
            writeln!(source, "{name} {{ _Alignas({align}) char c[{size}]; }};").unwrap();
            types.push(CType {
                name,
                value: Value::aggregate(Layout { size, align }),
                extension: None,
            });
        }
    }
    for CType { name, value, .. } in &types[1..] {
        let Layout { size, align } = value.layout;
        writeln!(
            source,
            "_Static_assert(sizeof({name}) == {size} && _Alignof({name}) == {align}, \"\");"
        )
        .unwrap();
    }
    (types, source)
}

fn narrow_extension(layout: Layout, signed: bool) -> Option<&'static str> {
    (layout.size < 4).then_some(if signed { "signext" } else { "zeroext" })
}

/// A call in LLVM IR.
struct Ir<'a> {
    result: &'a str,
    arguments: Vec<&'a str>,
}

/// Splits `i32 %0, ptr sret(%struct.s) %1) #3` at its commas.
fn split_arguments(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut arguments) = (0, 0, vec![]);
    for (index, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ',' | ')' if depth == 0 => {
                arguments.push(text[start..index].trim());
                start = index + 1;
                if c == ')' {
                    break;
                }
            }
            ')' => depth -= 1,
            _ => {}
        }
    }
    arguments.retain(|argument| !argument.is_empty());
    arguments
}

/// Whether an argument is a structure that the backend copies from memory.
fn is_in_memory(text: &str) -> bool {
    text.contains(" byval(")
}

/// What the backend sees of an argument.
pub fn ir_value(text: &str) -> Value {
    if let Some((_, structure)) = text.split_once(" byval(") {
        let (ty, attributes) = structure.split_once(')').unwrap();
        // The names of the structures in C have their size and alignment.
        let size = match ty.strip_prefix("%struct.s") {
            Some(name) => name.split('_').next().unwrap().parse().unwrap(),
            None => ir_value(ty).layout.size,
        };
        let align = attributes.split_once("align ").unwrap().1;
        let align = align.split(' ').next().unwrap().parse().unwrap();
        return Value::aggregate(Layout { size, align });
    }
    let array = text.strip_prefix('[').and_then(|text| text.split_once(']'));
    let (count, element) = match array {
        Some((array, _)) => {
            let (count, element) = array.split_once(" x ").unwrap();
            (Some(count.parse::<u32>().unwrap()), element)
        }
        None => (None, text.split(' ').next().unwrap()),
    };
    let size = match element {
        "i1" | "i8" | "i16" | "i32" | "float" | "ptr" => 4,
        "i64" | "double" => 8,
        "fp128" => 16,
        _ => panic!("unexpected type in {text}"),
    };
    let layout = Layout::natural(size);
    match count {
        Some(count) => Value::aggregate(Layout {
            size: count * size,
            ..layout
        }),
        None => Value::scalar(layout),
    }
}

/// The ABI for the arguments that Clang has not replaced by pointers.
pub fn without_pointers(abi: &Abi) -> Abi {
    let mut abi = abi.clone();
    abi.call.by_reference_above = None;
    abi.call.aggregates_by_reference = false;
    abi.call.spilled_aggregates_by_reference = false;
    abi
}

fn check_call(
    abi: &Abi,
    result: &CType,
    named: &[&CType],
    variadic: &[&CType],
    ir: &Ir,
) -> Result<(), String> {
    let values = named.iter().map(|ty| ty.value);
    let values: Vec<_> = values
        .chain(variadic.iter().map(|ty| ty.value.variadic()))
        .collect();
    let has_result = result.name != "void";
    let expected = abi.assign(has_result.then_some(result.value), &values);

    let backend = without_pointers(abi);
    let is_padding = |text: &str| text.ends_with("undef") || text.ends_with("poison");
    // Only a passed value is variadic, and those come last.
    let passed = expected
        .arguments
        .iter()
        .map(|passing| *passing != Passing::Direct(vec![]));
    let passed: Vec<_> = passed.collect();
    let count_variadic = passed[named.len()..]
        .iter()
        .filter(|passed| **passed)
        .count();
    let first_variadic = ir.arguments.len().saturating_sub(count_variadic);
    let ir_values = ir.arguments.iter().enumerate().map(|(index, text)| {
        let value = ir_value(text);
        if index < first_variadic {
            value
        } else {
            value.variadic()
        }
    });
    let ir_values: Vec<_> = ir_values.collect();
    let placed = backend.assign(None, &ir_values);
    let places = ir.arguments.iter().zip(&placed.arguments);
    let mut places = places.filter(|(text, _)| !is_padding(text));

    let same = |what: &str, text: &str, ty: &CType, expected: &Passing, actual: &[Location]| {
        let (is_right, expected) = match expected {
            Passing::Indirect(place) => (
                text.starts_with("ptr") && !is_in_memory(text),
                std::slice::from_ref(place),
            ),
            Passing::Direct(words) => {
                let is_structure = ty.value.kind == Kind::Aggregate;
                let is_right = if is_structure && ty.value.layout.size > MAX_ARRAY {
                    let highest = abi.call.max_stack_argument_alignment.max(4);
                    let align = ty.value.layout.align.clamp(4, highest);
                    is_in_memory(text) && ir_value(text).layout.align == align
                } else {
                    text.starts_with('[') == is_structure && !is_in_memory(text)
                };
                (is_right, &words[..])
            }
        };
        if !is_right {
            return Err(format!("{what} has the wrong type: {text}"));
        }
        if actual != expected {
            return Err(format!("{what} is in {actual:?}, not {expected:?}"));
        }
        let extension = ["signext", "zeroext"]
            .into_iter()
            .find(|e| text.contains(e));
        if extension != ty.extension {
            return Err(format!("{what} has the wrong extension: {text}"));
        }
        Ok(())
    };
    let mut next = || {
        let (text, passing) = places.next().ok_or("too few arguments")?;
        let Passing::Direct(words) = passing else {
            unreachable!("nothing goes by pointer")
        };
        Ok::<_, String>((*text, &words[..]))
    };

    match &expected.result {
        Some(passing @ Passing::Indirect(_)) => {
            let (text, words) = next()?;
            if !text.contains(" sret(") || !ir.result.starts_with("void") {
                return Err("the result needs an address".into());
            }
            same("the address of the result", text, result, passing, words)?;
        }
        Some(Passing::Direct(words)) if !words.is_empty() => {
            same(
                "the result",
                ir.result,
                result,
                &expected.result.clone().unwrap(),
                words,
            )?;
            let value = ir_value(
                ir.result
                    .trim_start_matches("signext ")
                    .trim_start_matches("zeroext "),
            );
            if value.layout.size.div_ceil(4) as usize != words.len() {
                return Err(format!("the result has the wrong size: {}", ir.result));
            }
        }
        _ if !ir.result.starts_with("void") => return Err("there is no result".into()),
        _ => {}
    }
    let types = named.iter().chain(variadic);
    for (index, (ty, passing)) in types.zip(&expected.arguments).enumerate() {
        if passed[index] {
            let (text, words) = next()?;
            same(&format!("argument {index}"), text, ty, passing, words)?;
        }
    }
    if places.next().is_some() {
        return Err("too many arguments".into());
    }
    if placed.stack_size != expected.stack_size {
        return Err(format!(
            "{} bytes of stack, not {}",
            placed.stack_size, expected.stack_size
        ));
    }
    Ok(())
}
