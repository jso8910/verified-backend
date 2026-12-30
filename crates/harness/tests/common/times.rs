//! Finds what no agent may see: how long something took, a time limit, and which way the
//! solver used.

/// The first such place in a text for an agent.
pub fn time_in(text: &str) -> Option<&str> {
    let words = [
        "milliseconds",
        "seconds",
        "whole numbers",
        "whole_numbers",
        "with bits",
    ];
    let word = words.iter().find_map(|word| {
        // It can also begin a sentence. The places stay the same.
        let start = text.to_ascii_lowercase().find(word)?;
        Some(&text[start..start + word.len()])
    });
    word.or_else(|| number_with_unit(text))
}

/// Such as `60s`, `1.5 ms` or `2 minutes`, but not `r5 s` or `4 sp`.
fn number_with_unit(text: &str) -> Option<&str> {
    let units = [
        "ns", "us", "µs", "ms", "s", "sec", "second", "min", "minute", "minutes", "h", "hour",
        "hours",
    ];
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut before = ' ';
    for (start, c) in text.char_indices() {
        let is_start = c.is_ascii_digit() && !is_word(before) && before != '.';
        before = c;
        if !is_start {
            continue;
        }
        let rest = &text[start..];
        let unit = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
        let unit = unit.strip_prefix(' ').unwrap_or(unit);
        let length = unit.find(|c| !is_word(c)).unwrap_or(unit.len());
        if units.contains(&&unit[..length]) {
            return Some(&rest[..rest.len() - unit.len() + length]);
        }
    }
    None
}

#[test]
fn finds_times() {
    for (text, time) in [
        ("the time limit of 60s was reached", "60s"),
        ("the time limit of 0ns was reached", "0ns"),
        ("it ran out after 0.02 seconds. The", "seconds"),
        ("(1.5 ms)", "1.5 ms"),
        ("proved in 2 minutes", "2 minutes"),
        ("proved with bits", "with bits"),
        (
            "Z3 gave up. Whole numbers do not know `And`",
            "Whole numbers",
        ),
        (r#"{"milliseconds":7}"#, "milliseconds"),
    ] {
        assert_eq!(time_in(text), Some(time), "{text}");
    }
    for text in [
        "a proof can take minutes",
        "no answer in time",
        "the lower 16 bits",
        "$a = 0x5, add r5 s, 4 sp, imm=1 \"s\"",
    ] {
        assert_eq!(time_in(text), None, "{text}");
    }
}
