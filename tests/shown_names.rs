//! Reads the names of an operand as `find_instructions` shows them. The crates `model` and
//! `rules` use it. It follows only the explanation in `model::meaning::NOTATION`, and shares no
//! code with what writes the text.

/// Each name as in a rule, so with its quotation marks if it has some, and its number.
pub fn shown_names(text: &str) -> Vec<(String, i64)> {
    let (_, names) = text.split_once(": one of ").unwrap();
    let names = names.strip_suffix(')').unwrap().split("), ");
    let all = names.flat_map(|shown| {
        let (name, number) = shown.rsplit_once(" (").unwrap();
        let (name, range) = name.split_once(" for N = ").unwrap_or((name, ""));
        let name = name.to_owned();
        if range.is_empty() {
            return vec![(name, number.parse().unwrap())];
        }
        let (first, last) = range.split_once("..").unwrap();
        let (product, more) = match (number.split_once(" + "), number.split_once(" - ")) {
            (Some((product, more)), _) => (product, more.parse().unwrap()),
            (_, Some((product, less))) => (product, -less.parse::<i64>().unwrap()),
            _ => (number, 0),
        };
        let step: i64 = match product {
            "N" => 1,
            _ => product.strip_suffix("*N").unwrap().parse().unwrap(),
        };
        let range = first.parse::<i64>().unwrap()..=last.parse().unwrap();
        let one = |n: i64| (name.replace('N', &n.to_string()), step * n + more);
        range.map(one).collect()
    });
    all.collect()
}
