//! What an agent is told. The instructions are files in `prompts/`, and the rest is data.
use std::fmt::{self, Write};

use harness::{
    CheckedRules, Run, fill_in as fill, section,
    tools::{Description, descriptions},
};
use model::TargetModel;
use rules::{
    frame_values::MAX_FRAME_VALUES,
    steps::BUILT_IN,
    work_list::{Entry, WorkList},
};

use crate::facts::facts;

/// A text that both harnesses use. The path works in every module.
macro_rules! shared {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../prompts/shared/",
            $name,
            ".md"
        ))
        .trim_end()
    };
}

// Below the macro, because it uses it.
pub mod optimization;

/// The examples in the instructions are rules for this ISA. A run uses only its own
/// rules, so its agents must not see them.
pub const EXAMPLES: &str = "toyflags";

const RULES: &str = include_str!("../../../docs/rules.md");

/// For the agents of both harnesses.
const PROOFS: &str = include_str!("../../../prompts/proofs.md");

/// In `docs/rules.md`, for an operation that no agent needs.
const NEVER: &str = "LLVM never makes this operation.";

/// Everything that an agent gets before its first call. `Display` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The same for every agent and every ISA.
    pub system: String,
    pub first_message: String,
    /// The names, descriptions and arguments of the tools, as the server sends them.
    pub tools: String,
}

impl fmt::Display for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self {
            system,
            first_message,
            tools,
        } = self;
        write!(
            f,
            "===== System prompt =====\n\n{system}\n\
             ===== Tools =====\n\n{tools}\n\
             ===== First message =====\n\n{first_message}"
        )
    }
}

/// What an agent for these entries gets. `note` is the short note of the agent that
/// worked on them before, if there is one, and `before` are the agents whose checked rules it
/// gets.
pub fn prompt(
    run: &Run,
    entries: &[String],
    note: Option<&str>,
    before: &[String],
) -> Result<Prompt, String> {
    let list = run.work_list()?;
    let checked = run.checked_rules(before)?;
    prompt_for(run.model(), &list, entries, note, &checked)
}

/// The same without a run.
pub fn prompt_for(
    model: &TargetModel,
    list: &WorkList,
    entries: &[String],
    note: Option<&str>,
    checked: &CheckedRules,
) -> Result<Prompt, String> {
    refuse_examples(&list.isa)?;
    let own = entries.iter().map(|name| {
        let entry = list.entries.iter().find(|entry| entry.name == *name);
        entry.ok_or_else(|| format!("the work list has no entry named {name}"))
    });
    let own: Vec<&Entry> = own.collect::<Result<_, _>>()?;
    let json = |error: serde_json::Error| error.to_string();
    let own = serde_json::to_string_pretty(&own).map_err(json)?;
    let note = note.map(|note| {
        // In JSON, the note cannot end the block that it is in.
        let note = serde_json::to_string(note).map_err(json)?;
        let handover = include_str!("../../../prompts/selection/handover.md");
        fill(handover, &[("note", &note)])
    });
    let checked = checked_rules(checked)?;
    let start = include_str!("../../../prompts/selection/start.md");
    Ok(Prompt {
        system: system()?,
        first_message: fill(
            start,
            &[
                ("isa", &isa(model, &list.isa)?),
                ("entries", &own),
                ("note", &note.transpose()?.unwrap_or_default()),
                ("checked rules", &checked),
            ],
        )?,
        tools: tools(&descriptions())?,
    })
}

/// Nothing if there are none.
fn checked_rules(checked: &CheckedRules) -> Result<String, String> {
    if *checked == CheckedRules::default() {
        return Ok(String::new());
    }
    let left_out = match checked.left_out {
        0 => String::new(),
        count => fill(
            include_str!("../../../prompts/selection/checked-rules-left-out.txt"),
            &[("count", &count.to_string())],
        )?,
    };
    fill(
        include_str!("../../../prompts/selection/checked-rules.md"),
        &[("rules", &checked.shown()), ("left out", &left_out)],
    )
}

fn refuse_examples(isa: &str) -> Result<(), String> {
    if isa == EXAMPLES {
        return Err(format!(
            "the examples in prompts/shared/rule-format.md are rules for {EXAMPLES}, so its own \
             agents must not see them"
        ));
    }
    Ok(())
}

/// The beginning of a first message.
fn isa(model: &TargetModel, name: &str) -> Result<String, String> {
    let values = [("isa", name), ("facts", &facts(model)?)];
    fill(shared!("isa"), &values)
}

