//! Copies of values that are larger than registers, in the simulator. LLVM copies
//! some structures of plain C as vectors, and generated targets then copy each
//! element. Bit-fields and `_BitInt` need integers of up to 16 bytes.
use std::{fmt::Write, ops::Range};

use isa_spec::machine::Endianness;
use model::TargetModel;

use crate::{run, tools::Tools};

/// The size in bytes of the memory that functions copy from and to.
const MEMORY: u32 = 80;

/// The element types that C has, and their sizes in bytes.
const ELEMENTS: [(&str, u32); 7] = [
    ("i8", 1),
    ("i16", 2),
    ("i32", 4),
    ("i64", 8),
    ("float", 4),
    ("double", 8),
    ("ptr", 4),
];

/// Where a byte that a function stores comes from.
#[derive(Clone, Copy)]
enum Source {
    Zero,
    /// The byte at this offset.
    Byte(u32),
    /// Eight copies of the highest bit of the byte at this offset.
    Sign(u32),
}

impl Source {
    fn value(self) -> u8 {
        // All bytes differ and none is 0. Some have their highest bit set.
        let byte = |offset| (45 * offset + 129) as u8;
        match self {
            Self::Zero => 0,
            Self::Byte(offset) => byte(offset),
            Self::Sign(offset) => (byte(offset) as i8 >> 7) as u8,
        }
    }
}

fn bytes(offsets: Range<u32>) -> Vec<Source> {
    offsets.map(Source::Byte).collect()
}

/// The accesses that a function must do, of a number of bytes in pieces of one
/// size.
#[derive(Clone, Copy)]
struct Accesses {
    start: u32,
    bytes: u32,
    size: u32,
}

#[derive(Clone)]
struct Function {
    name: String,
    /// LLVM IR between the start of the function and `ret`. `%which` is an `i1`.
    body: String,
    /// The offset in the target, and what is there if `%which` is 0 and 1.
    start: u32,
    stored: [Vec<Source>; 2],
    /// The loads and stores, if they are volatile.
    volatile: Option<[Accesses; 2]>,
}

fn place(memory: &str, offset: u32) -> String {
    format!("ptr getelementptr (i8, ptr @{memory}, i32 {offset})")
}

/// Alignments of the source and the target.
const ALIGNMENTS: [[u32; 2]; 4] = [[1, 2], [2, 4], [4, 8], [8, 1]];

/// Every element type and number of elements, at addresses with less and more
/// alignment than an element has.
fn vectors() -> Vec<Function> {
    let mut functions = vec![];
    for (element, size) in ELEMENTS {
        for count in [2, 3, 4, 5] {
            for [from, to] in ALIGNMENTS {
                let ty = format!("<{count} x {element}>");
                let load = format!(
                    "%v = load volatile {ty}, {}, align {from}\n",
                    place("from", from)
                );
                let store = format!("store volatile {ty} %v, {}, align {to}\n", place("to", to));
                // An element is one access, unless that is impossible.
                let accesses = |start: u32| Accesses {
                    start,
                    bytes: count * size,
                    size: start.min(size).min(4),
                };
                let stored = bytes(from..from + count * size);
                functions.push(Function {
                    name: format!("copy_{element}_{count}_{from}_{to}"),
                    body: [&*load, &store].concat(),
                    start: to,
                    stored: [stored.clone(), stored],
                    volatile: Some([from, to].map(accesses)),
                });
                // The loads must stay if nothing uses the value.
                let none = Accesses {
                    bytes: 0,
                    ..accesses(to)
                };
                functions.push(Function {
                    name: format!("load_{element}_{count}_{from}"),
                    body: load,
                    start: to,
                    stored: [vec![], vec![]],
                    volatile: Some([accesses(from), none]),
                });
            }
        }
    }
    functions
}

/// Integers of up to 16 bytes that are extended after a load, or truncated
/// before a store.
fn integers(order: Endianness) -> Vec<Function> {
    let mut functions = vec![];
    for size in 5..16 {
        let small = format!("i{}", 8 * size);
        for [from, to] in ALIGNMENTS {
            let mut add = |cast: &str, from_type: &str, to_type: &str, stored: Vec<Source>| {
                functions.push(Function {
                    name: format!("{cast}_{small}_{from}_{to}"),
                    body: format!(
                        "%v = load {from_type}, {}, align {from}\n\
                         %r = {cast} {from_type} %v to {to_type}\n\
                         store {to_type} %r, {}, align {to}\n",
                        place("from", from),
                        place("to", to)
                    ),
                    start: to,
                    stored: [stored.clone(), stored],
                    volatile: None,
                });
            };
            let value = bytes(from..from + size);
            let highest = match order {
                Endianness::Little => from + size - 1,
                Endianness::Big => from,
            };
            for (cast, source) in [("zext", Source::Zero), ("sext", Source::Sign(highest))] {
                let rest = vec![source; 16 - size as usize];
                let stored = match order {
                    Endianness::Little => [value.clone(), rest].concat(),
                    Endianness::Big => [rest, value.clone()].concat(),
                };
                add(cast, &small, "i128", stored);
            }
            let kept = match order {
                Endianness::Little => value,
                Endianness::Big => bytes(from + 16 - size..from + 16),
            };
            add("trunc", "i128", &small, kept);
        }
    }
    functions
}

