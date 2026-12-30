//! Clang's half of the target: C types, and how arguments and results become
//! LLVM IR.
use isa_abi::{
    call::{CallingConvention, EvenRegister},
    data::{DataModel, Layout},
};
use model::TargetModel;

use crate::{
    Files,
    template::{Template, template},
};

pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let names = &model.names;
    emit_types(files, &names.id, &names.triple, &model.abi.data)?;
    emit_calls(files, &names.id, &model.abi.call);
    Ok(())
}

fn emit_types(files: &mut Files, id: &str, triple: &str, data: &DataModel) -> Result<(), String> {
    // The sizes that Clang's interface and `size_t` being `unsigned` allow.
    let types: [(&str, &str, Layout, &[u32]); 8] = [
        ("SHORT", "short", data.short, &[2]),
        ("INT", "int", data.int, &[4]),
        ("LONG", "long", data.long, &[4, 8]),
        ("LONG_LONG", "long long", data.long_long, &[8]),
        ("POINTER", "pointer", data.pointer, &[4]),
        ("FLOAT", "float", data.float, &[4]),
        ("DOUBLE", "double", data.double, &[8]),
        ("LONG_DOUBLE", "long double", data.long_double, &[8, 16]),
    ];
    let mut marks = vec![
        ("ID", id.to_owned()),
        ("NAME", triple.trim_start_matches("vb").to_owned()),
        ("WCHAR", wchar_type(data)?.to_owned()),
        ("MAX_ALIGN", (8 * data.max_align).to_string()),
    ];
    for (mark, name, Layout { size, align }, sizes) in types {
        if !sizes.contains(&size) {
            return Err(format!("Clang cannot represent a {name} of {size} bytes"));
        }
        // Clang calculates the alignment of a vector from the size of an element,
        // and LLVM takes that of an element.
        let clang = size.min(data.max_align);
        if align != clang {
            return Err(format!(
                "vectors of {name} would be aligned to {clang} bytes in Clang, and to {align} in LLVM"
            ));
        }
        marks.push((mark, format!("{}, {}", 8 * size, 8 * align)));
    }
    // Clang stores alignments in bits in one byte.
    if data.max_align > 16 {
        let max = data.max_align;
        return Err(format!("Clang cannot represent a max_align of {max} bytes"));
    }
    fill(files, template!("Clang/TargetInfo.cpp"), &marks);
    Ok(())
}

fn emit_calls(files: &mut Files, id: &str, call: &CallingConvention) {
    // Alignment beyond that of the stack has no effect.
    let even_registers =
        call.even_register == EvenRegister::Always && call.max_stack_argument_alignment > 4;
    let limit = call.by_reference_above.map(|bytes| bytes.to_string());
    let marks = [
        ("ID", id.to_owned()),
        ("REGISTERS", call.arguments.len().to_string()),
        ("EVEN_REGISTERS", even_registers.to_string()),
        ("BY_REFERENCE_ABOVE", limit.unwrap_or("std::nullopt".into())),
        (
            "AGGREGATES_BY_REFERENCE",
            call.aggregates_by_reference.to_string(),
        ),
        (
            "SPILLED_AGGREGATES_BY_REFERENCE",
            call.spilled_aggregates_by_reference.to_string(),
        ),
        (
            "MAX_STACK_ALIGNMENT",
            call.max_stack_argument_alignment.to_string(),
        ),
        ("MAX_DIRECT_SCALAR", call.max_direct_scalar.to_string()),
        (
            "MAX_DIRECT_AGGREGATE",
            call.max_direct_aggregate.to_string(),
        ),
    ];
    fill(files, template!("Clang/ABIInfo.cpp"), &marks);
}

fn fill(files: &mut Files, template: Template, marks: &[(&str, String)]) {
    let marks: Vec<_> = marks.iter().map(|(mark, text)| (*mark, &**text)).collect();
    template.fill(files, &marks);
}

/// Clang describes `wchar_t` as one of its integer types.
fn wchar_type(data: &DataModel) -> Result<&'static str, String> {
    let candidates = [
        (Layout::natural(1), "SignedChar", "UnsignedChar"),
        (data.short, "SignedShort", "UnsignedShort"),
        (data.int, "SignedInt", "UnsignedInt"),
        (data.long, "SignedLong", "UnsignedLong"),
        (data.long_long, "SignedLongLong", "UnsignedLongLong"),
    ];
    let mut candidates = candidates.into_iter();
    let found = candidates.find(|(layout, ..)| data.wchar == *layout);
    let (_, signed, unsigned) =
        found.ok_or("Clang has no integer type with the layout of wchar_t")?;
    Ok(if data.wchar_signed { signed } else { unsigned })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Change = fn(&mut DataModel);

    #[test]
    fn refuses_types_that_clang_cannot_represent() {
        let good = toy_isas::toymin::abi().data;
        assert_eq!(
            emit_types(&mut Files::new(), "VBTest", "vbtest", &good),
            Ok(())
        );
        let cases: [(&str, Change); 10] = [
            ("a short", |d| d.short = Layout::natural(1)),
            ("an int", |d| d.int = Layout::natural(2)),
            ("a long of 16", |d| d.long = Layout::natural(16)),
            ("a long long", |d| d.long_long = Layout::natural(4)),
            ("a pointer", |d| d.pointer = Layout::natural(8)),
            ("a double", |d| d.double = Layout::natural(4)),
            ("a long double", |d| {
                d.long_double = Layout { size: 12, align: 4 }
            }),
            ("wchar_t", |d| d.wchar = Layout { size: 4, align: 2 }),
            ("a max_align", |d| d.max_align = 32),
            ("vectors of long long", |d| d.long_long.align = 4),
        ];
        for (name, change) in cases {
            let mut data = good.clone();
            change(&mut data);
            let error = emit_types(&mut Files::new(), "VBTest", "vbtest", &data);
            let error = error.expect_err(name);
            assert!(error.contains(name.trim_start_matches("an ")), "{error}");
        }
    }
}
