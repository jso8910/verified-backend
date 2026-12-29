//! Copies of vectors in the simulator. LLVM copies some structures of plain C as
//! vectors, and generated targets then copy each element.
use std::fmt::Write;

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

/// Where a byte that a function stores comes from: an offset, or it is 0.
type Source = Option<u32>;

struct Function {
    name: String,
    /// LLVM IR between the start of the function and `ret`. `%which` is an `i1`.
    body: String,
    /// The offset in the target, and what is there if `%which` is 0 and 1.
    start: u32,
    stored: [Vec<Source>; 2],
    /// For volatile copies: the offset in the source, and the size of each load
    /// and store.
    volatile: Option<(u32, [u32; 2])>,
}

fn place(memory: &str, offset: u32) -> String {
    format!("ptr getelementptr (i8, ptr @{memory}, i32 {offset})")
}

/// Every element type and number of elements, at addresses with less and more
/// alignment than an element has.
fn copies() -> Vec<Function> {
    let mut functions = vec![];
    for (element, size) in ELEMENTS {
        for count in [2, 3, 4, 5] {
            for [from, to] in [[1, 2], [2, 4], [4, 8], [8, 1]] {
                let ty = format!("<{count} x {element}>");
                let bytes: Vec<_> = (from..from + count * size).map(Some).collect();
                functions.push(Function {
                    name: format!("copy_{element}_{count}_{from}_{to}"),
                    body: format!(
                        "%v = load volatile {ty}, {}, align {from}\n\
                         store volatile {ty} %v, {}, align {to}\n",
                        place("from", from),
                        place("to", to)
                    ),
                    start: to,
                    stored: [bytes.clone(), bytes],
                    // An element is one access, unless that is impossible.
                    volatile: Some((from, [from, to].map(|align| align.min(size).min(4)))),
                });
            }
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
    let words = |words: &[Option<u32>]| -> Vec<Source> {
        let bytes = |word: &Option<u32>| (0..4).map(|i| Some(4 * (*word)? + i)).collect::<Vec<_>>();
        words.iter().flat_map(bytes).collect()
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
        add(name, body, same((0..12).map(Some).collect()));
    }
    for (index, (from, to, bytes)) in bitcasts.into_iter().enumerate() {
        let cast = format!("%r = bitcast {from} %v to {to}\n");
        let body = [load("v", from, 0), cast, store(to, "%r")].concat();
        let bytes = (0..bytes).map(Some).collect();
        add(&format!("bitcast_{index}"), body, same(bytes));
    }

    let ty = "<5 x i32>";
    let [v, w] = [load("v", ty, 0), load("w", ty, 20)];
    let last = load("last", "i32", 36);
    let result = store(ty, "%r");
    let [first, second] = [[0, 1, 2, 3, 4], [5, 6, 7, 8, 9]].map(|w| words(&w.map(Some)));
    let code = format!("%r = select i1 %which, {ty} %v, {ty} %w\n");
    let body = [&*v, &w, &code, &result].concat();
    add("select", body, [second, first.clone()]);
    let code = format!(
        "br i1 %which, label %then, label %end\nthen:\n{v}br label %end\n\
         end:\n%r = phi {ty} [ zeroinitializer, %entry ], [ %v, %then ]\n"
    );
    let body = [&*code, &result].concat();
    add("phi", body, [vec![None; 20], first.clone()]);
    let code = format!("%r = freeze {ty} %v\n");
    add("freeze", [&*v, &code, &result].concat(), same(first));

    let code = format!("%r = shufflevector {ty} %v, {ty} %w, <3 x i32> <i32 7, i32 3, i32 0>\n");
    let body = [&*v, &w, &code, &store("<3 x i32>", "%r")].concat();
    add("shuffle", body, same(words(&[Some(7), Some(3), Some(0)])));
    let code = format!("%r = insertelement {ty} %v, i32 %last, i32 1\n");
    let inserted = words(&[Some(0), Some(9), Some(2), Some(3), Some(4)]);
    let body = [&*v, &last, &code, &result].concat();
    add("insert", body, same(inserted));
    let code = format!("%r = extractelement {ty} %v, i32 3\n");
    let body = [&*v, &code, &store("i32", "%r")].concat();
    add("extract", body, same(words(&[Some(3)])));
    // Only the first element has a value.
    let code = format!("%r = insertelement {ty} poison, i32 %last, i32 0\n");
    let body = [&*last, &code, &result].concat();
    add("undefined", body, same(words(&[Some(9)])));
    functions
}

fn ir(functions: &[Function]) -> String {
    let bytes = (1..=MEMORY).map(|byte| format!("i8 {byte}"));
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
    let functions: Vec<_> = copies().into_iter().chain(operations()).collect();
    let library = run::library(tools, "vectors-", &[]);
    for level in ["-O0", "-O2"] {
        let arguments = [level, "-verify-machineinstrs"];
        let name = format!("vectors{level}.ll");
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
                    found.extend(match model.machine.data_endianness {
                        Endianness::Little => result.to_le_bytes(),
                        Endianness::Big => result.to_be_bytes(),
                    });
                    if let Some((start, sizes)) = function.volatile {
                        check_accesses(function, call.accesses, [from, to], start, sizes);
                    }
                }
                for (index, byte) in found.into_iter().enumerate() {
                    let copied = (index as u32).checked_sub(function.start);
                    let source = copied.and_then(|index| stored.get(index as usize));
                    // The value of the byte at offset n is n + 1.
                    let expected = source.map_or(0, |source| source.map_or(0, |n| n as u8 + 1));
                    // `undefined` may store anything after its first element.
                    let is_open = name == "undefined" && source.is_none();
                    if !is_open {
                        assert_eq!(byte, expected, "{name}{level}, {which}: byte {index}");
                    }
                }
            }
        }
    }
    println!("{} functions copy vectors", functions.len());
}

/// Checks that a volatile copy loads and stores every byte once, with accesses
/// of the expected sizes.
fn check_accesses(
    function: &Function,
    mut accesses: Vec<(u32, u16)>,
    memory: [u32; 2],
    start: u32,
    sizes: [u32; 2],
) {
    let is_in = |start: u32, address: u32| (start..start + MEMORY).contains(&address);
    // The function reads its result in the end.
    let last = accesses
        .iter()
        .rposition(|(address, _)| is_in(memory[1], *address));
    accesses.remove(last.expect("the function has a result"));
    let bytes = function.stored[0].len() as u32;
    for ((memory, start), size) in memory.into_iter().zip([start, function.start]).zip(sizes) {
        let accesses = accesses
            .iter()
            .filter(|(address, _)| is_in(memory, *address));
        let mut found: Vec<_> = accesses
            .map(|(address, size)| (address - memory, *size))
            .collect();
        found.sort_unstable();
        let expected = (0..bytes / size).map(|index| (start + index * size, size as u16));
        assert_eq!(found, expected.collect::<Vec<_>>(), "{}", function.name);
    }
}