/// Other operations that LLVM's optimizer needs for such copies.
fn operations() -> Vec<Function> {
    let mut functions = vec![];
    let mut add = |name: &str, body: String, stored: [Vec<Source>; 2]| {
        functions.push(Function {
            name: name.into(),
            body,
            start: 8,
            stored,
            volatile: None,
        });
    };
    let load = |name: &str, ty: &str, offset| {
        format!("%{name} = load {ty}, {}, align 1\n", place("from", offset))
    };
    let store =
        |ty: &str, value: &str| format!("store {ty} {value}, {}, align 1\n", place("to", 8));
    let words = |words: &[u32]| -> Vec<Source> {
        let words = words.iter();
        words
            .flat_map(|word| bytes(4 * word..4 * word + 4))
            .collect()
    };
    let same = |bytes: Vec<Source>| [bytes.clone(), bytes];

    // A bitcast keeps the bytes in memory, whatever the byte order.
    let bitcasts = [
        ("<4 x i32>", "<8 x i16>", 16),
        ("<8 x i16>", "<4 x i32>", 16),
        ("<16 x i8>", "<2 x i64>", 16),
        ("<2 x i64>", "<16 x i8>", 16),
        ("<3 x i64>", "<6 x float>", 24),
        ("<4 x i32>", "i128", 16),
        ("i64", "<4 x i16>", 8),
        ("<2 x i32>", "double", 8),
        ("<4 x i8>", "i32", 4),
        ("<5 x i32>", "i160", 20),
        ("i160", "<5 x i32>", 20),
        ("<3 x i16>", "i48", 6),
    ];
    // `memset` of a structure of pointers makes the first of these casts.
    for (name, from, to) in [
        ("inttoptr", "<3 x i32>", "<3 x ptr>"),
        ("ptrtoint", "<3 x ptr>", "<3 x i32>"),
    ] {
        let cast = format!("%r = {name} {from} %v to {to}\n");
        let body = [load("v", from, 0), cast, store(to, "%r")].concat();
        add(name, body, same(bytes(0..12)));
    }
    for (index, (from, to, size)) in bitcasts.into_iter().enumerate() {
        let cast = format!("%r = bitcast {from} %v to {to}\n");
        let body = [load("v", from, 0), cast, store(to, "%r")].concat();
        add(&format!("bitcast_{index}"), body, same(bytes(0..size)));
    }

    let ty = "<5 x i32>";
    let [v, w] = [load("v", ty, 0), load("w", ty, 20)];
    let last = load("last", "i32", 36);
    let result = store(ty, "%r");
    let [first, second] = [[0, 1, 2, 3, 4], [5, 6, 7, 8, 9]].map(|w| words(&w));
    let code = format!("%r = select i1 %which, {ty} %v, {ty} %w\n");
    let body = [&*v, &w, &code, &result].concat();
    add("select", body, [second, first.clone()]);
    let code = format!(
        "br i1 %which, label %then, label %end\nthen:\n{v}br label %end\n\
         end:\n%r = phi {ty} [ zeroinitializer, %entry ], [ %v, %then ]\n"
    );
    let body = [&*code, &result].concat();
    add("phi", body, [vec![Source::Zero; 20], first.clone()]);
    let code = format!("%r = freeze {ty} %v\n");
    add("freeze", [&*v, &code, &result].concat(), same(first));

    let code = format!("%r = shufflevector {ty} %v, {ty} %w, <3 x i32> <i32 7, i32 3, i32 0>\n");
    let body = [&*v, &w, &code, &store("<3 x i32>", "%r")].concat();
    add("shuffle", body, same(words(&[7, 3, 0])));
    let code = format!("%r = insertelement {ty} %v, i32 %last, i32 1\n");
    let inserted = words(&[0, 9, 2, 3, 4]);
    let body = [&*v, &last, &code, &result].concat();
    add("insert", body, same(inserted));
    let code = format!("%r = extractelement {ty} %v, i32 3\n");
    let body = [&*v, &code, &store("i32", "%r")].concat();
    add("extract", body, same(words(&[3])));
    // An index that the compiler does not know. A vector of 40 bytes would need
    // more alignment than any stack has if it were aligned to its size.
    let index = "%index = select i1 %which, i32 4, i32 1\n";
    let code = "%r = extractelement <5 x i64> %v, i32 %index\n";
    let wide = "<5 x i64>";
    let body = [&*load("v", wide, 0), index, code, &store("i64", "%r")].concat();
    add("extract_variable", body, [bytes(8..16), bytes(32..40)]);
    let code = "%r = insertelement <5 x i64> %v, i64 %new, i32 %index\n";
    let value = load("new", "i64", 72);
    let body = [
        &*load("v", wide, 0),
        &value,
        index,
        code,
        &store(wide, "%r"),
    ]
    .concat();
    let replaced = |from, to| [bytes(0..from), bytes(72..80), bytes(to..40)].concat();
    add("insert_variable", body, [replaced(8, 16), replaced(32, 40)]);
    // Only the first element has a value.
    let code = format!("%r = insertelement {ty} poison, i32 %last, i32 0\n");
    let body = [&*last, &code, &result].concat();
    add("undefined", body, same(words(&[9])));
    functions
}

