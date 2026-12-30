//! Prints rules with random calculations, for the test of `Rules.cpp` in
//! `scripts/e2e.sh ISA mc`.
#[path = "calculations.rs"]
mod calculations;

fn main() -> anyhow::Result<()> {
    cli::with_model(calculations::ISA, |model, _| {
        print!("{}", calculations::random_rules(model));
        Ok(())
    })
}
