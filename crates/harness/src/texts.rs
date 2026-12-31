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

/// The same with a value for each name.
pub fn fill(name: &str, values: &[(&str, &dyn Display)]) -> String {
    fill_in(answer(name), values).unwrap_or_else(|error| panic!("`{name}`: {error}"))
}

fn below(file: &'static str, name: &str) -> &'static str {
    section(file, name).unwrap_or_else(|error| panic!("{error}"))
}

/// The text below a heading of the third level.
pub fn section<'t>(text: &'t str, heading: &str) -> Result<&'t str, String> {
    let section = text.split_once(&format!("\n### {heading}\n"));
    let section = section.and_then(|(_, rest)| rest.split("\n### ").next());
    let section = section.ok_or_else(|| format!("there is no heading {heading}"))?;
    Ok(section.trim())
}

/// Replaces each `{{name}}`. What is put in stays as it is, even if it looks the same, because
/// an agent can have written it.
pub fn fill_in<V: Display + ?Sized>(
    template: &str,
    values: &[(&str, &V)],
) -> Result<String, String> {
    let mut parts = template.split("{{");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (name, rest) = part.split_once("}}").ok_or("a `{{` has no end")?;
        let value = values.iter().find(|(known, _)| *known == name);
        let (_, value) = value.ok_or_else(|| format!("nothing is known about {{{{{name}}}}}"))?;
        text += &format!("{value}{rest}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_not_read_as_a_name() {
        let values: [(&str, &dyn Display); 3] =
            [("name", &"{{text}}"), ("number", &7), ("text", &"{{name}}")];
        let text = fill("outdated", &values);
        assert!(text.contains("`{{text}}`"), "{text}");
        assert!(text.ends_with("now:\n{{name}}"), "{text}");
    }

    #[test]
    fn puts_data_in_only_once() {
        let values = [("a", "{{b}}"), ("b", "x")];
        assert_eq!(fill_in("1 {{a}} 2 {{b}}", &values).unwrap(), "1 {{b}} 2 x");
        assert!(fill_in("{{c}}", &values).is_err());
        assert!(fill_in("{{a", &values).is_err());
    }
}
