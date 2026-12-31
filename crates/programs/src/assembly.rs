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
            && let Some(name) = name.strip_suffix(",@function")
        {
            declared = Some(name);
        } else if declared.is_some_and(|name| line.strip_suffix(':') == Some(name)) {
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

#[test]
fn finds_functions_but_no_data() {
    let text = "\t.file\t\"a.c\"\n\t.type\tmain,@function\nmain:\n\tcall f\n.LBB0_1:\n\tret\n\
                .Lfunc_end0:\n\t.size\tmain, .Lfunc_end0-main\n\n\t.type\tf,@function\nf:\n\tret\n\
                .Lfunc_end1:\n\t.type\tdata,@object\ndata:\n\t.long\tf\n";
    let main = vec!["main:", "\tcall f", ".LBB0_1:", "\tret"];
    let expected = [("main", main), ("f", vec!["f:", "\tret"])];
    assert_eq!(functions(text), expected);
}
