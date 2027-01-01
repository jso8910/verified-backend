//! The table with the answers to LLVM's questions about the processor.
use model::{
    TargetModel,
    processor::{Addresses, Numbers, Processor},
};

use crate::{Files, arrays::Arrays, template::template};

pub fn emit(model: &TargetModel, files: &mut Files) -> Result<(), String> {
    let processor = Processor::derive(model)?;
    let mut arrays = Arrays::default();
    let loads = addresses(&mut arrays, &processor.loads);
    let stores = addresses(&mut arrays, &processor.stores);
    let added = numbers(&mut arrays, &processor.added);
    let compared = numbers(&mut arrays, &processor.compared);
    template!("Processor.h").fill(
        files,
        &[
            ("ID", &model.names.id),
            ("ARRAYS", arrays.definitions.trim_end()),
            ("LOADS", &loads),
            ("STORES", &stores),
            ("ADDED", &added),
            ("COMPARED", &compared),
            ("REGISTERS", &processor.registers.to_string()),
            ("REGISTER_BITS", &processor.register_bits.to_string()),
            ("COMMON_OFFSET", &processor.common_offset().to_string()),
        ],
    );
    Ok(())
}

fn addresses(arrays: &mut Arrays, sizes: &[Addresses]) -> String {
    let sizes = sizes.iter().map(|addresses| {
        format!(
            "{{{}, {}, {:#x}, {:#x}}}",
            numbers(arrays, &addresses.offsets),
            addresses.absolute,
            addresses.shifts,
            addresses.subtracted_shifts
        )
    });
    sizes.collect::<Vec<_>>().join(",\n    ")
}

fn numbers(arrays: &mut Arrays, numbers: &Numbers) -> String {
    let ranges = numbers.0.iter();
    let ranges = ranges.map(|r| format!("{{{}, {}, {}}}", r.first, r.last, r.step));
    arrays.add("Numbers", ranges)
}