fn system() -> Result<String, String> {
    let own = include_str!("../../../prompts/selection/rule-format.md");
    let too_many_values = format!(" {}", section(own, "too many values")?);
    let format = rule_format(section(own, "which frame rules")?, &too_many_values)?;
    fill(
        include_str!("../../../prompts/selection/agent.md"),
        &[
            ("introduction", shared!("introduction")),
            ("prover", shared!("prover")),
            ("limit in dollars", shared!("limit-in-dollars")),
            ("reports", shared!("reports")),
            ("missing", shared!("missing")),
            ("data", shared!("data")),
            ("rule format", &format),
            (
                "proofs",
                &proofs(include_str!("../../../prompts/selection/proofs.md"))?,
            ),
        ],
    )
}

/// The rule format and the examples, with parts of `docs/rules.md`, so that agents and
/// people read the same.
fn rule_format(which_frame_rules: &str, too_many_values: &str) -> Result<String, String> {
    fill(
        shared!("rule-format"),
        &[
            ("patterns", section(RULES, "Patterns")?),
            ("operations", &operations()?),
            ("frame values", &MAX_FRAME_VALUES.to_string()),
            ("which frame rules", which_frame_rules),
            ("too many values", too_many_values),
            ("instructions", section(RULES, "Instructions")?),
        ],
    )
}

/// How to give the prover steps, with its own facts. `own` has the sections that differ between
/// the harnesses.
fn proofs(own: &str) -> Result<String, String> {
    let facts = BUILT_IN.map(|fact| format!("{}\n\n```\n{}\n```", fact.purpose, fact.block()));
    let text = fill(
        PROOFS,
        &[
            ("built-in facts", &*facts.join("\n\n")),
            ("the tool", section(own, "steps, the tool")?),
            ("the answer", section(own, "steps, the answer")?),
            ("the facts", section(own, "steps, the facts")?),
            ("giving up", section(own, "steps, giving up")?),
        ],
    )?;
    Ok(text.trim_end().into())
}

/// Only the table of the operations, without LLVM's names for them and without those that
/// LLVM never makes. The text around it is about LLVM.
fn operations() -> Result<String, String> {
    let section = section(RULES, "Operations")?;
    let table = section.split("\n\n").find(|part| part.starts_with('|'));
    let table = table.ok_or("docs/rules.md has no table of operations")?;
    let rows = table.lines().filter(|row| !row.contains(NEVER));
    let rows = rows.map(|row| match row.split('|').collect::<Vec<_>>()[..] {
        ["", operation, _, result, undefined, ""] => {
            Ok(format!("|{operation}|{result}|{undefined}|"))
        }
        _ => Err(format!(
            "docs/rules.md: this row has not four columns: {row}"
        )),
    });
    Ok(rows.collect::<Result<Vec<_>, _>>()?.join("\n"))
}

fn tools(descriptions: &[Description]) -> Result<String, String> {
    let mut text = String::new();
    for tool in descriptions {
        let arguments = serde_json::to_string_pretty(&tool.arguments);
        let arguments = arguments.map_err(|error| error.to_string())?;
        let _ = writeln!(
            text,
            "{}\n\n{}\n\n{arguments}\n",
            tool.name, tool.description
        );
    }
    Ok(text)
}

/// Asks an agent for a short note, before another one takes its place.
pub fn ask_for_note() -> &'static str {
    include_str!("../../../prompts/selection/note.md")
}

