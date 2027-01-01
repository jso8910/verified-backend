//! Facts about a whole ISA for the first message. The sentences are in
//! `prompts/selection/facts.md`, and everything in them comes from the specification and
//! the ABI.
use harness::{fill_in as fill, section};
use isa_abi::registers::{RegisterRole, ReturnAddress};
use isa_spec::{isa_specification::ArchitecturalRegister, machine::Endianness};
use model::TargetModel;

const SENTENCES: &str = include_str!("../../../prompts/selection/facts.md");

/// A list in Markdown.
pub fn facts(model: &TargetModel) -> Result<String, String> {
    let (machine, registers) = (model.machine, &model.abi.registers);
    let name = |register: ArchitecturalRegister| {
        let role = registers.get(register);
        role.map(|role| &*role.name)
            .ok_or("a register has no name in the ABI")
    };
    let mut lines = vec![];
    let mut say = |sentence: &str, values: &[(&str, &str)]| {
        let sentence = section(SENTENCES, sentence)?;
        lines.push(fill(sentence, values)?);
        Ok::<_, String>(())
    };

    let (flags, others): (Vec<_>, Vec<_>) =
        registers.roles.iter().partition(|r| r.register.width == 1);
    say("registers", &[("registers", &listed(&others))])?;
    if !flags.is_empty() {
        say("flags", &[("flags", &listed(&flags))])?;
    }
    match (registers.zero(), others.first()) {
        (Some(zero), _) => say("zero", &[("register", name(zero)?)])?,
        // Whoever expects such a register expects the first one.
        (None, Some(first)) => say("no zero", &[("register", &first.name)])?,
        (None, None) => return Err("the ABI has no registers".into()),
    }
    for (register, value) in &registers.constants {
        if Some(*register) != registers.zero() {
            let value = value.cast_signed().to_string();
            say(
                "constant",
                &[("register", name(*register)?), ("value", &value)],
            )?;
        }
    }
    let order = match machine.data_endianness {
        Endianness::Big => "big-endian",
        Endianness::Little => "little-endian",
    };
    say(order, &[])?;
    let is_aligned = machine.strict_alignment;
    say(if is_aligned { "aligned" } else { "unaligned" }, &[])?;
    let stack_pointer = name(registers.stack_pointer)?;
    say("stack pointer", &[("register", stack_pointer)])?;
    let frame_pointer = name(registers.frame_pointer)?;
    say("frame pointer", &[("register", frame_pointer)])?;
    match registers.return_address {
        ReturnAddress::Register(register) => {
            say(
                "return address in a register",
                &[("register", name(register)?)],
            )?;
        }
        ReturnAddress::Stack { offset } => {
            let values = [("register", stack_pointer), ("offset", &offset.to_string())];
            say("return address on the stack", &values)?;
        }
    }
    Ok(lines.join("\n"))
}

/// The names of registers, with the other names of each. Registers whose names count up
/// together become one range, such as `r4..r8` (`v1..v5`).
fn listed(roles: &[&RegisterRole]) -> String {
    let names = |role: &RegisterRole| -> Vec<String> {
        let aliases = role.aliases.iter().cloned();
        [role.name.clone()].into_iter().chain(aliases).collect()
    };
    let follows = |a: &&RegisterRole, b: &&RegisterRole| {
        let (a, b) = (names(a), names(b));
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| next(a).as_ref() == Some(b))
    };
    let ranges = roles.chunk_by(follows).map(|range| {
        let (first, last) = (names(range[0]), names(range[range.len() - 1]));
        let shown = first.iter().zip(&last).map(|(first, last)| {
            if first == last {
                format!("`{first}`")
            } else {
                format!("`{first}..{last}`")
            }
        });
        let shown: Vec<_> = shown.collect();
        match &shown[1..] {
            [] => shown[0].clone(),
            others => format!("{} ({})", shown[0], others.join(", ")),
        }
    });
    ranges.collect::<Vec<_>>().join(", ")
}

