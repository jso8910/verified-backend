use std::{collections::HashMap, fmt::Write};

/// C++ arrays that a table points to. Equal ones are written once.
#[derive(Default)]
pub struct Arrays {
    /// To write before the table.
    pub definitions: String,
    names: HashMap<String, String>,
}

impl Arrays {
    /// An expression for the array of `elements`.
    pub fn add(
        &mut self,
        element_type: &str,
        elements: impl IntoIterator<Item = String>,
    ) -> String {
        let elements: Vec<_> = elements.into_iter().collect();
        if elements.is_empty() {
            return "{}".into();
        }
        let contents = format!("{element_type} {{{}}}", elements.join(", "));
        let next = format!("Array{}", self.names.len());
        let name = self.names.entry(contents).or_insert_with(|| {
            let elements = elements.join(", ");
            writeln!(
                self.definitions,
                "constexpr {element_type} {next}[] = {{{elements}}};"
            )
            .expect("writing to a string");
            next
        });
        name.clone()
    }
}