/// Tells an agent whose process stopped to go on.
pub fn go_on() -> &'static str {
    include_str!("../../../prompts/selection/go-on.md")
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use model::TargetModel;
    use prover::{Answer, StepSettings, decide_in_steps};
    use rules::{RuleSet, steps::proofs as read_steps};

    use super::*;

    #[test]
    fn the_instructions_are_complete() {
        let system = system().unwrap();
        for part in [
            "| `$a` |",
            "| `(value #c)`, `(value @s)` | The number",
            "`$c` must be a comparison, such as",
            "| `(branch $c @l)` |",
            "| `pool(c)`",
            "#(c + 1)",
            "zext(n, 16)",
            // The number comes from the tool, so it is the compiler's.
            "at most 3 new values at once",
            "only 3 places",
        ] {
            assert!(system.contains(part), "{part}");
        }
        assert!(!system.contains("{{"));
        // Only people need LLVM's names.
        let names = ["G_", "In gMIR", NEVER, "(abds", "(abdu", "(clmul"];
        for name in names {
            assert!(RULES.contains(name), "{name}");
            assert!(!system.contains(name), "{name}");
        }
        let rows = |text: &str| text.lines().filter(|line| line.starts_with("| `(")).count();
        let all = rows(section(RULES, "Operations").unwrap());
        assert_eq!(rows(&operations().unwrap()), all - 3);
        for tool in descriptions() {
            assert!(
                system.contains(&format!("`{}`", tool.name)),
                "{}",
                tool.name
            );
        }
        assert!(tools(&descriptions()).unwrap().contains("giving_up"));
    }

    /// An agent learns the format from them, so they must be right.
    pub fn prove_examples(text: &str, number: usize) {
        let mut all = toy_isas::all().into_iter();
        let (machine, abi) = all.find(|(m, _)| m.name == EXAMPLES).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        // Without the end of the line, the last block would seem to go on.
        let text = format!("{text}\n");
        let blocks: Vec<_> = text.split("\n```\n").skip(1).step_by(2).collect();
        assert_eq!(blocks.len(), number);
        for block in blocks {
            for rule in RuleSet::parse(&model, block).unwrap().rules {
                let answer = prover::prove(&model, &rule, Duration::from_secs(60));
                assert_eq!(answer, Ok(Answer::Proved), "{}", rule.name);
            }
        }
    }

    #[test]
    fn the_examples_are_proved() {
        prove_examples(shared!("rule-format"), 7);
    }

    /// The values that the tips give for operations that are undefined in a rule.
    #[test]
    fn undefined_operations_have_these_values_in_steps() {
        let mut all = toy_isas::all().into_iter();
        let (machine, abi) = all.find(|(m, _)| m.name == EXAMPLES).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let rule = "rewrite r\n  (add $a $b)\n  (add $b $a)";
        let rule = RuleSet::parse(&model, rule).unwrap().rules.remove(0);
        let prove = |fact: &str| {
            let steps =
                format!("proof r\n  fact value $x $y\n{fact}\n    with bits\n  use value $a $b");
            let steps = read_steps(&model, &steps).unwrap().remove(0);
            let limit = Duration::from_secs(60);
            let (decision, _) =
                decide_in_steps(&model, &rule, &steps, StepSettings::default(), limit).unwrap();
            decision.answer
        };
        let far = "    if (geu $y 32)\n    ";
        for right in [
            "    (and (eq (divu $x 0) -1) (eq (divs $x 0) -1))".into(),
            "    (and (eq (remu $x 0) $x) (eq (rems $x 0) $x))".into(),
            "    (eq (divs 0x80000000 -1) 0x80000000)".into(),
            "    (eq (rems 0x80000000 -1) 0)".into(),
            format!("{far}(and (eq (shl $x $y) 0) (eq (shru $x $y) 0))"),
            format!("{far}(eq (shrs $x $y) (shrs $x 31))"),
        ] {
            assert_eq!(prove(&right), Answer::Proved, "{right}");
        }
        let wrong = "    (eq (shl $x $y) (shl $x (and $y 31)))";
        assert_ne!(prove(wrong), Answer::Proved);
    }

    /// Each block of the tips has one rule and its steps, and together they show every step.
    #[test]
    fn the_examples_of_steps_are_proved() {
        let mut all = toy_isas::all().into_iter();
        let (machine, abi) = all.find(|(m, _)| m.name == EXAMPLES).unwrap();
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let blocks: Vec<_> = PROOFS.split("\n```\n").skip(1).step_by(2).collect();
        assert_eq!(blocks.len(), 4);
        for block in &blocks {
            let (rule, proof) = block.split_once("\n\n").unwrap();
            let rules = RuleSet::parse(&model, rule).unwrap().rules;
            let steps = read_steps(&model, proof).unwrap();
            let ([rule], [steps]) = (&rules[..], &steps[..]) else {
                panic!("one rule and its steps: {block}");
            };
            let limit = Duration::from_secs(60);
            let (decision, _) =
                decide_in_steps(&model, rule, steps, StepSettings::default(), limit).unwrap();
            assert_eq!(decision.answer, Answer::Proved, "{}", rule.name);
        }
        for word in [
            "fact",
            "if",
            "use",
            "unknown",
            "then",
            "case",
            "case else",
            "with",
        ] {
            assert!(
                blocks
                    .iter()
                    .any(|block| block.contains(&format!("  {word}"))),
                "{word}"
            );
        }
        for method in rules::steps::Method::WORDS {
            assert!(PROOFS.contains(&format!("`with {}`", method.1)));
        }
        for fact in BUILT_IN {
            assert!(
                system()
                    .unwrap()
                    .contains(&format!("fact {} $x $y", fact.name))
            );
        }
    }
}