fn ir(functions: &[Function]) -> String {
    let bytes = (0..MEMORY).map(|n| format!("i8 {}", Source::Byte(n).value()));
    let mut ir = format!(
        "@from = global [{MEMORY} x i8] [{}], align 8\n\
         @to = global [{MEMORY} x i8] zeroinitializer, align 8\n",
        bytes.collect::<Vec<_>>().join(", ")
    );
    for function in functions {
        // The simulator returns only registers, so each call reads one word.
        writeln!(
            ir,
            "define i32 @{}(i32 %word, i32 %condition) {{\n\
             entry:\n%which = trunc i32 %condition to i1\n{}\
             %address = getelementptr i32, ptr @to, i32 %word\n\
             %result = load i32, ptr %address, align 4\nret i32 %result\n}}",
            function.name, function.body
        )
        .unwrap();
    }
    ir
}

pub fn check(model: &TargetModel, tools: &Tools) {
    let order = model.machine.data_endianness;
    let functions = [vectors(), integers(order), operations()].concat();
    let library = run::library(tools, "copies-", &[]);
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("copies{level}.ll");
        let program = run::compile(model, tools, &name, &ir(&functions), &arguments, &library);
        let mut caller = program.caller();
        let [from, to] = ["from", "to"].map(|name| program.symbol(name).unwrap());
        for function in &functions {
            let name = &function.name;
            let address = program.symbol(name).unwrap();
            for (which, stored) in function.stored.iter().enumerate() {
                let mut found = vec![];
                for word in 0..MEMORY / 4 {
                    let call = caller.call(address, &[word, which as u32], 100_000);
                    let call = call.unwrap_or_else(|failure| panic!("{name}{level}: {failure}"));
                    let result = call.results[0];
                    found.extend(match order {
                        Endianness::Little => result.to_le_bytes(),
                        Endianness::Big => result.to_be_bytes(),
                    });
                    if let Some(expected) = function.volatile {
                        check_accesses(name, call.accesses, [from, to], expected);
                    }
                }
                for (index, byte) in found.into_iter().enumerate() {
                    let copied = (index as u32).checked_sub(function.start);
                    let source = copied.and_then(|index| stored.get(index as usize));
                    let expected = source.map_or(0, |source| source.value());
                    // `undefined` may store anything after its first element.
                    let is_open = name == "undefined" && source.is_none();
                    if !is_open {
                        assert_eq!(byte, expected, "{name}{level}, {which}: byte {index}");
                    }
                }
            }
        }
    }
    println!("{} functions copy large values", functions.len());
}

/// Checks that a function loads and stores exactly what is `expected`, except for
/// the load of its result.
fn check_accesses(
    name: &str,
    mut accesses: Vec<(u32, u16)>,
    memory: [u32; 2],
    expected: [Accesses; 2],
) {
    let is_in = |start: u32, address: u32| (start..start + MEMORY).contains(&address);
    // The function reads its result in the end.
    let mut addresses = accesses.iter();
    let last = addresses.rposition(|(address, _)| is_in(memory[1], *address));
    accesses.remove(last.expect("the function has a result"));
    for (memory, expected) in memory.into_iter().zip(expected) {
        let accesses = accesses.iter().copied();
        let mut found: Vec<_> = accesses
            .filter(|(address, _)| is_in(memory, *address))
            .collect();
        found.sort_unstable();
        let Accesses { start, bytes, size } = expected;
        let expected = (0..bytes / size).map(|n| (memory + start + n * size, size as u16));
        assert_eq!(found, expected.collect::<Vec<_>>(), "{name}");
    }
}
