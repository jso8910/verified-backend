//! Finds the functions in the assembly that Clang writes for an ELF target.

/// The functions that have code in the assembly, in their order, each with its lines from
/// the label to the end.
pub fn functions(assembly: &str) -> Vec<(&str, Vec<&str>)> {
    let mut functions: Vec<(&str, Vec<&str>)> = vec![];
    // Whether the next line belongs to the last function.
    let mut is_open = false;
    let mut declared = None;
    for line in assembly.lines() {
        let words = line.trim_start();
        if let Some(name) = words.strip_prefix(".type").map(str::trim_start)
            // LLVM writes `%` where comments start with `@`.
            && let Some(name) =
                (name.strip_suffix(",@function")).or_else(|| name.strip_suffix(",%function"))
        {
            declared = Some(name);
        } else if declared.is_some_and(|name| is_label(line, name)) {
            functions.push((declared.take().unwrap_or_default(), vec![line]));
            is_open = true;
        } else if line.starts_with(".Lfunc_end") {
            is_open = false;
        } else if is_open && let Some((_, lines)) = functions.last_mut() {
            lines.push(line);
        }
    }
    functions
}

/// LLVM writes a comment after the label of a function.
fn is_label(line: &str, name: &str) -> bool {
    let rest = line
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(':'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

#[test]
fn finds_functions_but_no_data() {
    // As LLVM writes it, for two characters that start a comment.
    for (comment, mark) in [("#", "@"), ("@", "%")] {
        let text = format!(
            "\t.file\t\"a.c\"\n\t.type\tmain,{mark}function\nmain:      {comment} @main\n\
             {comment} %bb.0:\n\tcall f\n.LBB0_1:\n\tret\n.Lfunc_end0:\n\
             \t.size\tmain, .Lfunc_end0-main\n\n\t.type\tf,{mark}function\nf:\n\tret\n\
             .Lfunc_end1:\n\t.type\tdata,{mark}object      {comment} @data\ndata:\n\t.long\tf\n"
        );
        let label = format!("main:      {comment} @main");
        let block = format!("{comment} %bb.0:");
        let main = vec![&*label, &block, "\tcall f", ".LBB0_1:", "\tret"];
        assert_eq!(
            functions(&text),
            [("main", main), ("f", vec!["f:", "\tret"])]
        );
    }
}
