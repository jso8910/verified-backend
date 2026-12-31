//! Finds names that a text may not have, however somebody writes them. Everything that
//! withholds or refuses a text because of a name compares it here.

/// A text without capitals and without the characters between its words. So it does not
/// matter whether somebody writes `crc32`, `CRC-32`, `crc 32` or `crc_32`.
pub struct Text {
    /// As it is written, and as if JSON or Rust had quoted it: in `"in\ncrc32"`, the `n` can
    /// belong to a line break or, as in a path of Windows, to a word.
    forms: [Words; 2],
}

/// The words without anything between them.
struct Words {
    joined: String,
    /// Where each word starts in it, and its end.
    starts: Vec<usize>,
}

impl Text {
    pub fn new(text: &str) -> Self {
        Self {
            forms: [Words::new(text), Words::new(&unescaped(text))],
        }
    }

    /// Whether the name is anywhere, also inside a longer word.
    pub fn has(&self, name: &str) -> bool {
        let name = Words::new(name).joined;
        self.forms.iter().any(|form| form.joined.contains(&name))
    }

    /// Whether one or more whole words together are the name. For names that are common
    /// parts of other words, as in "covered".
    pub fn has_words(&self, name: &str) -> bool {
        let name = Words::new(name).joined;
        self.forms.iter().any(|Words { joined, starts }| {
            starts.iter().any(|start| {
                let is_here = joined[*start..].starts_with(&name);
                is_here && starts.binary_search(&(start + name.len())).is_ok()
            })
        })
    }
}

impl Words {
    fn new(text: &str) -> Self {
        let text = text.to_lowercase();
        let mut joined = String::new();
        let mut starts = vec![];
        let words = text.split(|c: char| !c.is_alphanumeric());
        for word in words.filter(|word| !word.is_empty()) {
            starts.push(joined.len());
            joined += word;
        }
        starts.push(joined.len());
        Self { joined, starts }
    }
}

/// Each escaped character as itself, also if it was escaped several times. Line breaks and
/// everything else that only separates words become a space.
fn unescaped(text: &str) -> String {
    let code = |digits: &str| {
        u32::from_str_radix(digits, 16)
            .ok()
            .and_then(char::from_u32)
    };
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        result += before;
        rest = after.trim_start_matches('\\');
        // The character, and how long its escape is.
        let escaped = match rest.chars().next() {
            Some('x') => rest.get(1..3).and_then(code).map(|c| (c, 3)),
            Some('u') if rest[1..].starts_with('{') => rest
                .find('}')
                .and_then(|end| Some((code(&rest[2..end])?, end + 1))),
            Some('u') => rest.get(1..5).and_then(code).map(|c| (c, 5)),
            Some('n' | 'r' | 't' | 'b' | 'f' | 'v' | '0') => Some((' ', 1)),
            _ => None,
        };
        let (character, length) = escaped.unwrap_or((' ', 0));
        result.push(character);
        rest = &rest[length..];
    }
    result + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All of these names are invented.
    #[test]
    fn finds_a_name_in_every_spelling() {
        for text in [
            "zeta90",
            "ZETA90",
            "Zeta-90",
            "zeta 90",
            "zeta_90.c",
            "Ze-ta 90",
            "zeta\n90",
            "zeta\u{200b}90",
            "in `zeta90`, slow",
            // As JSON and Rust show a line break, once and twice.
            r"slow in\nzeta90",
            r"slow in\\nZeta-90\\n",
            r"slow in\tzeta\n90",
            r"\u007aeta90",
            r"\u{7a}eta90",
            r"\x7aeta90",
            r"C:\zeta90",
        ] {
            let found = Text::new(text);
            for name in ["zeta90", "Zeta-90", "ZETA_90"] {
                assert!(found.has_words(name) && found.has(name), "{name}: {text}");
            }
        }
        // A folder is no line break.
        assert!(Text::new(r"C:\nova7").has_words("nova7"));
        for text in [
            "zeta901", "azeta90", "zeta 901", "zeta", "90 zeta", "", r"\", r"\u", r"\u{", r"\xé",
            r"\u{}",
        ] {
            assert!(!Text::new(text).has_words("zeta90"), "{text}");
        }
        for text in ["zeta901", "a zeta 901", "azeta90"] {
            assert!(Text::new(text).has("zeta90"), "{text}");
        }
    }
}
