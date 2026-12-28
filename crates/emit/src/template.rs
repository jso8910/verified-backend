//! Fixed files with marks such as `@ID@` where the target's values go.
use crate::Files;

/// A file in `templates`, which has the same path in the generated target.
pub struct Template {
    pub path: &'static str,
    pub text: &'static str,
}

/// `template!("MCTargetDesc/Forms.h")`, or `template!(dummy "TargetMachine.cpp")` for
/// a file that is the same as in the test target of `llvm/fixed.patch`.
macro_rules! template {
    ($path:literal) => {
        template!("../templates/", $path)
    };
    (dummy $path:literal) => {
        template!("../../../llvm/test/dummy/", $path)
    };
    ($directory:literal, $path:literal) => {
        $crate::template::Template {
            path: $path,
            text: include_str!(concat!($directory, $path)),
        }
    };
}
pub(crate) use template;

impl Template {
    /// Adds the file, with every mark replaced. A mark is `@`, upper-case
    /// letters, digits or `_`, then `@`.
    ///
    /// Panics if the template and `values` do not have the same marks, since
    /// that is a mistake in this crate.
    pub fn fill(&self, files: &mut Files, values: &[(&str, &str)]) {
        let mut contents = String::new();
        let mut used = vec![false; values.len()];
        let mut parts = self.text.split('@');
        contents += parts.next().expect("split gives at least one part");
        let mut after_mark = false;
        for part in parts {
            // The text after a mark's second `@` cannot start another one.
            if std::mem::take(&mut after_mark) {
                contents += part;
                continue;
            }
            let is_mark = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
            if part.is_empty() || !part.chars().all(is_mark) {
                contents.push('@');
                contents += part;
                continue;
            }
            let index = values.iter().position(|(mark, _)| *mark == part);
            let index = index.unwrap_or_else(|| panic!("{}: no value for @{part}@", self.path));
            contents += values[index].1;
            used[index] = true;
            after_mark = true;
        }
        if let Some(unused) = used.iter().position(|used| !used) {
            panic!("{}: no mark @{}@", self.path, values[unused].0);
        }
        let old = files.insert(self.path.into(), contents);
        assert!(old.is_none(), "{} is generated twice", self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(text: &'static str, values: &[(&str, &str)]) -> String {
        let mut files = Files::new();
        Template { path: "file", text }.fill(&mut files, values);
        files.remove("file").unwrap()
    }

    #[test]
    fn marks_are_replaced() {
        let values = [("ID", "VBToy"), ("N", "3@")];
        assert_eq!(fill("a @ID@@N@ @ID@", &values), "a VBToy3@ VBToy");
        assert_eq!(fill("@ x@y.z @ID@ @", &values[..1]), "@ x@y.z VBToy @");
    }

    #[test]
    #[should_panic(expected = "no value for @OTHER@")]
    fn unknown_marks_are_mistakes() {
        fill("@OTHER@", &[]);
    }

    #[test]
    #[should_panic(expected = "no mark @ID@")]
    fn unused_values_are_mistakes() {
        fill("text", &[("ID", "")]);
    }
}
