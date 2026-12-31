//! The texts for LLMs of the optimization harness. They are in `prompts/optimization/`, each
//! below a heading.
use std::fmt::Display;

const TOOLS: &str = include_str!("../../../prompts/optimization/tools.md");
const ANSWERS: &str = include_str!("../../../prompts/optimization/answers.md");

/// The description of a tool or of an argument.
pub fn tool(name: &str) -> &'static str {
    below(TOOLS, name)
}

pub fn answer(name: &str) -> &'static str {
    below(ANSWERS, name)
}

/// The same with a value for each name in braces. Nothing is replaced inside of a value,
/// because an agent can have written it.
pub fn fill(name: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut parts = answer(name).split('{');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (key, rest) = part.split_once('}').expect("each brace has its other one");
        let value = values.iter().find(|(name, _)| *name == key);
        let (_, value) = value.unwrap_or_else(|| panic!("`{name}` needs `{key}`"));
        text += &format!("{value}{rest}");
    }
    text
}

fn below(file: &'static str, name: &str) -> &'static str {
    let mut sections = file.split("\n### ").skip(1);
    let found = sections.find_map(|section| section.strip_prefix(name)?.strip_prefix("\n\n"));
    found
        .unwrap_or_else(|| panic!("no text is named `{name}`"))
        .trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_not_read_as_a_name() {
        let values: [(&str, &dyn Display); 3] =
            [("name", &"{text}"), ("number", &7), ("text", &"{name}")];
        let text = fill("outdated", &values);
        assert!(text.contains("`{text}`"), "{text}");
        assert!(text.ends_with("now:\n{name}"), "{text}");
    }
}