/// `r10` after `r9`.
fn next(name: &str) -> Option<String> {
    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number: u32 = name[prefix.len()..].parse().ok()?;
    Some(format!("{prefix}{}", number + 1))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use isa_abi::Abi;
    use isa_spec::machine::Machine;

    use super::*;

    fn targets() -> Vec<(Machine, Abi)> {
        let mut targets = vec![
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
            (isa_lanai::machine(), isa_lanai::abi::abi()),
            (isa_or1k::machine(), isa_or1k::abi::abi()),
            (isa_riscv::machine(), isa_riscv::abi::ilp32()),
        ];
        targets.extend(toy_isas::all());
        targets
    }

    fn facts_of(machine: &Machine, abi: &Abi) -> String {
        facts(&TargetModel::derive(machine, abi).unwrap()).unwrap()
    }

    /// Written by hand, from the ABI of each ISA.
    #[test]
    fn the_facts_are_right_for_every_isa() {
        let little = "little-endian. The lowest byte of a number is at the lowest address.";
        let big = "big-endian. The highest byte of a number is at the lowest address.";
        let expected = [
            ("arm7tdmi", None, little, "sp", "r11", Ok("lr")),
            ("lanai", Some("r0"), big, "sp", "fp", Err("`sp` plus 0")),
            ("or1k", None, big, "r1", "r2", Ok("r9")),
            ("rv32im", Some("zero"), little, "sp", "s0", Ok("ra")),
            ("toymin", None, little, "r14", "r13", Ok("r15")),
            ("toyflags", None, big, "r14", "r13", Ok("r15")),
            ("toyshort", None, little, "sp", "r7", Ok("lr")),
            ("toymixed", Some("r0"), little, "r2", "r8", Ok("r1")),
        ];
        let targets = targets();
        assert_eq!(targets.len(), expected.len());
        for ((machine, abi), (isa, zero, order, stack, frame, address)) in
            targets.iter().zip(expected)
        {
            assert_eq!(machine.name, isa);
            let facts = facts_of(machine, abi);
            let zero = match zero {
                Some(register) => format!("`{register}` always reads 0,"),
                None => "- **No register always reads 0,** not even `r0`.".into(),
            };
            let address = match address {
                Ok(register) => format!("**Return address:** in `{register}` when"),
                Err(place) => format!(
                    "on the stack and not in a register. When a function begins, it is in memory at {place}."
                ),
            };
            for part in [
                zero,
                format!("**Byte order:** {order}"),
                "so this ISA has `strict_alignment`".into(),
                format!("**Stack pointer:** `{stack}`."),
                format!("**Frame pointer:** `{frame}`,"),
                address,
            ] {
                assert_eq!(facts.matches(&part).count(), 1, "{isa}: {part}\n{facts}");
            }
            assert_eq!(
                facts.matches("always reads -1").count(),
                usize::from(isa == "lanai")
            );
            assert_eq!(facts.contains("Always 0"), !facts.contains("No register"));
            assert!(!facts.contains("{{"));
        }
    }

    /// Checked with sections 3.2.1, 3.2.2, 4.4, 17.2.1 and 17.2.2 of the manual.
    #[test]
    fn all_facts_about_openrisc() {
        let facts = facts_of(&isa_or1k::machine(), &isa_or1k::abi::abi());
        let lines: Vec<_> = facts.lines().collect();
        assert_eq!(lines.len(), 8);
        assert!(lines[0].starts_with(
            "- **Registers:** `r0`, `r1` (`sp`), `r2` (`fp`), `r3..r8`, `r9` (`lr`), `r10`, \
             `r11` (`rv`), `r12` (`rvh`), `r13..r31`. Another name"
        ));
        assert_eq!(lines[1], "- **Flags:** `sr_f`, `sr_cy`, `sr_ov`.");
    }

    #[test]
    fn every_register_is_listed_once() {
        for (machine, abi) in targets() {
            let roles: Vec<_> = abi.registers.roles.iter().collect();
            let text = listed(&roles);
            let mut names = vec![];
            for range in text.split('`').skip(1).step_by(2) {
                let (first, last) = range.split_once("..").unwrap_or((range, range));
                let mut name = first.to_owned();
                while name != last {
                    let after = next(&name).unwrap();
                    names.push(name);
                    name = after;
                }
                names.push(name);
            }
            let known = roles
                .iter()
                .flat_map(|role| [&role.name].into_iter().chain(&role.aliases));
            let known: Vec<_> = known.cloned().collect();
            assert_eq!(names.len(), known.len(), "{}: {text}", machine.name);
            let sorted = |names: Vec<String>| names.into_iter().collect::<BTreeSet<_>>();
            assert_eq!(sorted(names), sorted(known), "{}: {text}", machine.name);
        }
    }

    /// No ISA that we have is like this.
    #[test]
    fn unusual_machines() {
        let (mut machine, abi) = targets().swap_remove(2);
        machine.strict_alignment = false;
        // Only the order of data matters to a rule.
        assert_eq!(machine.instruction_endianness, Endianness::Big);
        machine.data_endianness = Endianness::Little;
        let facts = facts_of(&machine, &abi);
        assert!(facts.contains("does not have `strict_alignment`"));
        assert!(facts.contains("little-endian") && !facts.contains("big-endian"));
    }
}
